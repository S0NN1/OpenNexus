use std::path::{Path, PathBuf};

use opennexus_core::{Profile, ViewState};
use opennexus_render::Renderer;
use tiny_skia::Pixmap;

const PROFILE: &str = r##"
name = "Snap"

[[screen]]
name = "Home"
[[screen.element]]
kind = "button"
label = { text = "Media" }
accent = "#0a84ff"
[[screen.element]]
kind = "button"
label = { text = "Small", size = "xs" }
[[screen.element]]
kind = "button"
label = { text = "Large", size = "xl", color = "#ffd60a" }
background = { color = "#2c2c2e" }
[[screen.element]]
kind = "widget"
size = 3
plugin = "clock"

[[screen]]
name = "Sizes"
[[screen.element]]
kind = "button"
size = 2
label = { text = "Two slots" }
accent = "#30d158"
[[screen.element]]
kind = "button"
size = 4
label = { text = "A very long label that must be clipped inside four slots" }

[[screen]]
name = "Full"
[[screen.element]]
kind = "button"
size = 6
label = { text = "Six slots", size = "xl" }
accent = "#ff375f"
"##;

fn profile() -> Profile {
    Profile::from_toml(PROFILE, Path::new("tests/snapshots/profile.toml")).unwrap()
}

fn snap_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots")
}

fn check(name: &str, pm: &Pixmap) {
    opennexus_render::testing::assert_snapshot(&snap_dir().join(format!("{name}.png")), pm);
}

fn view(screen: usize, pressed: Option<usize>) -> ViewState {
    ViewState {
        profile: 0,
        screen,
        pressed,
    }
}

#[test]
fn home_screen() {
    let mut r = Renderer::new();
    check("home", r.render(&profile(), view(0, None)));
}

#[test]
fn pressed_state() {
    let mut r = Renderer::new();
    check("home_pressed", r.render(&profile(), view(0, Some(0))));
}

#[test]
fn sizes_and_clipping() {
    let mut r = Renderer::new();
    check("sizes", r.render(&profile(), view(1, None)));
}

#[test]
fn full_width_and_dots() {
    let mut r = Renderer::new();
    check("full", r.render(&profile(), view(2, None)));
}

#[test]
fn widget_draw_ops() {
    use opennexus_core::Color;
    use opennexus_render::WidgetContent;
    use opennexus_render::ops::{Align, DrawOp, Rect};
    let white = Color::rgb(242, 242, 247);
    let blue = Color::rgb(10, 132, 255);
    let mut r = Renderer::new();
    let pm = r.render_with(&profile(), view(0, None), &mut |i, w, h| {
        assert_eq!(i, 3, "only the widget element asks for content");
        // 3 slots = 316 px, minus 2 × 0.75 px outline inset and the 4 px side inset; 48 − 3 − 5 px tall.
        assert_eq!((w, h), (311, 40));
        let (w, h) = (w as f32, h as f32);
        WidgetContent::Ops(vec![
            DrawOp::Text {
                text: "12:34".into(),
                x: 10.0,
                y: h / 2.0,
                size: 20.0,
                color: white,
                align: Align::Start,
            },
            DrawOp::FillRect {
                rect: Rect {
                    x: 100.0,
                    y: 8.0,
                    w: w - 110.0,
                    h: h - 16.0,
                },
                radius: 4.0,
                color: Color::rgb(28, 28, 30),
            },
            DrawOp::Line {
                x0: 100.0,
                y0: 30.0,
                x1: w - 10.0,
                y1: 10.0,
                width: 1.5,
                color: blue,
            },
            DrawOp::Circle {
                cx: w - 10.0,
                cy: 10.0,
                r: 3.0,
                color: blue,
            },
            DrawOp::FillRect {
                rect: Rect {
                    x: -50.0,
                    y: -50.0,
                    w: 40.0,
                    h: 200.0,
                },
                radius: 0.0,
                color: Color::rgb(255, 0, 0),
            },
        ])
    });
    // The out-of-bounds red fill must not show left of the widget (x = 324).
    assert!((0..320).all(|x| {
        (0..48).all(|y| pm.pixel(x, y).unwrap().red() < 250 || pm.pixel(x, y).unwrap().green() > 200)
    }));
    check("widget_ops", pm);
}

#[test]
fn rgb_output_matches_pixmap() {
    let mut r = Renderer::new();
    let mut rgb = vec![0u8; 640 * 48 * 3];
    r.render_rgb(&profile(), view(0, None), &mut rgb);
    let pm = r.render(&profile(), view(0, None)).clone();
    let px = pm.pixel(5, 24).unwrap().demultiply();
    let i = (24 * 640 + 5) * 3;
    assert_eq!(&rgb[i..i + 3], &[px.red(), px.green(), px.blue()]);
}

const OPACITY: &str = r##"
name = "Opacity"

[[screen]]
name = "See-through"
background = { color = "#c0392b" }
button_opacity = 0.5
[[screen.element]]
kind = "button"
label = { text = "Screen 50%" }
[[screen.element]]
kind = "button"
label = { text = "Own 20%" }
background = { opacity = 0.2 }
[[screen.element]]
kind = "button"
label = { text = "Opaque" }
background = { color = "#1f2024", opacity = 1.0 }
"##;

