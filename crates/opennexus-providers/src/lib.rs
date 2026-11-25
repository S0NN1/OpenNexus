//! A missing GPU driver or sensor yields fewer readings, never an error.

#![forbid(unsafe_code)]

pub mod media;

use std::time::{Duration, Instant};

use chrono::{Datelike, Local, Timelike};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub millisecond: u16,
    /// 0 = Monday … 6 = Sunday.
    pub weekday: u8,
}

pub fn now() -> LocalTime {
    let t = Local::now();
    LocalTime {
        year: t.year(),
        month: t.month() as u8,
        day: t.day() as u8,
        hour: t.hour() as u8,
        minute: t.minute() as u8,
        second: t.second() as u8,
        millisecond: (t.nanosecond() / 1_000_000).min(999) as u16,
        weekday: t.weekday().num_days_from_monday() as u8,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub id: String,
    pub label: String,
    pub value: f32,
    pub unit: String,
}

fn reading(id: impl Into<String>, label: impl Into<String>, value: f32, unit: &str) -> Reading {
    Reading {
        id: id.into(),
        label: label.into(),
        value,
        unit: unit.into(),
    }
}

/// Callers may ask every frame; hardware is read at most this often.
const REFRESH: Duration = Duration::from_millis(900);

pub const CELSIUS: &str = "°C";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Group {
    Cpu,
    Mem,
    Temp,
    /// Loading NVML costs ~20 MB, so it is only touched for GPU readings.
    Gpu,
}

const GROUPS: [Group; 4] = [Group::Cpu, Group::Mem, Group::Temp, Group::Gpu];

impl Group {
    fn prefix(self) -> &'static str {
        match self {
            Group::Cpu => "cpu",
            Group::Mem => "mem",
            Group::Temp => "temp",
            Group::Gpu => "gpu",
        }
    }

    fn wanted_by(self, filter: &str) -> bool {
        filter.is_empty() || filter.starts_with(self.prefix()) || self.prefix().starts_with(filter)
    }
}

pub struct Sensors {
    sys: Option<sysinfo::System>,
    components: Option<sysinfo::Components>,
    nvml: Option<nvml_wrapper::Nvml>,
    nvml_tried: bool,
    cache: std::collections::HashMap<Group, (Instant, Vec<Reading>)>,
}

impl std::fmt::Debug for Sensors {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sensors")
            .field("groups", &self.cache.keys().collect::<Vec<_>>())
            .field("nvml_loaded", &self.nvml.is_some())
            .finish_non_exhaustive()
    }
}

impl Default for Sensors {
    fn default() -> Self {
        Self::new()
    }
}

impl Sensors {
    pub fn new() -> Self {
        Self {
            sys: None,
            components: None,
            nvml: None,
            nvml_tried: false,
            cache: std::collections::HashMap::new(),
        }
    }

    /// `filter` is an id prefix ("" = all); only the backends those ids need are loaded.
    pub fn read(&mut self, filter: &str) -> Vec<Reading> {
        let mut out = Vec::new();
        for g in GROUPS.into_iter().filter(|g| g.wanted_by(filter)) {
            let fresh = self.cache.get(&g).is_some_and(|(t, _)| t.elapsed() < REFRESH);
            if !fresh {
                let r = self.read_group(g);
                self.cache.insert(g, (Instant::now(), r));
            }
            out.extend(
                self.cache[&g]
                    .1
                    .iter()
                    .filter(|r| r.id.starts_with(filter))
                    .cloned(),
            );
        }
        out
    }

    pub fn release(&mut self) {
        self.sys = None;
        self.components = None;
        self.nvml = None;
        self.nvml_tried = false;
        self.cache.clear();
    }

    fn read_group(&mut self, g: Group) -> Vec<Reading> {
        let mut out = Vec::new();
        match g {
            Group::Cpu | Group::Mem => {
                if self.sys.is_none() {
                    self.sys = sysinfo::System::new().ok();
                }
                let Some(sys) = &mut self.sys else { return out };
                if g == Group::Cpu {
                    // CPU usage needs two samples; the first read reports 0, the next is real.
                    sys.refresh_cpu_usage();
                    out.push(reading("cpu.usage", "CPU", sys.global_cpu_usage(), "%"));
                } else {
                    sys.refresh_memory();
                    let gb = |b: u64| b as f32 / 1024.0 / 1024.0 / 1024.0;
                    let (used, total) = (sys.used_memory(), sys.total_memory().max(1));
                    out.push(reading("mem.used", "RAM", gb(used), "GB"));
                    out.push(reading(
                        "mem.usage",
                        "RAM",
                        used as f32 * 100.0 / total as f32,
                        "%",
                    ));
                }
            }
            Group::Temp => self.read_temps(&mut out),
            Group::Gpu => self.read_gpus(&mut out),
        }
        out
    }

