use std::cell::RefCell;

use opennexus_plugin_sdk::serde::Deserialize;
use opennexus_plugin_sdk::{
    Color, DrawOp, Rect, Touch, Widget, color, export_widget, fill, host, parse_color, settings,
};

#[derive(Deserialize)]
#[serde(crate = "opennexus_plugin_sdk::serde", default)]
struct Settings {
    from: String,
    to: String,
    speed: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            from: "#1b2a6b".into(),
            to: "#6b1b5e".into(),
            speed: "calm".into(),
        }
    }
}

struct State {
    from: Color,
    to: Color,
    /// Radians per second (0 = still).
    speed: f32,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Band width in px: 80 across the strip, smooth enough at 48 px high.
const BAND: f32 = 8.0;

fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    color(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b))
}

fn speed() -> f32 {
    if host::prefers_reduced_motion() {
        return 0.0;
    }
    STATE.with(|s| s.borrow().as_ref().map_or(0.0, |s| s.speed))
}

struct Aurora;

impl Widget for Aurora {
    fn init(settings_json: String) -> Result<(), String> {
        let s: Settings = settings(&settings_json)?;
        let state = State {
            from: parse_color(&s.from, color(0x1b, 0x2a, 0x6b)),
            to: parse_color(&s.to, color(0x6b, 0x1b, 0x5e)),
            speed: match s.speed.as_str() {
                "still" => 0.0,
                "lively" => 1.6,
                _ => 0.5,
            },
        };
        STATE.with(|st| *st.borrow_mut() = Some(state));
        Ok(())
    }

    fn update() -> Option<u32> {
        (speed() > 0.0).then_some(50)
    }

    fn render(width: u32, height: u32) -> Vec<DrawOp> {
        let t = host::uptime_ms() as f32 / 1000.0 * speed();
        STATE.with(|st| {
            let st = st.borrow();
            let Some(s) = st.as_ref() else { return Vec::new() };
            let (w, h) = (width as f32, height as f32);
            let bands = (w / BAND).ceil() as u32;
            (0..bands)
                .map(|i| {
                    let x = i as f32 * BAND;
                    let u = x / w.max(1.0);
                    // Two slow waves of different length, so the pattern doesn't repeat visibly.
                    let k = 0.5 + 0.35 * (u * 6.3 + t).sin() + 0.15 * (u * 15.7 - t * 1.3).sin();
                    fill(
                        Rect {
                            x,
                            y: 0.0,
                            w: BAND + 0.5,
                            h,
                        },
                        0.0,
                        mix(s.from, s.to, k),
                    )
                })
                .collect()
        })
    }

    fn on_touch(_touch: Touch) -> bool {
        false
    }
}

export_widget!(Aurora with_types_in opennexus_plugin_sdk::bindings);