#[test]
fn button_opacity_lets_the_background_through() {
    let p = Profile::from_toml(OPACITY, Path::new("tests/snapshots/profile.toml")).unwrap();
    let mut r = Renderer::new();
    let pm = r.render(&p, view(0, None)).clone();
    let red_at = |x: u32| pm.pixel(x, 8).unwrap().demultiply().red();
    assert!(red_at(130) > red_at(20), "20% shows more red than 50%");
    assert!(red_at(20) > red_at(240), "50% shows more red than opaque");
    assert_eq!(red_at(240), 0x1f, "an opaque button is its own colour");
    check("opacity", &pm);
    let pressed = r.render(&p, view(0, Some(1))).clone();
    let c = pressed.pixel(130, 8).unwrap().demultiply();
    assert_eq!((c.red(), c.green(), c.blue()), (0x34, 0x36, 0x3d));
}

fn animated_profile(tag: &str) -> Profile {
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::{Delay, Frame, Rgba, RgbaImage};
    let dir = std::env::temp_dir().join(format!("opennexus-anim-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut enc = GifEncoder::new(std::fs::File::create(dir.join("bg.gif")).unwrap());
    enc.set_repeat(Repeat::Infinite).unwrap();
    for c in [[200, 0, 0], [0, 200, 0], [0, 0, 200]] {
        let img = RgbaImage::from_pixel(160, 12, Rgba([c[0], c[1], c[2], 255]));
        enc.encode_frame(Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(100, 1)))
            .unwrap();
    }
    drop(enc);
    let text = r##"
name = "Anim"
[[screen]]
name = "Moving"
background = { image = "bg.gif" }
button_opacity = 0.3
[[screen.element]]
kind = "button"
label = { text = "Over it" }
"##;
    Profile::from_toml(text, &dir.join("profile.toml")).unwrap()
}

#[test]
fn animated_background_plays_and_stops_for_reduce_motion() {
    use std::time::Duration;
    let p = animated_profile("play");
    let mut r = Renderer::new();
    let px = |r: &mut Renderer| {
        let c = r.render(&p, view(0, None)).pixel(500, 24).unwrap().demultiply();
        [c.red(), c.green(), c.blue()]
    };
    r.set_clock(Duration::from_millis(30));
    assert!(px(&mut r)[0] > 150, "frame 1 is red");
    assert_eq!(
        r.next_frame_in(&p, view(0, None)),
        Some(Duration::from_millis(70))
    );
    check("animated_frame0", &r.render(&p, view(0, None)).clone());
    r.set_clock(Duration::from_millis(130));
    assert!(px(&mut r)[1] > 150, "frame 2 is green");
    r.set_clock(Duration::from_millis(330));
    assert!(px(&mut r)[0] > 150, "it loops");
    r.animate = false;
    r.set_clock(Duration::from_millis(230));
    assert!(px(&mut r)[0] > 150, "first frame only");
    assert_eq!(r.next_frame_in(&p, view(0, None)), None);
    std::fs::remove_dir_all(&p.dir).ok();
}

#[test]
fn background_plugin_draws_under_the_elements() {
    use opennexus_core::Color;
    use opennexus_render::ops::{DrawOp, Rect};
    use opennexus_render::{BACKGROUND, WidgetContent};
    let text = r##"
name = "P"
[[screen]]
name = "S"
background = { plugin = "waves", settings = { speed = 2 } }
[[screen.element]]
kind = "button"
label = { text = "On top" }
"##;
    let p = Profile::from_toml(text, Path::new("tests/snapshots/profile.toml")).unwrap();
    let mut r = Renderer::new();
    let mut asked = Vec::new();
    let pm = r
        .render_with(&p, view(0, None), &mut |i, w, h| {
            asked.push((i, w, h));
            WidgetContent::Ops(vec![DrawOp::FillRect {
                rect: Rect {
                    x: 0.0,
                    y: 0.0,
                    w: w as f32,
                    h: h as f32,
                },
                radius: 0.0,
                color: Color::rgb(0, 90, 160),
            }])
        })
        .clone();
    assert_eq!(asked, [(BACKGROUND, 640, 48)], "asked once, for the whole strip");
    let c = pm.pixel(500, 24).unwrap().demultiply();
    assert_eq!(
        (c.red(), c.green(), c.blue()),
        (0, 90, 160),
        "plugin fills the strip"
    );
    let b = pm.pixel(20, 10).unwrap().demultiply();
    assert_eq!(
        (b.red(), b.green(), b.blue()),
        (0x1f, 0x20, 0x24),
        "the button is on top"
    );
}

#[test]
fn live_states_light_buttons_and_outcomes_flash() {
    let mut r = Renderer::new();
    r.live = opennexus_render::Live {
        lit: [0].into_iter().collect(),
        flash: [(1, true), (2, false)].into_iter().collect(),
    };
    let lit = r.render(&profile(), view(0, None)).clone();
    check("live_states", &lit);
    r.live = Default::default();
    let pressed = r.render(&profile(), view(0, Some(0))).clone();
    let (w, x0) = (lit.width() as usize, 4usize);
    for y in 0..lit.height() as usize {
        for x in x0..100 {
            assert_eq!(lit.pixels()[y * w + x], pressed.pixels()[y * w + x], "({x}, {y})");
        }
    }
}
