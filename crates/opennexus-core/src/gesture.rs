use std::time::{Duration, Instant};

pub const DRAG_PX: u32 = 40;
/// Qt's pressAndHold default.
pub const HOLD: Duration = Duration::from_millis(800);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GestureKind {
    Tap,
    Hold,
    /// `dx` is end minus start (positive: finger moved right).
    Swipe {
        dx: i32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gesture {
    pub kind: GestureKind,
    pub x: u32,
}

#[derive(Debug, Clone, Copy)]
struct Down {
    x0: u32,
    t0: Instant,
    x: u32,
    dragging: bool,
    held: bool,
}

#[derive(Debug, Clone)]
pub struct GestureRecognizer {
    drag_px: u32,
    hold: Duration,
    down: Option<Down>,
}

impl Default for GestureRecognizer {
    fn default() -> Self {
        Self::new(DRAG_PX, HOLD)
    }
}

impl GestureRecognizer {
    pub fn new(drag_px: u32, hold: Duration) -> Self {
        Self {
            drag_px,
            hold,
            down: None,
        }
    }

    pub fn is_dragging(&self) -> bool {
        self.down.is_some_and(|d| d.dragging)
    }

    pub fn hold_deadline(&self) -> Option<Instant> {
        self.down
            .filter(|d| !d.dragging && !d.held)
            .map(|d| d.t0 + self.hold)
    }

    pub fn feed(&mut self, pressed: bool, x: u32, now: Instant) -> Option<Gesture> {
        if pressed {
            let d = self.down.get_or_insert(Down {
                x0: x,
                t0: now,
                x,
                dragging: false,
                held: false,
            });
            d.x = x;
            if d.x.abs_diff(d.x0) >= self.drag_px {
                d.dragging = true;
            }
            return self.tick(now);
        }
        let d = self.down.take()?;
        if d.dragging {
            Some(Gesture {
                kind: GestureKind::Swipe {
                    dx: d.x as i32 - d.x0 as i32,
                },
                x: d.x0,
            })
        } else if !d.held {
            Some(Gesture {
                kind: GestureKind::Tap,
                x: d.x0,
            })
        } else {
            None
        }
    }

    pub fn tick(&mut self, now: Instant) -> Option<Gesture> {
        let d = self.down.as_mut()?;
        if !d.dragging && !d.held && now.duration_since(d.t0) >= self.hold {
            d.held = true;
            return Some(Gesture {
                kind: GestureKind::Hold,
                x: d.x0,
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    #[test]
    fn tap_swipe_hold() {
        let t = Instant::now();
        let mut g = GestureRecognizer::default();
        assert_eq!(g.feed(true, 50, t), None);
        assert_eq!(g.feed(false, 0, at(t, 100)).unwrap().kind, GestureKind::Tap);

        g.feed(true, 50, at(t, 1000));
        g.feed(true, 200, at(t, 1100));
        assert!(g.is_dragging());
        assert_eq!(
            g.feed(false, 0, at(t, 1200)).unwrap().kind,
            GestureKind::Swipe { dx: 150 }
        );

        g.feed(true, 50, at(t, 2000));
        assert_eq!(g.tick(at(t, 2900)).unwrap().kind, GestureKind::Hold);
        assert_eq!(g.tick(at(t, 3000)), None, "hold fires once");
        assert_eq!(g.feed(false, 0, at(t, 3000)), None, "no tap after hold");
    }

    #[test]
    fn release_reports_zero_x_but_gesture_keeps_start() {
        let t = Instant::now();
        let mut g = GestureRecognizer::default();
        g.feed(true, 531, t);
        assert_eq!(
            g.feed(false, 0, at(t, 50)),
            Some(Gesture {
                kind: GestureKind::Tap,
                x: 531
            })
        );
    }

    #[test]
    fn hold_deadline() {
        let t = Instant::now();
        let mut g = GestureRecognizer::default();
        assert_eq!(g.hold_deadline(), None);
        g.feed(true, 10, t);
        assert_eq!(g.hold_deadline(), Some(t + HOLD));
    }
}
