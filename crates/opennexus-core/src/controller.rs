//! Follows iCUE (docs/protocol.md section 6): screens wrap, and a swipe never fires a button's action.

use std::time::Instant;

use crate::config::{Action, Direction, Profile, Screen};
use crate::gesture::{Gesture, GestureKind, GestureRecognizer};
use crate::layout::{self, Placement};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Redraw,
    /// The action, and the index of the element it came from on the current screen (None: the
    /// studio's "Test on strip").
    Run(Action, Option<usize>),
    ProfileChanged(String),
    /// `x` is relative to the element's left edge.
    WidgetTouch {
        element: usize,
        hold: bool,
        x: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewState {
    pub profile: usize,
    pub screen: usize,
    pub pressed: Option<usize>,
}

#[derive(Debug)]
pub struct Controller {
    profiles: Vec<Profile>,
    view: ViewState,
    gestures: GestureRecognizer,
}

impl Controller {
    pub fn new(profiles: Vec<Profile>, active: Option<&str>) -> Self {
        assert!(!profiles.is_empty() && profiles.iter().all(|p| !p.screens.is_empty()));
        let profile = active.and_then(|n| find(&profiles, n)).unwrap_or(0);
        Self {
            profiles,
            view: ViewState {
                profile,
                screen: 0,
                pressed: None,
            },
            gestures: Default::default(),
        }
    }

    pub fn reload(&mut self, profiles: Vec<Profile>) -> Vec<Effect> {
        assert!(!profiles.is_empty() && profiles.iter().all(|p| !p.screens.is_empty()));
        let (pname, sname) = (self.profile().name.clone(), self.screen().name.clone());
        self.profiles = profiles;
        self.view.profile = find(&self.profiles, &pname).unwrap_or(0);
        self.view.screen = self
            .profile()
            .screens
            .iter()
            .position(|s| s.name == sname)
            .unwrap_or(0);
        self.view.pressed = None;
        self.gestures = GestureRecognizer::default();
        vec![Effect::Redraw]
    }

    pub fn profiles(&self) -> &[Profile] {
        &self.profiles
    }
    pub fn view(&self) -> ViewState {
        self.view
    }
    pub fn profile(&self) -> &Profile {
        &self.profiles[self.view.profile]
    }
    pub fn screen(&self) -> &Screen {
        &self.profile().screens[self.view.screen]
    }

    pub fn placements(&self) -> Vec<Placement> {
        self.screen().placements()
    }

    /// When to call [`Controller::tick`] next so a hold can fire; None when none is pending.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.gestures.hold_deadline()
    }

    pub fn touch(&mut self, pressed: bool, x: u32, now: Instant) -> Vec<Effect> {
        let mut fx = Vec::new();
        if pressed {
            let hit = if self.gestures.is_dragging() {
                None
            } else {
                self.hit(x)
            };
            self.set_pressed(hit, &mut fx);
        }
        let g = self.gestures.feed(pressed, x, now);
        if self.gestures.is_dragging() {
            self.set_pressed(None, &mut fx);
        }
        if let Some(g) = g {
            self.gesture(g, &mut fx);
        }
        fx
    }

    pub fn tick(&mut self, now: Instant) -> Vec<Effect> {
        let mut fx = Vec::new();
        if let Some(g) = self.gestures.tick(now) {
            self.gesture(g, &mut fx);
        }
        fx
    }

    pub fn switch_screen(&mut self, target: Option<&str>, dir: Option<Direction>) -> Vec<Effect> {
        let n = self.profile().screens.len();
        let next = match target {
            Some(name) => match self.profile().screens.iter().position(|s| s.name == name) {
                Some(i) => i,
                None => return Vec::new(),
            },
            None => step(self.view.screen, n, dir),
        };
        self.view.screen = next;
        self.view.pressed = None;
        vec![Effect::Redraw]
    }

    pub fn switch_profile(&mut self, target: Option<&str>, dir: Option<Direction>) -> Vec<Effect> {
        let next = match target {
            Some(name) => match find(&self.profiles, name) {
                Some(i) => i,
                None => return Vec::new(),
            },
            None => step(self.view.profile, self.profiles.len(), dir),
        };
        if next == self.view.profile && target.is_some() {
            return Vec::new();
        }
        self.view = ViewState {
            profile: next,
            screen: 0,
            pressed: None,
        };
        vec![
            Effect::ProfileChanged(self.profile().name.clone()),
            Effect::Redraw,
        ]
    }

    fn hit(&self, x: u32) -> Option<usize> {
        layout::hit(&self.placements(), x).map(|p| p.index)
    }

    fn set_pressed(&mut self, el: Option<usize>, fx: &mut Vec<Effect>) {
        if self.view.pressed != el {
            self.view.pressed = el;
            push_redraw(fx);
        }
    }

    fn gesture(&mut self, g: Gesture, fx: &mut Vec<Effect>) {
        if !matches!(g.kind, GestureKind::Hold) {
            self.set_pressed(None, fx);
        }
        let source;
        let action = match g.kind {
            GestureKind::Swipe { dx } => {
                // Finger moving right reveals the previous page, as on a phone.
                let dir = if dx > 0 { Direction::Prev } else { Direction::Next };
                fx.extend(self.switch_screen(None, Some(dir)));
                return;
            }
            GestureKind::Tap | GestureKind::Hold => {
                let Some(p) = layout::hit(&self.placements(), g.x).copied() else {
                    return;
                };
                let i = p.index;
                source = Some(i);
                let e = &self.screen().elements[i];
                if matches!(e.kind, crate::config::ElementKind::Widget { .. }) {
                    fx.push(Effect::WidgetTouch {
                        element: i,
                        hold: matches!(g.kind, GestureKind::Hold),
                        x: g.x - p.x0,
                    });
                }
                if matches!(g.kind, GestureKind::Tap) {
                    e.on_tap.clone()
                } else {
                    e.on_hold.clone()
                }
            }
        };
        match action {
            Some(Action::Screen { target, direction }) => {
                fx.extend(self.switch_screen(target.as_deref(), direction))
            }
            Some(Action::Profile { target, direction }) => {
                fx.extend(self.switch_profile(target.as_deref(), direction))
            }
            Some(other) => fx.push(Effect::Run(other, source)),
            None => {}
        }
        dedup_redraw(fx);
    }
}