    fn read_temps(&mut self, out: &mut Vec<Reading>) {
        if self.components.is_none() {
            self.components = sysinfo::Components::new_with_refreshed_list().ok();
        } else if let Some(c) = &mut self.components {
            c.refresh(false);
        }
        if let Some(comps) = &self.components {
            for c in comps {
                if let Some(t) = c.temperature().filter(|t| t.is_finite() && *t > 0.0) {
                    let id: String = c
                        .label()
                        .chars()
                        .map(|ch| {
                            if ch.is_ascii_alphanumeric() {
                                ch.to_ascii_lowercase()
                            } else {
                                '_'
                            }
                        })
                        .collect();
                    out.push(reading(format!("temp.{id}"), c.label(), t, CELSIUS));
                }
            }
        }
    }

    fn read_gpus(&mut self, out: &mut Vec<Reading>) {
        if !self.nvml_tried {
            self.nvml_tried = true;
            self.nvml = nvml_wrapper::Nvml::init()
                .map_err(|e| log::debug!("NVML unavailable: {e}"))
                .ok();
        }
        if let Some(nvml) = &self.nvml {
            for i in 0..nvml.device_count().unwrap_or(0) {
                let Ok(dev) = nvml.device_by_index(i) else {
                    continue;
                };
                let name = dev.name().unwrap_or_else(|_| format!("GPU {i}"));
                let short = name
                    .trim_start_matches("NVIDIA ")
                    .trim_start_matches("GeForce ")
                    .to_string();
                if let Ok(u) = dev.utilization_rates() {
                    out.push(reading(format!("gpu{i}.usage"), short.clone(), u.gpu as f32, "%"));
                }
                if let Ok(t) = dev.temperature(nvml_wrapper::enum_wrappers::device::TemperatureSensor::Gpu) {
                    out.push(reading(format!("gpu{i}.temp"), short.clone(), t as f32, CELSIUS));
                }
                if let Ok(m) = dev.memory_info() {
                    out.push(reading(
                        format!("gpu{i}.mem"),
                        short,
                        m.used as f32 / 1024.0 / 1024.0 / 1024.0,
                        "GB",
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_is_sane() {
        let t = now();
        assert!((1..=12).contains(&t.month) && (1..=31).contains(&t.day));
        assert!(t.hour < 24 && t.minute < 60 && t.weekday < 7);
    }

    #[test]
    fn sensors_report_cpu_and_memory() {
        let mut s = Sensors::new();
        let r = s.read("");
        assert!(r.iter().any(|r| r.id == "cpu.usage"));
        let mem = r.iter().find(|r| r.id == "mem.usage").unwrap();
        assert!((0.0..=100.0).contains(&mem.value));
        assert_eq!(s.read(""), r, "cached within the refresh window");
        assert!(
            r.iter()
                .filter(|r| r.id.contains("temp"))
                .all(|r| r.unit == CELSIUS)
        );
        assert_eq!(
            CELSIUS.as_bytes(),
            [0xC2, 0xB0, b'C'],
            "UTF-8 degree sign, not mojibake"
        );
    }

    #[test]
    fn filter_loads_only_what_is_needed() {
        let mut s = Sensors::new();
        let r = s.read("mem.usage");
        assert_eq!(r.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["mem.usage"]);
        assert!(
            s.nvml.is_none() && !s.nvml_tried,
            "no GPU reading asked for: NVML untouched"
        );
        assert!(s.components.is_none());
        assert!(
            Group::Gpu.wanted_by("gpu0.temp") && Group::Gpu.wanted_by("g") && !Group::Gpu.wanted_by("cpu")
        );
        s.release();
        assert!(s.sys.is_none() && s.cache.is_empty());
    }
}
