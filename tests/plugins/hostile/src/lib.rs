//! Test fixture: a plugin that misbehaves on request, to prove the host's sandbox limits.
//! Settings: `{"mode": "spin" | "alloc" | "trap" | "probe"}`.

use std::cell::RefCell;

use opennexus_plugin_sdk::{DrawOp, Touch, Widget, color, export_widget, host, text};

thread_local! {
    static MODE: RefCell<String> = const { RefCell::new(String::new()) };
}

struct Hostile;

impl Widget for Hostile {
    fn init(settings_json: String) -> Result<(), String> {
        let mode = settings_json.split('"').nth(3).unwrap_or("probe").to_string();
        MODE.with(|m| *m.borrow_mut() = mode);
        Ok(())
    }

    fn update() -> Option<u32> {
        Some(1000)
    }

    fn render(_w: u32, _h: u32) -> Vec<DrawOp> {
        let mode = MODE.with(|m| m.borrow().clone());
        match mode.as_str() {
            "spin" => {
                let mut x: u64 = 0;
                loop {
                    x = std::hint::black_box(x.wrapping_add(1));
                }
            }
            "alloc" => {
                let mut v: Vec<Vec<u8>> = Vec::new();
                loop {
                    v.push(vec![1u8; 1 << 20]);
                }
            }
            "trap" => panic!("boom"),
            _ => {
                let clock = host::now().is_some();
                let sensors = host::sensors("cpu.usage").len();
                vec![text(
                    format!("clock={clock} sensors={sensors}"),
                    0.0,
                    0.0,
                    10.0,
                    color(255, 255, 255),
                )]
            }
        }
    }

    fn on_touch(_t: Touch) -> bool {
        false
    }
}

export_widget!(Hostile with_types_in opennexus_plugin_sdk::bindings);