fn find(profiles: &[Profile], name: &str) -> Option<usize> {
    profiles.iter().position(|p| p.name.eq_ignore_ascii_case(name))
}

fn step(i: usize, n: usize, dir: Option<Direction>) -> usize {
    match dir {
        Some(Direction::Prev) => (i + n - 1) % n,
        _ => (i + 1) % n,
    }
}

fn push_redraw(fx: &mut Vec<Effect>) {
    if !fx.contains(&Effect::Redraw) {
        fx.push(Effect::Redraw);
    }
}

fn dedup_redraw(fx: &mut Vec<Effect>) {
    if let Some(first) = fx.iter().position(|e| *e == Effect::Redraw) {
        let mut i = first + 1;
        while i < fx.len() {
            if fx[i] == Effect::Redraw {
                fx.remove(i);
            } else {
                i += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use super::*;
    use crate::config::{MediaKey, Profile};

    const DEFAULT: &str = r##"
name = "Default"
[[screen]]
name = "Home"
[[screen.element]]
kind = "button"
label = { text = "Media >" }
on_tap = { action = "screen", target = "Media" }
[[screen.element]]
kind = "button"
label = { text = "Bright 20" }
on_tap = { action = "brightness", value = 20 }
[[screen.element]]
kind = "button"
label = { text = "Bright 100" }
on_tap = { action = "brightness", value = 100 }
[[screen.element]]
kind = "button"
label = { text = "Play" }
on_tap = { action = "media", key = "play_pause" }
[[screen.element]]
kind = "button"
size = 2
label = { text = "Profile: Default" }
on_tap = { action = "profile", direction = "next" }
on_hold = { action = "profile", target = "Gaming" }
[[screen]]
name = "Media"
[[screen.element]]
kind = "button"
label = { text = "< Home" }
on_tap = { action = "screen", target = "Home" }
"##;
    const GAMING: &str = r##"
name = "Gaming"
[[screen]]
name = "Game"
[[screen.element]]
kind = "button"
size = 3
label = { text = "GAMING" }
[[screen.element]]
kind = "button"
label = { text = "Dim" }
on_tap = { action = "brightness", value = 10 }
[[screen.element]]
kind = "button"
size = 2
label = { text = "< Default" }
on_tap = { action = "profile", target = "Default" }
"##;

    fn ctl() -> (Controller, Instant) {
        let p = |s| Profile::from_toml(s, Path::new("p/profile.toml")).unwrap();
        (Controller::new(vec![p(DEFAULT), p(GAMING)], None), Instant::now())
    }

    fn tap(c: &mut Controller, x: u32, t: Instant) -> Vec<Effect> {
        let mut fx = c.touch(true, x, t);
        fx.extend(c.touch(false, 0, t + Duration::from_millis(90)));
        fx
    }

    fn swipe(c: &mut Controller, from: u32, to: u32, t: Instant) {
        c.touch(true, from, t);
        c.touch(true, to, t + Duration::from_millis(100));
        c.touch(false, 0, t + Duration::from_millis(200));
    }

    #[test]
    fn tap_switches_screen_and_runs_actions() {
        let (mut c, t) = ctl();
        tap(&mut c, 50, t);
        assert_eq!(c.screen().name, "Media");
        tap(&mut c, 50, t);
        assert_eq!(c.screen().name, "Home");
        let fx = tap(&mut c, 150, t);
        assert!(fx.contains(&Effect::Run(Action::Brightness { value: 20 }, Some(1))));
        let fx = tap(&mut c, 350, t);
        assert!(fx.contains(&Effect::Run(
            Action::Media {
                key: MediaKey::PlayPause
            },
            Some(3)
        )));
    }

    #[test]
    fn swipe_wraps_and_fires_no_action() {
        let (mut c, t) = ctl();
        c.touch(true, 150, t);
        assert_eq!(c.view().pressed, Some(1));
        c.touch(true, 20, t + Duration::from_millis(100));
        assert_eq!(c.view().pressed, None, "drag cancels the press");
        let fx = c.touch(false, 0, t + Duration::from_millis(200));
        assert!(!fx.iter().any(|e| matches!(e, Effect::Run(..))));
        assert_eq!(c.screen().name, "Media");
        swipe(&mut c, 20, 300, t);
        assert_eq!(c.screen().name, "Home");
        swipe(&mut c, 20, 300, t);
        assert_eq!(c.screen().name, "Media", "wraps from first to last");
    }

    #[test]
    fn profile_switch_by_tap_target_and_hold() {
        let (mut c, t) = ctl();
        let fx = tap(&mut c, 500, t);
        assert_eq!(c.profile().name, "Gaming");
        assert!(fx.contains(&Effect::ProfileChanged("Gaming".into())));
        tap(&mut c, 500, t);
        assert_eq!(c.profile().name, "Default");

        // The press recorded in docs/protocol.md section 6 (Live capture).
        c.touch(true, 531, t);
        assert_eq!(c.next_deadline(), Some(t + Duration::from_millis(800)));
        assert!(c.tick(t + Duration::from_millis(500)).is_empty());
        c.tick(t + Duration::from_millis(805));
        assert_eq!(c.profile().name, "Gaming");
        let fx = c.touch(false, 0, t + Duration::from_millis(1650));
        assert!(
            !fx.iter()
                .any(|e| matches!(e, Effect::Run(..) | Effect::ProfileChanged(_)))
        );
    }

    #[test]
    fn pressed_state_and_gaps() {
        let (mut c, t) = ctl();
        assert_eq!(c.touch(true, 104, t), Vec::<Effect>::new(), "gap hits nothing");
        c.touch(false, 0, t);
        assert_eq!(c.touch(true, 120, t), vec![Effect::Redraw]);
        assert_eq!(c.view().pressed, Some(1));
        assert_eq!(
            c.touch(true, 121, t),
            Vec::<Effect>::new(),
            "no redraw spam while held"
        );
    }

    #[test]
    fn reload_keeps_position() {
        let (mut c, t) = ctl();
        tap(&mut c, 50, t);
        let profiles = c.profiles().to_vec();
        assert_eq!(c.reload(profiles), vec![Effect::Redraw]);
        assert_eq!(
            (c.profile().name.as_str(), c.screen().name.as_str()),
            ("Default", "Media")
        );
    }

    #[test]
    fn widget_touches_are_forwarded_with_local_x() {
        let toml = r##"
name = "W"
[[screen]]
name = "S"
[[screen.element]]
kind = "button"
label = { text = "B" }
[[screen.element]]
kind = "widget"
size = 2
plugin = "now-playing"
"##;
        let p = Profile::from_toml(toml, Path::new("p/profile.toml")).unwrap();
        let mut c = Controller::new(vec![p], None);
        let t = Instant::now();
        let fx = tap(&mut c, 150, t);
        assert!(fx.contains(&Effect::WidgetTouch {
            element: 1,
            hold: false,
            x: 42
        }));
        c.touch(true, 300, t);
        let fx = c.tick(t + Duration::from_millis(850));
        assert!(fx.contains(&Effect::WidgetTouch {
            element: 1,
            hold: true,
            x: 192
        }));
    }
}
