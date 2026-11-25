//! The only place that walks by-name references. Matching follows whoever looks a name up:
//! profiles ignore ASCII case, screens and connections are exact.
//!
//! Saved library buttons belong to no profile, so screen renames and counts leave them alone.
//! An uninstalled plugin has no manifest, so its settings are neither counted nor renamed.

use std::collections::{BTreeMap, BTreeSet};

use crate::config::{Action, AppConfig, Element, ElementKind, Screen};

/// The plugin settings that name a connection, as `(plugin id, setting key)`.
pub type ConnectionSettings = BTreeSet<(String, String)>;

#[derive(Debug, Clone, Copy)]
pub enum Reference<'a> {
    Screen(&'a str),
    Profile(&'a str),
    Connection(&'a str, &'a ConnectionSettings),
}

/// A holder counts once, however often it points at the thing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Uses {
    pub buttons: usize,
    pub widgets: usize,
    pub backgrounds: usize,
    pub rules: usize,
}

pub fn uses<'a>(
    of: Reference,
    screens: impl IntoIterator<Item = &'a Screen>,
    buttons: &[Element],
    app: &AppConfig,
) -> Uses {
    let settings = match of {
        Reference::Connection(_, settings) => Some(settings),
        Reference::Screen(_) | Reference::Profile(_) => None,
    };
    let mut n = Uses::default();
    let count = |e: &Element, n: &mut Uses| {
        let mut e = e.clone();
        let mut found = false;
        element_names(&mut e, settings, &mut |kind, name| found |= of.names(kind, name));
        if found {
            match e.kind {
                ElementKind::Button { .. } => n.buttons += 1,
                ElementKind::Widget { .. } => n.widgets += 1,
            }
        }
    };
    for s in screens {
        for e in &s.elements {
            count(e, &mut n);
        }
        let mut found = false;
        background_names(&mut s.clone(), settings, &mut |kind, name| {
            found |= of.names(kind, name)
        });
        n.backgrounds += usize::from(found);
    }
    if !matches!(of, Reference::Screen(_)) {
        for e in buttons {
            count(e, &mut n);
        }
    }
    n.rules = app
        .auto_switch
        .iter()
        .filter(|r| of.names(Kind::Profile, &r.profile))
        .count();
    n
}

/// Applied to every holder at once: each reference is looked up once, so a swap works.
#[derive(Debug, Clone, Copy)]
pub enum Retarget<'a> {
    /// Old name to new name, for the screens of one profile.
    Screens(&'a BTreeMap<String, String>),
    Profile {
        from: &'a str,
        to: &'a str,
    },
    Connection {
        from: &'a str,
        to: &'a str,
        settings: &'a ConnectionSettings,
    },
}

