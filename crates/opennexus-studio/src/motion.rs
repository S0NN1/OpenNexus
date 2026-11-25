//! Springs keep position and velocity in egui's memory, so a value can change target mid-motion
//! without a jump. One not drawn for [`STALE`] seconds snaps to its target instead of flying in.

use egui::{Context, Id, Rect, Vec2, pos2, vec2};
use opennexus_theme::Tokens;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spring {
    /// Selection and reflow.
    Default,
    /// Press and lift.
    Press,
    /// Overshoots: only after a gesture carried momentum (a drop).
    Momentum,
    /// The strip's own page settle, so the studio's screen slide reads as the same device.
    Page,
}

impl Spring {
    /// (stiffness, damping) for a unit mass.
    fn params(self) -> (f32, f32) {
        let name = match self {
            Self::Default => "spring-default",
            Self::Press => "spring-press",
            Self::Momentum => "spring-momentum",
            Self::Page => "spring-page",
        };
        let t = Tokens::get();
        (
            t.motion(&format!("{name}-stiffness")),
            t.motion(&format!("{name}-damping")),
        )
    }
}

#[derive(Debug, Clone, Copy)]
struct State {
    x: f32,
    v: f32,
    t: f64,
}

const STALE: f64 = 0.25;
/// Integration step: small enough to stay stable for the stiffest token.
const STEP: f32 = 1.0 / 240.0;
/// At rest when closer than `x` and slower than `v` per second.
#[derive(Debug, Clone, Copy)]
struct Rest {
    x: f32,
    v: f32,
}

const REST_POINTS: Rest = Rest { x: 0.05, v: 1.0 };
/// For values around 0..1, such as the screen slide in strip widths: well under a point.
const REST_FRACTION: Rest = Rest { x: 0.0005, v: 0.01 };

fn reduced_id() -> Id {
    Id::unique("motion-reduced")
}

pub fn set_reduced(ctx: &Context, reduced: bool) {
    ctx.data_mut(|d| d.insert_temp(reduced_id(), reduced));
}

pub fn reduced(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp(reduced_id())).unwrap_or(false)
}

/// For a value around 0..1; [`rect`] animates points.
pub fn value(ctx: &Context, id: Id, target: f32, spring: Spring) -> f32 {
    advance(ctx, id, target, spring, REST_FRACTION)
}

fn advance(ctx: &Context, id: Id, target: f32, spring: Spring, rest: Rest) -> f32 {
    let now = ctx.input(|i| i.time);
    let prev = ctx.data(|d| d.get_temp::<State>(id));
    let state = match prev {
        Some(s) if !reduced(ctx) && now - s.t < STALE => step(s, target, (now - s.t) as f32, spring, rest),
        _ => State {
            x: target,
            v: 0.0,
            t: now,
        },
    };
    let state = State { t: now, ..state };
    ctx.data_mut(|d| d.insert_temp(id, state));
    if state.x != target {
        ctx.request_repaint();
    }
    state.x
}

/// `v` is per second.
pub fn set(ctx: &Context, id: Id, x: f32, v: f32) {
    let t = ctx.input(|i| i.time);
    ctx.data_mut(|d| d.insert_temp(id, State { x, v, t }));
    ctx.request_repaint();
}

/// Position and velocity; `None` once stale.
pub fn current(ctx: &Context, id: Id) -> Option<(f32, f32)> {
    let now = ctx.input(|i| i.time);
    ctx.data(|d| d.get_temp::<State>(id))
        .filter(|s| now - s.t < STALE)
        .map(|s| (s.x, s.v))
}

/// Also true for a spring that was never started.
pub fn settled(ctx: &Context, id: Id, target: f32) -> bool {
    ctx.data(|d| d.get_temp::<State>(id))
        .is_none_or(|s| s.x == target)
}

fn step(mut s: State, target: f32, dt: f32, spring: Spring, rest: Rest) -> State {
    let (k, c) = spring.params();
    // Semi-implicit Euler (`v` before `x`) in fixed steps, stable however long the frame was.
    let mut left = dt.min(0.1);
    while left > 0.0 {
        let h = left.min(STEP);
        let a = -k * (s.x - target) - c * s.v;
        s.v += a * h;
        s.x += s.v * h;
        left -= h;
    }
    if (s.x - target).abs() < rest.x && s.v.abs() < rest.v {
        s.x = target;
        s.v = 0.0;
    }
    s
}

