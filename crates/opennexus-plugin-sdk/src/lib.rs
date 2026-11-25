//! Rust SDK for OpenNexus widget plugins.
//!
//! ```ignore
//! use opennexus_plugin_sdk::{Widget, DrawOp, Touch, color, text, export_widget};
//!
//! struct Hello;
//! impl Widget for Hello {
//!     fn init(_settings_json: String) -> Result<(), String> { Ok(()) }
//!     fn update() -> Option<u32> { None }
//!     fn render(width: u32, height: u32) -> Vec<DrawOp> {
//!         vec![text("Hello", width as f32 / 2.0, height as f32 / 2.0, 14.0, color(255, 255, 255))]
//!     }
//!     fn on_touch(_t: Touch) -> bool { false }
//! }
//! export_widget!(Hello with_types_in opennexus_plugin_sdk::bindings);
//! ```
//!
//! Build with `cargo xtask plugins` (wasm32-unknown-unknown → component). Plugins are
//! single-threaded; keep state in a `thread_local!` or `static` with interior mutability.

#![allow(missing_debug_implementations)]

pub mod bindings {
    wit_bindgen::generate!({
        path: "../opennexus-plugin-api/wit",
        world: "widget",
        pub_export_macro: true,
        export_macro_name: "export_widget",
        default_bindings_module: "opennexus_plugin_sdk::bindings",
    });
}

pub use bindings::Guest as Widget;
pub use bindings::export_widget;
pub use bindings::opennexus::plugin::host;
pub use bindings::opennexus::plugin::types::{
    Align, Art, Circle, Color, DrawOp, FillRect, HttpRequest, HttpResponse, Image, Line, LocalTime, LogLevel,
    MediaCommand, MediaInfo, MqttMessage, Reading, Rect, StrokeRect, Text, Touch, TouchKind, WatchSpec,
    WsEvent,
};

/// Opaque colour from 8-bit RGB.
pub const fn color(r: u8, g: u8, b: u8) -> Color {
    Color { r, g, b, a: 255 }
}

/// Parse `"#rrggbb"` / `"#rrggbbaa"`. Returns `fallback` on bad input, except that unreadable
/// alpha digits count as opaque.
pub fn parse_color(s: &str, fallback: Color) -> Color {
    let Some(h) = s.strip_prefix('#') else {
        return fallback;
    };
    let byte = |i: usize| h.get(i..i + 2).and_then(|x| u8::from_str_radix(x, 16).ok());
    match (h.len(), byte(0), byte(2), byte(4)) {
        (6, Some(r), Some(g), Some(b)) => Color { r, g, b, a: 255 },
        (8, Some(r), Some(g), Some(b)) => Color {
            r,
            g,
            b,
            a: byte(6).unwrap_or(255),
        },
        _ => fallback,
    }
}

pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

/// Centred single-line text at (x, y).
pub fn text(s: impl Into<String>, x: f32, y: f32, size: f32, color: Color) -> DrawOp {
    DrawOp::Text(Text {
        text: s.into(),
        x,
        y,
        size,
        color,
        align: Align::Center,
    })
}

/// Like [`text`], with `x` as the anchor for `align`; `y` stays the vertical centre.
pub fn text_aligned(s: impl Into<String>, x: f32, y: f32, size: f32, color: Color, align: Align) -> DrawOp {
    DrawOp::Text(Text {
        text: s.into(),
        x,
        y,
        size,
        color,
        align,
    })
}

pub fn fill(r: Rect, radius: f32, color: Color) -> DrawOp {
    DrawOp::FillRect(FillRect {
        rect: r,
        radius,
        color,
    })
}

pub fn stroke(r: Rect, radius: f32, width: f32, color: Color) -> DrawOp {
    DrawOp::StrokeRect(StrokeRect {
        rect: r,
        radius,
        width,
        color,
    })
}

pub fn line(x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: Color) -> DrawOp {
    DrawOp::Line(Line {
        x0,
        y0,
        x1,
        y1,
        width,
        color,
    })
}

/// Read the settings JSON `init` receives into a serde type. Blank input gives `T::default()`;
/// missing keys do too only if `T` is `#[serde(default)]`, else they are an error like bad JSON.
pub fn settings<T: serde::de::DeserializeOwned + Default>(json: &str) -> Result<T, String> {
    if json.trim().is_empty() {
        return Ok(T::default());
    }
    serde_json::from_str(json).map_err(|e| format!("invalid settings: {e}"))
}

pub use serde;