impl Retarget<'_> {
    /// Rewrite what `screens` point at, not their own names. True if anything changed.
    pub fn screens(&self, screens: &mut [Screen]) -> bool {
        let mut changed = false;
        let mut visit = |kind, name: &mut String| changed |= self.apply(kind, name);
        for s in screens {
            for e in &mut s.elements {
                element_names(e, self.settings(), &mut visit);
            }
            background_names(s, self.settings(), &mut visit);
        }
        changed
    }

    /// A screen rename changes nothing here (see the module docs). True if anything changed.
    pub fn buttons(&self, buttons: &mut [Element]) -> bool {
        if matches!(self, Retarget::Screens(_)) {
            return false;
        }
        let mut changed = false;
        for e in buttons {
            element_names(e, self.settings(), &mut |kind, name| {
                changed |= self.apply(kind, name)
            });
        }
        changed
    }

    pub fn app(&self, app: &mut AppConfig) -> bool {
        let mut changed = false;
        let rules = app.auto_switch.iter_mut().map(|r| &mut r.profile);
        for name in app.active_profile.iter_mut().chain(rules) {
            changed |= self.apply(Kind::Profile, name);
        }
        changed
    }

    fn settings(&self) -> Option<&ConnectionSettings> {
        match self {
            Retarget::Connection { settings, .. } => Some(settings),
            Retarget::Screens(_) | Retarget::Profile { .. } => None,
        }
    }

    fn apply(&self, kind: Kind, name: &mut String) -> bool {
        let new = match *self {
            Retarget::Screens(map) if kind == Kind::Screen => map.get(name.as_str()).map(String::as_str),
            Retarget::Profile { from, to } => Reference::Profile(from).names(kind, name).then_some(to),
            Retarget::Connection { from, to, settings } => Reference::Connection(from, settings)
                .names(kind, name)
                .then_some(to),
            Retarget::Screens(_) => None,
        };
        match new {
            Some(new) if new != name => {
                *name = new.to_string();
                true
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Screen,
    Profile,
    Connection,
}

impl Reference<'_> {
    fn names(&self, kind: Kind, name: &str) -> bool {
        match *self {
            Reference::Screen(n) => kind == Kind::Screen && n == name,
            Reference::Profile(n) => kind == Kind::Profile && n.eq_ignore_ascii_case(name),
            Reference::Connection(n, _) => kind == Kind::Connection && n == name,
        }
    }
}

fn element_names(
    e: &mut Element,
    settings: Option<&ConnectionSettings>,
    f: &mut impl FnMut(Kind, &mut String),
) {
    for action in [&mut e.on_tap, &mut e.on_hold].into_iter().flatten() {
        action_names(action, f);
    }
    match &mut e.kind {
        ElementKind::Button { state, .. } => {
            if let Some(s) = state {
                f(Kind::Connection, &mut s.connection);
            }
        }
        ElementKind::Widget {
            plugin,
            settings: values,
        } => plugin_names(plugin, values, settings, f),
    }
}

fn background_names(
    s: &mut Screen,
    settings: Option<&ConnectionSettings>,
    f: &mut impl FnMut(Kind, &mut String),
) {
    if let Some(plugin) = &s.background.plugin {
        plugin_names(plugin, &mut s.background.settings, settings, f);
    }
}

fn plugin_names(
    plugin: &str,
    values: &mut toml::Table,
    settings: Option<&ConnectionSettings>,
    f: &mut impl FnMut(Kind, &mut String),
) {
    for (_, key) in settings.into_iter().flatten().filter(|(p, _)| p == plugin) {
        if let Some(toml::Value::String(name)) = values.get_mut(key) {
            f(Kind::Connection, name);
        }
    }
}

#[deny(clippy::wildcard_enum_match_arm)]
fn action_names(action: &mut Action, f: &mut impl FnMut(Kind, &mut String)) {
    match action {
        Action::Screen { target, direction: _ } => {
            if let Some(t) = target {
                f(Kind::Screen, t);
            }
        }
        Action::Profile { target, direction: _ } => {
            if let Some(t) = target {
                f(Kind::Profile, t);
            }
        }
        Action::Http { connection, .. } => {
            if let Some(c) = connection {
                f(Kind::Connection, c);
            }
        }
        Action::Mqtt { connection, .. }
        | Action::Websocket { connection, .. }
        | Action::Obs { connection, .. }
        | Action::HomeAssistant { connection, .. } => f(Kind::Connection, connection),
        Action::Url { .. }
        | Action::Launch { .. }
        | Action::Brightness { .. }
        | Action::Keys { .. }
        | Action::Media { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Profile;

    const PROFILE: &str = r#"
name = "Desk"
[[screen]]
name = "Home"
background = { plugin = "sky", settings = { server = "ha", title = "ha" } }
[[screen.element]]
kind = "button"
label = { text = "go" }
on_tap = { action = "screen", target = "Media" }
on_hold = { action = "screen", target = "Games" }
[[screen.element]]
kind = "button"
state = { connection = "ha", source = "light.desk" }
on_tap = { action = "http", connection = "ha", url = "/a" }
on_hold = { action = "mqtt", connection = "ha", topic = "t" }
[[screen.element]]
kind = "button"
on_tap = { action = "websocket", connection = "ha", message = "m" }
on_hold = { action = "obs", connection = "ha", command = "scene", target = "Media" }
[[screen.element]]
kind = "button"
on_tap = { action = "home_assistant", connection = "ha", service = "light.toggle" }
on_hold = { action = "profile", target = "gaming" }
[[screen.element]]
kind = "widget"
plugin = "value"
settings = { connection = "ha", label = "ha" }
on_tap = { action = "profile", target = "Gaming" }
[[screen]]
name = "Media"
[[screen.element]]
kind = "button"
on_tap = { action = "screen", target = "media" }
[[screen]]
name = "Games"
"#;

    fn profile() -> Profile {
        Profile::from_toml(PROFILE, std::path::Path::new("profile.toml")).unwrap()
    }

    fn settings() -> ConnectionSettings {
        [("value", "connection"), ("sky", "server")]
            .map(|(p, k)| (p.to_string(), k.to_string()))
            .into()
    }

    fn app() -> AppConfig {
        toml::from_str(
            r#"
active_profile = "GAMING"
[[auto_switch]]
app = "game.exe"
profile = "Gaming"
[[auto_switch]]
app = "code.exe"
profile = "Desk"
"#,
        )
        .unwrap()
    }

    fn renames(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    fn screen_targets(p: &Profile) -> Vec<String> {
        p.screens
            .iter()
            .flat_map(|s| &s.elements)
            .flat_map(|e| [&e.on_tap, &e.on_hold])
            .filter_map(|a| match a {
                Some(crate::Action::Screen { target, .. }) => target.clone(),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn screen_renames_are_exact_and_simultaneous() {
        let mut p = profile();
        let map = renames(&[("Media", "Games"), ("Games", "Media")]);
        assert!(Retarget::Screens(&map).screens(&mut p.screens));
        assert_eq!(screen_targets(&p), ["Games", "Media", "media"]);
        // The OBS scene of the same name is not a screen.
        assert!(p.to_toml().contains("target = \"Media\""));
        assert!(!Retarget::Screens(&renames(&[("Nope", "X")])).screens(&mut p.screens));
    }

    #[test]
    fn a_screen_rename_leaves_saved_buttons_alone() {
        let mut buttons = profile().screens[0].elements.clone();
        let map = renames(&[("Media", "Music")]);
        assert!(!Retarget::Screens(&map).buttons(&mut buttons));
        assert_eq!(buttons, profile().screens[0].elements);
    }

    #[test]
    fn profile_renames_match_any_case_everywhere() {
        let mut p = profile();
        let mut buttons = p.screens[0].elements.clone();
        let mut a = app();
        let r = Retarget::Profile {
            from: "Gaming",
            to: "Play",
        };
        assert!(r.screens(&mut p.screens));
        assert!(r.buttons(&mut buttons));
        assert!(r.app(&mut a));
        let text = p.to_toml() + &format!("{buttons:?}{a:?}");
        assert!(!text.to_lowercase().contains("gaming"), "{text}");
        assert_eq!(a.active_profile.as_deref(), Some("Play"));
        assert_eq!(a.auto_switch[0].profile, "Play");
        assert_eq!(a.auto_switch[1].profile, "Desk");
        assert!(!r.app(&mut a), "nothing left to change");
    }

    #[test]
    fn connection_renames_reach_actions_states_and_plugin_settings() {
        let mut p = profile();
        let keys = settings();
        let r = Retarget::Connection {
            from: "ha",
            to: "house",
            settings: &keys,
        };
        assert!(r.screens(&mut p.screens));
        let text = p.to_toml();
        assert_eq!(text.matches("\"house\"").count(), 8, "{text}");
        assert_eq!(text.matches("\"ha\"").count(), 2, "{text}");
        assert!(text.contains("title = \"ha\"") && text.contains("label = \"ha\""));

        let mut buttons = profile().screens[0].elements.clone();
        assert!(r.buttons(&mut buttons));
        assert!(!format!("{buttons:?}").contains("connection: \"ha\""));
        let other = Retarget::Connection {
            from: "HA",
            to: "x",
            settings: &keys,
        };
        assert!(!other.screens(&mut profile().screens), "names are exact");
    }

    #[test]
    fn uses_counts_each_holder_once() {
        let p = profile();
        let saved = p.screens[0].elements.clone();
        let keys = settings();
        let none = AppConfig::default();
        assert_eq!(
            uses(Reference::Screen("Media"), &p.screens, &saved, &app()),
            Uses {
                buttons: 1,
                ..Uses::default()
            },
            "saved buttons have no screens of their own"
        );
        assert_eq!(
            uses(Reference::Profile("gaming"), &p.screens, &saved, &app()),
            Uses {
                buttons: 2,
                widgets: 2,
                backgrounds: 0,
                rules: 1
            }
        );
        assert_eq!(
            uses(Reference::Connection("ha", &keys), &p.screens, &[], &none),
            Uses {
                buttons: 3,
                widgets: 1,
                backgrounds: 1,
                rules: 0
            }
        );
    }
}