pub fn rect(ctx: &Context, id: Id, target: Rect, spring: Spring) -> Rect {
    let x = advance(ctx, id.with("x"), target.min.x, spring, REST_POINTS);
    let y = advance(ctx, id.with("y"), target.min.y, spring, REST_POINTS);
    let w = advance(ctx, id.with("w"), target.width(), spring, REST_POINTS);
    let h = advance(ctx, id.with("h"), target.height(), spring, REST_POINTS);
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

/// `velocity` is in points per second.
pub fn set_rect(ctx: &Context, id: Id, from: Rect, velocity: Vec2) {
    set(ctx, id.with("x"), from.min.x, velocity.x);
    set(ctx, id.with("y"), from.min.y, velocity.y);
    set(ctx, id.with("w"), from.width(), 0.0);
    set(ctx, id.with("h"), from.height(), 0.0);
}

pub fn forget_rect(ctx: &Context, id: Id) {
    ctx.data_mut(|d| {
        for k in ["x", "y", "w", "h"] {
            d.remove::<State>(id.with(k));
        }
    });
}

pub fn rect_settled(ctx: &Context, id: Id, target: Rect) -> bool {
    settled(ctx, id.with("x"), target.min.x)
        && settled(ctx, id.with("y"), target.min.y)
        && settled(ctx, id.with("w"), target.width())
        && settled(ctx, id.with("h"), target.height())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(spring: Spring, from: f32, v: f32, target: f32, secs: f32) -> (f32, f32) {
        run_to(REST_POINTS, spring, from, v, target, secs)
    }

    fn run_to(rest: Rest, spring: Spring, from: f32, v: f32, target: f32, secs: f32) -> (f32, f32) {
        let mut s = State { x: from, v, t: 0.0 };
        let mut peak = from;
        let mut t = 0.0;
        while t < secs {
            s = step(s, target, 1.0 / 60.0, spring, rest);
            peak = peak.max(s.x);
            t += 1.0 / 60.0;
        }
        (s.x, peak)
    }

    #[test]
    fn critically_damped_settles_without_overshoot() {
        let (x, peak) = run(Spring::Default, 0.0, 0.0, 100.0, 1.5);
        assert_eq!(x, 100.0, "at rest after 1.5 s");
        assert!(peak <= 100.0, "no overshoot, peak {peak}");
    }

    #[test]
    fn momentum_overshoots_a_little_and_settles() {
        let (x, peak) = run(Spring::Momentum, 0.0, 0.0, 100.0, 2.0);
        assert_eq!(x, 100.0);
        assert!(peak > 100.0 && peak < 105.0, "small overshoot, peak {peak}");
    }

    #[test]
    fn a_screen_slide_eases_all_the_way_in() {
        let mut s = State {
            x: 1.0,
            v: 0.0,
            t: 0.0,
        };
        for _ in 0..90 {
            let before = s.x;
            s = step(s, 0.0, 1.0 / 60.0, Spring::Page, REST_FRACTION);
            if s.x == 0.0 {
                assert!(before.abs() * 640.0 < 1.0, "jumped {} px", before * 640.0);
                return;
            }
        }
        panic!("not at rest after 1.5 s");
    }

    #[test]
    fn press_is_faster_than_default() {
        let (press, _) = run(Spring::Press, 0.0, 0.0, 100.0, 0.2);
        let (default, _) = run(Spring::Default, 0.0, 0.0, 100.0, 0.2);
        assert!(press > default, "press {press} vs default {default}");
    }

    #[test]
    fn handed_velocity_carries_on() {
        let s = step(
            State {
                x: 0.0,
                v: -500.0,
                t: 0.0,
            },
            100.0,
            1.0 / 60.0,
            Spring::Momentum,
            REST_POINTS,
        );
        assert!(s.x < 0.0, "x {}", s.x);
    }
}
