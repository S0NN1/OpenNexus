use std::cell::RefCell;
use std::collections::VecDeque;

use opennexus_plugin_sdk::serde::Deserialize;
use opennexus_plugin_sdk::{
    Align, Color, DrawOp, Touch, Widget, color, export_widget, fill, host, line, parse_color, rect, settings,
    text, text_aligned,
};

#[derive(Deserialize)]
#[serde(crate = "opennexus_plugin_sdk::serde", default)]
struct Settings {
    sensor: String,
    label: Option<String>,
    color: String,
    interval_ms: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            sensor: "cpu.usage".into(),
            label: None,
            color: "#0a84ff".into(),
            interval_ms: 1000,
        }
    }
}

const HISTORY: usize = 60;

struct State {
    sensor: String,
    label: Option<String>,
    accent: Color,
    interval: u32,
    value: Option<(f32, String, String)>,
    history: VecDeque<f32>,
    last_sample: Option<u64>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn fmt_value(v: f32, unit: &str) -> String {
    match unit {
        "%" | "°C" => format!("{v:.0}{unit}"),
        _ if v >= 100.0 => format!("{v:.0} {unit}"),
        _ => format!("{v:.1} {unit}"),
    }
}

struct Sensors;

impl Widget for Sensors {
    fn init(settings_json: String) -> Result<(), String> {
        let s: Settings = settings(&settings_json)?;
        let st = State {
            sensor: s.sensor,
            label: s.label,
            accent: parse_color(&s.color, color(10, 132, 255)),
            interval: s.interval_ms.max(500),
            value: None,
            history: VecDeque::with_capacity(HISTORY),
            last_sample: None,
        };
        STATE.with(|c| *c.borrow_mut() = Some(st));
        Ok(())
    }

    fn update() -> Option<u32> {
        STATE.with(|c| {
            let mut c = c.borrow_mut();
            let s = c.as_mut()?;
            let now = host::uptime_ms();
            if s.last_sample
                .is_some_and(|t| now.saturating_sub(t) < u64::from(s.interval) - 50)
            {
                return Some(s.interval);
            }
            s.last_sample = Some(now);
            let r = host::sensors(&s.sensor).into_iter().find(|r| r.id == s.sensor);
            if let Some(r) = r {
                if s.history.len() == HISTORY {
                    s.history.pop_front();
                }
                s.history.push_back(r.value);
                s.value = Some((r.value, r.unit, r.label));
            } else {
                s.value = None;
            }
            Some(s.interval)
        })
    }

    fn render(width: u32, height: u32) -> Vec<DrawOp> {
        let (w, h) = (width as f32, height as f32);
        STATE.with(|c| {
            let c = c.borrow();
            let Some(s) = c.as_ref() else { return Vec::new() };
            let dim = color(142, 142, 147);
            let fg = color(242, 242, 247);
            let Some((v, unit, src_label)) = &s.value else {
                return vec![
                    text(
                        s.label.clone().unwrap_or_else(|| s.sensor.clone()),
                        w / 2.0,
                        h / 2.0 - 7.0,
                        10.0,
                        dim,
                    ),
                    text("n/a", w / 2.0, h / 2.0 + 8.0, 14.0, dim),
                ];
            };
            let label = s.label.clone().unwrap_or_else(|| src_label.clone());
            let value = fmt_value(*v, unit);
            if width < 200 || s.history.len() < 2 {
                return vec![
                    text(label, w / 2.0, h / 2.0 - 9.0, 10.0, dim),
                    text(value, w / 2.0, h / 2.0 + 6.0, 18.0, fg),
                ];
            }
            let left = 92.0;
            let mut ops = vec![
                text_aligned(label, 10.0, h / 2.0 - 9.0, 10.0, dim, Align::Start),
                text_aligned(value, 10.0, h / 2.0 + 6.0, 18.0, fg, Align::Start),
            ];
            let (gx, gy, gw, gh) = (left, 8.0, w - left - 10.0, h - 16.0);
            let max = if unit == "%" {
                100.0
            } else {
                s.history.iter().copied().fold(1.0, f32::max) * 1.1
            };
            let mut faded = s.accent;
            faded.a = 40;
            ops.push(fill(rect(gx, gy, gw, gh), 4.0, color(28, 28, 30)));
            let n = s.history.len();
            let step = gw / (HISTORY - 1) as f32;
            let x0 = gx + gw - step * (n - 1) as f32;
            let y = |v: f32| gy + gh - (v / max).clamp(0.0, 1.0) * gh;
            for (i, (a, b)) in s.history.iter().zip(s.history.iter().skip(1)).enumerate() {
                let (xa, xb) = (x0 + step * i as f32, x0 + step * (i + 1) as f32);
                ops.push(fill(rect(xa, y(*b), step + 0.5, gy + gh - y(*b)), 0.0, faded));
                ops.push(line(xa, y(*a), xb, y(*b), 1.5, s.accent));
            }
            ops
        })
    }

    fn on_touch(_touch: Touch) -> bool {
        false
    }
}

export_widget!(Sensors with_types_in opennexus_plugin_sdk::bindings);
