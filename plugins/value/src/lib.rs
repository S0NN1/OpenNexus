use std::cell::RefCell;
use std::collections::VecDeque;

use opennexus_plugin_sdk::serde::Deserialize;
use opennexus_plugin_sdk::{
    Align, Color, DrawOp, Touch, WatchSpec, Widget, color, export_widget, fill, host, line, parse_color,
    rect, settings, text, text_aligned,
};

#[derive(Deserialize)]
#[serde(crate = "opennexus_plugin_sdk::serde", default)]
struct Settings {
    connection: String,
    source: String,
    pointer: String,
    label: String,
    unit: String,
    /// -1: as it arrives.
    decimals: i32,
    color: String,
    graph: bool,
    /// HTTP: seconds between polls.
    interval: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            connection: String::new(),
            source: String::new(),
            pointer: String::new(),
            label: String::new(),
            unit: String::new(),
            decimals: -1,
            color: "#0a84ff".into(),
            graph: true,
            interval: 30,
        }
    }
}

const HISTORY: usize = 60;
const SAMPLE_MS: u64 = 2000;

struct State {
    s: Settings,
    accent: Color,
    value: Option<String>,
    history: VecDeque<f32>,
    last_sample: Option<u64>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn default_label(s: &Settings) -> String {
    let src = s.source.trim();
    if src.is_empty() || src.starts_with(['{', '[']) {
        return s.connection.clone();
    }
    let last = src.rsplit(['/', '.', ':']).find(|p| !p.is_empty()).unwrap_or(src);
    last.replace('_', " ")
}

fn display(raw: &str, s: &Settings) -> String {
    let t = raw.trim();
    match t {
        "true" | "on" | "ON" => return "On".into(),
        "false" | "off" | "OFF" => return "Off".into(),
        _ => {}
    }
    if let Ok(v) = t.parse::<f64>() {
        let n = match s.decimals {
            d if d >= 0 => format!("{v:.*}", d as usize),
            _ => t.to_string(),
        };
        return if s.unit.is_empty() {
            n
        } else if s.unit.starts_with(['°', '%']) {
            format!("{n}{}", s.unit)
        } else {
            format!("{n} {}", s.unit)
        };
    }
    t.to_string()
}

struct Value;

impl Widget for Value {
    fn init(settings_json: String) -> Result<(), String> {
        let s: Settings = settings(&settings_json)?;
        let accent = parse_color(&s.color, color(10, 132, 255));
        STATE.with(|c| {
            *c.borrow_mut() = Some(State {
                s,
                accent,
                value: None,
                history: VecDeque::with_capacity(HISTORY),
                last_sample: None,
            })
        });
        Ok(())
    }

    fn update() -> Option<u32> {
        STATE.with(|c| {
            let mut c = c.borrow_mut();
            let st = c.as_mut()?;
            if st.s.connection.is_empty() {
                return None;
            }
            st.value = host::watch(&WatchSpec {
                connection: st.s.connection.clone(),
                source: st.s.source.clone(),
                pointer: st.s.pointer.clone(),
                interval_s: st.s.interval,
            });
            let now = host::uptime_ms();
            if st
                .last_sample
                .is_none_or(|t| now.saturating_sub(t) >= SAMPLE_MS - 50)
            {
                st.last_sample = Some(now);
                if let Some(v) = st.value.as_deref().and_then(|v| v.trim().parse::<f32>().ok())
                    && v.is_finite()
                {
                    if st.history.len() == HISTORY {
                        st.history.pop_front();
                    }
                    st.history.push_back(v);
                }
            }
            // Woken early by the host when the value changes; this keeps the graph moving.
            Some(SAMPLE_MS as u32)
        })
    }

    fn render(width: u32, height: u32) -> Vec<DrawOp> {
        let (w, h) = (width as f32, height as f32);
        STATE.with(|c| {
            let c = c.borrow();
            let Some(st) = c.as_ref() else { return Vec::new() };
            let dim = color(142, 142, 147);
            let fg = color(242, 242, 247);
            if st.s.connection.is_empty() {
                return vec![
                    text("Value", w / 2.0, h / 2.0 - 7.0, 10.0, dim),
                    text("Pick a connection", w / 2.0, h / 2.0 + 7.0, 10.0, dim),
                ];
            }
            let label = if st.s.label.is_empty() {
                default_label(&st.s)
            } else {
                st.s.label.clone()
            };
            let value = st
                .value
                .as_deref()
                .map_or_else(|| "—".to_string(), |v| display(v, &st.s));
            let vc = if st.value.is_some() { fg } else { dim };
            if !st.s.graph || width < 300 || st.history.len() < 2 {
                return vec![
                    text(label, w / 2.0, h / 2.0 - 9.0, 10.0, dim),
                    text(value, w / 2.0, h / 2.0 + 6.0, 18.0, vc),
                ];
            }
            let left = 112.0;
            let mut ops = vec![
                text_aligned(label, 10.0, h / 2.0 - 9.0, 10.0, dim, Align::Start),
                text_aligned(value, 10.0, h / 2.0 + 6.0, 18.0, vc, Align::Start),
            ];
            let (gx, gy, gw, gh) = (left, 8.0, w - left - 10.0, h - 16.0);
            let lo = st.history.iter().copied().fold(f32::INFINITY, f32::min);
            let hi = st.history.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            let pad = ((hi - lo) * 0.15).max(0.5);
            let (lo, hi) = (lo - pad, hi + pad);
            let mut faded = st.accent;
            faded.a = 40;
            ops.push(fill(rect(gx, gy, gw, gh), 4.0, color(28, 28, 30)));
            let n = st.history.len();
            let step = gw / (HISTORY - 1) as f32;
            let x0 = gx + gw - step * (n - 1) as f32;
            let y = |v: f32| gy + gh - ((v - lo) / (hi - lo)).clamp(0.0, 1.0) * gh;
            for (i, (a, b)) in st.history.iter().zip(st.history.iter().skip(1)).enumerate() {
                let (xa, xb) = (x0 + step * i as f32, x0 + step * (i + 1) as f32);
                ops.push(fill(rect(xa, y(*b), step + 0.5, gy + gh - y(*b)), 0.0, faded));
                ops.push(line(xa, y(*a), xb, y(*b), 1.5, st.accent));
            }
            ops
        })
    }

    fn on_touch(_touch: Touch) -> bool {
        false
    }
}

export_widget!(Value with_types_in opennexus_plugin_sdk::bindings);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_and_values() {
        let mut s = Settings {
            source: "home/kitchen/temp".into(),
            ..Settings::default()
        };
        assert_eq!(default_label(&s), "temp");
        s.source = "sensor.desk_temp".into();
        assert_eq!(default_label(&s), "desk temp");
        s.source = "muted:Mic".into();
        assert_eq!(default_label(&s), "Mic");
        s.unit = "°C".into();
        s.decimals = 1;
        assert_eq!(display("21.46", &s), "21.5°C");
        s.unit = "W".into();
        s.decimals = -1;
        assert_eq!(display("140", &s), "140 W");
        assert_eq!(display("true", &s), "On");
        assert_eq!(display("Live", &s), "Live");
    }
}
