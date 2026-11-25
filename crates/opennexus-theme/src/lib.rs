//! OpenNexus design tokens, exported from the Figma file's variables into `tokens.json`. Looking up
//! a token that does not exist panics, so a variable renamed in Figma can't become a silently
//! wrong colour.

#![forbid(unsafe_code)]

use std::sync::OnceLock;

pub mod custom;
#[cfg(feature = "egui")]
pub mod egui_style;

/// Embedded so text looks the same on every OS. Inter: static TTFs from the official 4.1 release,
/// SIL Open Font License 1.1 (`fonts/OFL.txt`).
pub mod fonts {
    pub const FAMILY: &str = "Inter";
    pub const INTER_REGULAR: &[u8] = include_bytes!("../fonts/Inter-Regular.ttf");
    /// All text on the strip: thinner strokes break up at 8–16 px.
    pub const INTER_MEDIUM: &[u8] = include_bytes!("../fonts/Inter-Medium.ttf");
    pub const INTER_SEMIBOLD: &[u8] = include_bytes!("../fonts/Inter-SemiBold.ttf");
    pub const LICENSE: &str = include_str!("../fonts/OFL.txt");
    /// For label tape only. Barlow Project Authors, SIL Open Font License 1.1 (`fonts/OFL-Barlow.txt`).
    pub const BARLOW_CONDENSED_BOLD: &[u8] = include_bytes!("../fonts/BarlowCondensed-Bold.ttf");
    pub const LICENSE_BARLOW: &str = include_str!("../fonts/OFL-Barlow.txt");
}

pub const TOKENS_JSON: &str = include_str!("../tokens.json");

pub use opennexus_core::Color;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Light,
    Dark,
}

#[derive(Debug)]
pub struct Tokens {
    json: serde_json::Value,
}

impl Tokens {
    pub fn get() -> &'static Tokens {
        static T: OnceLock<Tokens> = OnceLock::new();
        T.get_or_init(|| Tokens {
            json: serde_json::from_str(TOKENS_JSON).expect("tokens.json is valid JSON"),
        })
    }

    fn group(&self, g: &str) -> &serde_json::Map<String, serde_json::Value> {
        self.json[g]
            .as_object()
            .unwrap_or_else(|| panic!("token group {g:?} missing"))
    }

    /// The active custom theme's value wins (see [`custom::set_active`]).
    pub fn color(&self, mode: Mode, name: &str) -> Color {
        custom::color(name).unwrap_or_else(|| self.base_color(mode, name))
    }

    pub fn base_color(&self, mode: Mode, name: &str) -> Color {
        let g = match mode {
            Mode::Dark => "color.dark",
            Mode::Light => "color.light",
        };
        self.group(g)
            .get(name)
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<Color>().ok())
            .unwrap_or_else(|| panic!("colour token {g}.{name} missing or invalid"))
    }

    pub fn color_names(&self) -> Vec<&str> {
        self.group("color.dark").keys().map(String::as_str).collect()
    }

    fn number(&self, group: &str, name: &str) -> f32 {
        self.group(group)
            .get(name)
            .and_then(|v| v.as_f64())
            .unwrap_or_else(|| panic!("token {group}.{name} missing")) as f32
    }

    /// `radius.*` in px.
    pub fn radius(&self, name: &str) -> f32 {
        self.number("radius", name)
    }
    /// `space.*` in px.
    pub fn space(&self, name: &str) -> f32 {
        self.number("space", name)
    }
    /// `motion.*` (ms, ratios, stiffness…).
    pub fn motion(&self, name: &str) -> f32 {
        self.number("motion", name)
    }
    pub fn type_num(&self, name: &str) -> f32 {
        self.number("type", name)
    }
    pub fn font_family(&self) -> &str {
        self.group("type")["font-family"].as_str().unwrap_or("Inter")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_colour_parses_in_both_modes() {
        let t = Tokens::get();
        let dark = t.group("color.dark");
        let light = t.group("color.light");
        assert_eq!(dark.len(), 38);
        assert_eq!(
            dark.keys().collect::<Vec<_>>(),
            light.keys().collect::<Vec<_>>(),
            "light and dark define the same names"
        );
        for k in dark.keys() {
            t.color(Mode::Dark, k);
            t.color(Mode::Light, k);
        }
        assert_eq!(t.color(Mode::Dark, "bg-canvas"), Color([0x18, 0x17, 0x15, 255]));
        assert_eq!(t.color(Mode::Dark, "scrim").0[3], 0x85, "alpha kept");
    }

    #[test]
    fn strip_geometry_matches_the_protocol() {
        let t = Tokens::get();
        assert_eq!((t.space("strip-width"), t.space("strip-height")), (640.0, 48.0));
        assert_eq!(
            t.space("strip-pitch"),
            t.space("strip-slot") + t.space("strip-gap")
        );
        assert_eq!(
            t.motion("hold-threshold"),
            800.0,
            "matches the gesture recognizer"
        );
        assert_eq!(t.motion("drag-threshold"), 40.0);
        assert_eq!(
            t.font_family(),
            fonts::FAMILY,
            "swap the files in fonts/ and fonts::FAMILY too"
        );
    }
}
