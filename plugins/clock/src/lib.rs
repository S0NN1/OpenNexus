use std::cell::RefCell;

use opennexus_plugin_sdk::serde::Deserialize;
use opennexus_plugin_sdk::{
    Align, Color, DrawOp, LocalTime, Touch, Widget, color, export_widget, host, parse_color, settings, text,
    text_aligned,
};

#[derive(Deserialize)]
#[serde(crate = "opennexus_plugin_sdk::serde", default)]
struct Settings {
    format: String,
    seconds: bool,
    date: bool,
    blink: bool,
    color: String,
    date_color: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            format: "24h".into(),
            seconds: false,
            date: true,
            blink: true,
            color: "#f2f2f7".into(),
            date_color: "#8e8e93".into(),
        }
    }
}

struct State {
    twelve: bool,
    seconds: bool,
    date: bool,
    blink: bool,
    fg: Color,
    dim: Color,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn blinks(s: &State) -> bool {
    s.blink && !host::prefers_reduced_motion()
}

fn colon_on(t: &LocalTime, s: &State) -> bool {
    !(blinks(s) && t.second % 2 == 1)
}

/// Always with its colons, so the layout never depends on the blink.
fn time_string(t: &LocalTime, s: &State) -> String {
    let colon = ":";
    let (h, suffix) = if s.twelve {
        let h = match t.hour % 12 {
            0 => 12,
            h => h,
        };
        (h, if t.hour < 12 { " AM" } else { " PM" })
    } else {
        (t.hour, "")
    };
    let hh = if s.twelve {
        format!("{h}")
    } else {
        format!("{h:02}")
    };
    if s.seconds {
        format!("{hh}{colon}{:02}{colon}{:02}{suffix}", t.minute, t.second)
    } else {
        format!("{hh}{colon}{:02}{suffix}", t.minute)
    }
}

/// With the colon off, each part is drawn where it sits in the whole string: a space in its place
/// is narrower and would shift the digits at every blink.
fn time_ops(time: &str, cx: f32, cy: f32, size: f32, fg: Color, colon: bool) -> Vec<DrawOp> {
    if colon {
        return vec![text(time, cx, cy, size, fg)];
    }
    let x0 = cx - host::measure_text(time, size) / 2.0;
    let mut start = 0;
    time.split(':')
        .map(|part| {
            let x = x0 + host::measure_text(&time[..start], size);
            start += part.len() + 1;
            text_aligned(part, x, cy, size, fg, Align::Start)
        })
        .collect()
}

struct Clock;

impl Widget for Clock {
    fn init(settings_json: String) -> Result<(), String> {
        let s: Settings = settings(&settings_json)?;
        let state = State {
            twelve: s.format.eq_ignore_ascii_case("12h"),
            seconds: s.seconds,
            date: s.date,
            blink: s.blink,
            fg: parse_color(&s.color, color(242, 242, 247)),
            dim: parse_color(&s.date_color, color(142, 142, 147)),
        };
        STATE.with(|st| *st.borrow_mut() = Some(state));
        Ok(())
    }

    fn update() -> Option<u32> {
        let t = host::now()?;
        let to_next_second = 1000 - u32::from(t.millisecond.min(999));
        let per_second = STATE.with(|s| s.borrow().as_ref().is_some_and(|s| s.seconds || blinks(s)));
        Some(if per_second {
            to_next_second
        } else {
            (59 - u32::from(t.second)) * 1000 + to_next_second
        })
    }

    fn render(width: u32, height: u32) -> Vec<DrawOp> {
        let (w, h) = (width as f32, height as f32);
        STATE.with(|st| {
            let st = st.borrow();
            let Some(s) = st.as_ref() else { return Vec::new() };
            let Some(t) = host::now() else {
                return vec![text("clock: permission needed", w / 2.0, h / 2.0, 10.0, s.dim)];
            };
            let time = time_string(&t, s);
            let colon = colon_on(&t, s);
            let wide = width >= 200 && s.date;
            if wide {
                let date = format!(
                    "{} {} {}",
                    DAYS[usize::from(t.weekday.min(6))],
                    t.day,
                    MONTHS[usize::from(t.month.clamp(1, 12) - 1)]
                );
                let mut ops = time_ops(&time, w / 2.0, h / 2.0 - 7.0, 20.0, s.fg, colon);
                ops.push(text(date, w / 2.0, h / 2.0 + 12.0, 10.0, s.dim));
                ops
            } else {
                let mut size = 20.0;
                while size > 10.0 && host::measure_text(&time, size) > w - 8.0 {
                    size -= 1.0;
                }
                time_ops(&time, w / 2.0, h / 2.0, size, s.fg, colon)
            }
        })
    }

    fn on_touch(_touch: Touch) -> bool {
        false
    }
}

export_widget!(Clock with_types_in opennexus_plugin_sdk::bindings);
