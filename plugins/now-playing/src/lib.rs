//! Layouts by width: under 150 px is 1 slot, under 400 px is 2–3 slots, wider is 4–6.

use std::cell::RefCell;

use opennexus_plugin_sdk::serde::Deserialize;
use opennexus_plugin_sdk::{
    Align, Color, DrawOp, Image, MediaCommand, MediaInfo, Touch, TouchKind, Widget, color, export_widget,
    fill, host, parse_color, rect, settings, text_aligned,
};

#[derive(Deserialize)]
#[serde(crate = "opennexus_plugin_sdk::serde", default)]
struct Settings {
    /// Substring of the player's app id; "" for any player.
    source: String,
    color: String,
    /// Title scroll speed in px/s.
    scroll_speed: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            source: "spotify".into(),
            color: "auto".into(),
            scroll_speed: 30.0,
        }
    }
}

const TEXT: Color = color(242, 242, 247);
const DIM: Color = color(142, 142, 147);
const TRACK_BG: Color = color(58, 58, 60);
const FALLBACK_ACCENT: Color = color(48, 209, 88);
const SCROLL_PAUSE_MS: f32 = 1500.0;
const SCROLL_GAP: f32 = 40.0;
const TRANSITION_MS: u64 = 350;
const FRAME_MS: u32 = 33;
/// Keeps the cover off the rounded corners of the widget's box.
const ART_INSET: f32 = 5.0;

struct State {
    filter: String,
    fixed_accent: Option<Color>,
    speed: f32,
    info: Option<MediaInfo>,
    art: Option<(u32, u32, Vec<u8>)>,
    accent: Color,
    /// `uptime-ms` when the current track appeared.
    since: u64,
    /// Only when the track replaced another one: the first one a new instance shows is just there.
    slide: bool,
    /// From the last render, for `update` to pick its next interval.
    scrolling: bool,
    bar_px: f32,
    shows_times: bool,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.borrow_mut().as_mut().map(f))
}

fn fmt_time(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

fn with_alpha(mut c: Color, a: f32) -> Color {
    c.a = (f32::from(c.a) * a.clamp(0.0, 1.0)) as u8;
    c
}

/// Average art colour, lifted so it reads on black.
fn art_accent(rgba: &[u8]) -> Color {
    let (mut r, mut g, mut b, mut n) = (0u64, 0u64, 0u64, 0u64);
    for px in rgba.as_chunks::<4>().0 {
        // Skip near-black/near-white pixels; they say little about the cover's colour.
        let (pr, pg, pb) = (u64::from(px[0]), u64::from(px[1]), u64::from(px[2]));
        let (mx, mn) = (pr.max(pg).max(pb), pr.min(pg).min(pb));
        if mx < 40 || mn > 220 {
            continue;
        }
        r += pr;
        g += pg;
        b += pb;
        n += 1;
    }
    if n == 0 {
        return FALLBACK_ACCENT;
    }
    let (r, g, b) = ((r / n) as f32, (g / n) as f32, (b / n) as f32);
    let scale = 220.0 / r.max(g).max(b).max(1.0);
    color(
        (r * scale).min(255.0) as u8,
        (g * scale).min(255.0) as u8,
        (b * scale).min(255.0) as u8,
    )
}

fn ellipsize(s: &str, avail: f32, size: f32) -> String {
    let mut chars: Vec<char> = s.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let t: String = chars.iter().collect::<String>().trim_end().to_string() + "…";
        if host::measure_text(&t, size) <= avail {
            return t;
        }
    }
    "…".into()
}

/// Returns whether the text is scrolling.
#[allow(clippy::too_many_arguments)]
fn marquee(
    ops: &mut Vec<DrawOp>,
    s: &str,
    x: f32,
    y: f32,
    avail: f32,
    size: f32,
    c: Color,
    t_ms: f32,
    speed: f32,
    still: bool,
) -> bool {
    let w = host::measure_text(s, size);
    ops.push(DrawOp::PushClip(rect(x, 0.0, avail, 40.0)));
    let scrolls = w > avail && !still;
    if w <= avail {
        ops.push(text_aligned(s, x, y, size, c, Align::Start));
    } else if still {
        ops.push(text_aligned(
            ellipsize(s, avail, size),
            x,
            y,
            size,
            c,
            Align::Start,
        ));
    } else {
        let loop_px = w + SCROLL_GAP;
        let period = SCROLL_PAUSE_MS + loop_px / speed * 1000.0;
        let phase = t_ms % period;
        let off = if phase < SCROLL_PAUSE_MS {
            0.0
        } else {
            (phase - SCROLL_PAUSE_MS) / 1000.0 * speed
        };
        ops.push(text_aligned(s, x - off, y, size, c, Align::Start));
        ops.push(text_aligned(s, x - off + loop_px, y, size, c, Align::Start));
    }
    ops.push(DrawOp::PopClip);
    scrolls
}

fn progress(ops: &mut Vec<DrawOp>, x: f32, y: f32, w: f32, frac: f32, accent: Color, alpha: f32) {
    ops.push(fill(rect(x, y, w, 3.0), 1.5, with_alpha(TRACK_BG, alpha)));
    let filled = (w * frac.clamp(0.0, 1.0)).max(3.0);
    ops.push(fill(rect(x, y, filled, 3.0), 1.5, with_alpha(accent, alpha)));
}

fn draw_art(
    ops: &mut Vec<DrawOp>,
    art: &Option<(u32, u32, Vec<u8>)>,
    x: f32,
    y: f32,
    size: f32,
    accent: Color,
    playing: bool,
) {
    // The pause dimming takes the art's shape, so no undimmed corners show around it.
    let radius = if art.is_some() { 0.0 } else { 4.0 };
    match art {
        Some((w, h, rgba)) => ops.push(DrawOp::Image(Image {
            width: *w,
            height: *h,
            rgba: rgba.clone(),
            dest: rect(x, y, size, size),
        })),
        None => {
            ops.push(fill(rect(x, y, size, size), radius, color(44, 44, 46)));
            ops.push(text_aligned(
                "♪",
                x + size / 2.0,
                y + size / 2.0,
                size * 0.5,
                accent,
                Align::Center,
            ));
        }
    }
    if !playing {
        ops.push(fill(rect(x, y, size, size), radius, color(0, 0, 0)).dim(150));
        let (cx, cy, bh) = (x + size / 2.0, y + size / 2.0, size * 0.36);
        ops.push(fill(
            rect(cx - bh * 0.35, cy - bh / 2.0, bh * 0.22, bh),
            1.0,
            TEXT,
        ));
        ops.push(fill(
            rect(cx + bh * 0.13, cy - bh / 2.0, bh * 0.22, bh),
            1.0,
            TEXT,
        ));
    }
}

trait Dim {
    fn dim(self, alpha: u8) -> Self;
}

impl Dim for DrawOp {
    fn dim(self, alpha: u8) -> Self {
        match self {
            DrawOp::FillRect(mut f) => {
                f.color.a = alpha;
                DrawOp::FillRect(f)
            }
            other => other,
        }
    }
}

struct NowPlaying;

impl Widget for NowPlaying {
    fn init(settings_json: String) -> Result<(), String> {
        let s: Settings = settings(&settings_json)?;
        let fixed = (!s.color.eq_ignore_ascii_case("auto")).then(|| parse_color(&s.color, FALLBACK_ACCENT));
        let st = State {
            filter: s.source,
            fixed_accent: fixed,
            speed: s.scroll_speed.clamp(5.0, 200.0),
            info: None,
            art: None,
            accent: fixed.unwrap_or(FALLBACK_ACCENT),
            since: host::uptime_ms(),
            slide: false,
            scrolling: false,
            bar_px: 100.0,
            shows_times: false,
        };
        STATE.with(|c| *c.borrow_mut() = Some(st));
        Ok(())
    }

    fn update() -> Option<u32> {
        with(|s| {
            let now = host::uptime_ms();
            let info = host::media_now(&s.filter);
            let changed = info.as_ref().map(|i| i.track_key) != s.info.as_ref().map(|i| i.track_key);
            if changed {
                s.slide = s.info.is_some();
                s.since = now;
                s.art = info
                    .as_ref()
                    .and_then(|_| host::media_art(&s.filter))
                    .map(|a| (a.width, a.height, a.rgba));
                s.accent = s
                    .fixed_accent
                    .unwrap_or_else(|| s.art.as_ref().map_or(FALLBACK_ACCENT, |a| art_accent(&a.2)));
            }
            let animating = s.slide && now.saturating_sub(s.since) < TRANSITION_MS;
            let playing = info.as_ref().is_some_and(|i| i.playing);
            let duration = info.as_ref().map_or(0, |i| i.duration_ms);
            s.info = info;
            // 30 fps only while something moves every frame; otherwise redraw when the bar advances a pixel
            // or the times change.
            let animating = animating && !host::prefers_reduced_motion();
            if animating || (playing && s.scrolling) {
                FRAME_MS
            } else if playing {
                let per_px = (duration as f32 / s.bar_px.max(1.0)) as u32;
                let cap = if s.shows_times { 1000 } else { 2000 };
                per_px.clamp(100, cap)
            } else {
                500
            }
        })
    }

    fn render(width: u32, height: u32) -> Vec<DrawOp> {
        let (w, h) = (width as f32, height as f32);
        with(|s| {
            let mut ops = Vec::new();
            let Some(i) = s.info.clone() else {
                let msg = if w < 150.0 { "—" } else { "Nothing playing" };
                ops.push(text_aligned(msg, w / 2.0, h / 2.0, 11.0, DIM, Align::Center));
                return ops;
            };
            let still = host::prefers_reduced_motion();
            let t = host::uptime_ms().saturating_sub(s.since);
            let k = if still || !s.slide {
                1.0
            } else {
                ease_out(t as f32 / TRANSITION_MS as f32)
            };
            let (dy, alpha) = ((1.0 - k) * 8.0, k);
            let frac = if i.duration_ms > 0 {
                i.position_ms as f32 / i.duration_ms as f32
            } else {
                0.0
            };
            let scroll_t = t as f32;

            if width < 150 {
                let size = (h - ART_INSET - 9.0).min(w - 2.0 * ART_INSET);
                draw_art(
                    &mut ops,
                    &s.art,
                    (w - size) / 2.0,
                    ART_INSET + dy,
                    size,
                    s.accent,
                    i.playing,
                );
                progress(&mut ops, 6.0, h - 4.0, w - 12.0, frac, s.accent, alpha);
                (s.scrolling, s.bar_px, s.shows_times) = (false, w - 12.0, false);
                return ops;
            }

            let art_size = h - 2.0 * ART_INSET;
            draw_art(
                &mut ops,
                &s.art,
                ART_INSET,
                ART_INSET + dy,
                art_size,
                s.accent,
                i.playing,
            );
            let tx = ART_INSET + art_size + 7.0;
            let avail = w - tx - 8.0;
            let title_c = with_alpha(TEXT, alpha);
            let dim_c = with_alpha(DIM, alpha);
            let mut scrolling = false;
            if width < 400 {
                scrolling |= marquee(
                    &mut ops,
                    &i.title,
                    tx,
                    11.0 + dy,
                    avail,
                    13.0,
                    title_c,
                    scroll_t,
                    s.speed,
                    still,
                );
                scrolling |= marquee(
                    &mut ops,
                    &i.artist,
                    tx,
                    25.0 + dy,
                    avail,
                    10.0,
                    dim_c,
                    scroll_t,
                    s.speed,
                    still,
                );
                progress(&mut ops, tx, h - 6.0, avail, frac, s.accent, alpha);
            } else {
                let times = format!("{} / {}", fmt_time(i.position_ms), fmt_time(i.duration_ms));
                let tw = host::measure_text(&times, 10.0);
                scrolling |= marquee(
                    &mut ops,
                    &i.title,
                    tx,
                    11.0 + dy,
                    avail,
                    14.0,
                    title_c,
                    scroll_t,
                    s.speed,
                    still,
                );
                scrolling |= marquee(
                    &mut ops,
                    &i.artist,
                    tx,
                    26.0 + dy,
                    avail - tw - 12.0,
                    10.0,
                    dim_c,
                    scroll_t,
                    s.speed,
                    still,
                );
                ops.push(text_aligned(times, w - 8.0, 26.0, 10.0, dim_c, Align::End));
                progress(&mut ops, tx, h - 6.0, avail, frac, s.accent, alpha);
            }
            (s.scrolling, s.bar_px, s.shows_times) = (scrolling, avail, width >= 400);
            ops
        })
        .unwrap_or_default()
    }

    fn on_touch(touch: Touch) -> bool {
        with(|s| {
            let cmd = match touch.kind {
                TouchKind::Tap => MediaCommand::PlayPause,
                TouchKind::Hold => MediaCommand::Next,
                _ => return false,
            };
            host::media_control(cmd, &s.filter);
            // Optimistic UI: flip the play state right away; the next poll confirms it.
            if let (MediaCommand::PlayPause, Some(i)) = (cmd, s.info.as_mut()) {
                i.playing = !i.playing;
            }
            true
        })
        .unwrap_or(false)
    }
}

export_widget!(NowPlaying with_types_in opennexus_plugin_sdk::bindings);
