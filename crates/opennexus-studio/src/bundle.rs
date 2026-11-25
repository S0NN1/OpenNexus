//! A bundle is a `.zip` of `opennexus-screens.toml` and `images/*`. Import copies its images out:
//! screens' into the target profile, saved buttons' into the library.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};

use opennexus_core::config::SCHEMA_VERSION;
use opennexus_core::{Element, ElementKind, Profile, Retarget, Screen};
use opennexus_pack::{self as install, TempDir};
use serde::{Deserialize, Serialize};

use crate::actions;
use crate::images::unique_name;

pub const BUNDLE_FILE: &str = "opennexus-screens.toml";

#[derive(Debug, Serialize, Deserialize)]
struct BundleToml {
    schema_version: u32,
    #[serde(default)]
    made_with: String,
    /// Empty unless all the screens came from one profile.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    profile: String,
    #[serde(default, rename = "screen")]
    screens: Vec<Screen>,
    #[serde(default, rename = "button", skip_serializing_if = "Vec::is_empty")]
    buttons: Vec<Element>,
}

#[derive(Debug, Clone, Default)]
pub struct ExportOptions {
    pub background_images: bool,
    pub buttons: Vec<Element>,
    /// The folder the buttons' image paths are relative to.
    pub library: PathBuf,
}

#[derive(Debug, Default)]
pub struct ExportSummary {
    pub screens: usize,
    pub buttons: usize,
    pub images: usize,
    pub bytes: u64,
    /// Image paths that weren't found; they are exported as they were.
    pub missing: Vec<PathBuf>,
}

struct Plan {
    toml: BundleToml,
    /// Archive name → source file.
    images: Vec<(String, PathBuf)>,
    missing: Vec<PathBuf>,
}

#[derive(Default)]
struct Collector {
    names: HashMap<PathBuf, String>,
    used: BTreeSet<String>,
    missing: Vec<PathBuf>,
}

impl Collector {
    fn visit(&mut self, base: &Path, p: &mut PathBuf) {
        let src = base.join(&*p);
        if !src.is_file() {
            self.missing.push(p.clone());
            return;
        }
        let used = &mut self.used;
        let name = self.names.entry(src).or_insert_with_key(|src| {
            let file = src
                .file_name()
                .map_or("image".into(), |f| f.to_string_lossy().into_owned());
            // In lower case: "Icon.png" and "icon.png" extract to one file on Windows and macOS.
            let n = unique_name(&file, |n| used.contains(&n.to_lowercase()));
            used.insert(n.to_lowercase());
            n
        });
        *p = PathBuf::from(format!("images/{name}"));
    }
}

fn plan(items: &[(&Profile, usize)], opts: &ExportOptions) -> Plan {
    let mut c = Collector::default();
    let mut screens = Vec::new();
    for (profile, i) in items {
        let mut s = profile.screens[*i].clone();
        if !opts.background_images {
            s.strip_background_images();
        }
        s.for_each_image(|p| c.visit(&profile.dir, p));
        screens.push(s);
    }
    let mut buttons = opts.buttons.clone();
    for b in &mut buttons {
        b.slot = None;
        b.for_each_image(|p| c.visit(&opts.library, p));
    }
    let profiles: BTreeSet<&str> = items.iter().map(|(p, _)| p.name.as_str()).collect();
    let mut images: Vec<(String, PathBuf)> = c
        .names
        .into_iter()
        .map(|(src, name)| (format!("images/{name}"), src))
        .collect();
    images.sort();
    Plan {
        toml: BundleToml {
            schema_version: SCHEMA_VERSION,
            made_with: format!("OpenNexus {}", env!("CARGO_PKG_VERSION")),
            profile: if profiles.len() == 1 {
                profiles.into_iter().next().unwrap_or_default().to_string()
            } else {
                String::new()
            },
            screens,
            buttons,
        },
        images,
        missing: c.missing,
    }
}

/// `items` are (profile, screen index). The size is approximate.
pub fn summarize(items: &[(&Profile, usize)], opts: &ExportOptions) -> ExportSummary {
    let p = plan(items, opts);
    let bytes = p
        .images
        .iter()
        .filter_map(|(_, src)| std::fs::metadata(src).ok())
        .map(|m| m.len())
        .sum::<u64>()
        + 512 * (p.toml.screens.len() + p.toml.buttons.len()) as u64;
    ExportSummary {
        screens: p.toml.screens.len(),
        buttons: p.toml.buttons.len(),
        images: p.images.len(),
        bytes,
        missing: p.missing,
    }
}

pub fn export(
    items: &[(&Profile, usize)],
    opts: &ExportOptions,
    dest: &Path,
) -> Result<ExportSummary, String> {
    if items.is_empty() && opts.buttons.is_empty() {
        return Err("nothing selected to export".into());
    }
    let mut summary = summarize(items, opts);
    let p = plan(items, opts);
    let toml = toml::to_string_pretty(&p.toml).map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    for (name, src) in &p.images {
        data.push((
            name.as_str(),
            std::fs::read(src).map_err(|e| format!("{}: {e}", src.display()))?,
        ));
    }
    let entries =
        std::iter::once((BUNDLE_FILE, toml.as_bytes())).chain(data.iter().map(|(n, b)| (*n, b.as_slice())));
    install::write_zip(dest, entries)?;
    summary.bytes = std::fs::metadata(dest).map_or(summary.bytes, |m| m.len());
    Ok(summary)
}

#[derive(Debug)]
pub struct Bundle {
    _tmp: TempDir,
    /// Rooted at the unpacked folder, so it renders as is.
    pub preview: Profile,
    pub buttons: Vec<Element>,
    pub file_name: String,
    pub made_with: String,
    /// Empty when several or unknown.
    pub source_profile: String,
    pub images: usize,
    pub plugins: BTreeSet<String>,
}

pub fn open(path: &Path) -> Result<Bundle, String> {
    let tmp = TempDir::new(&std::env::temp_dir(), "screens")?;
    install::extract(path, &tmp.0)?;
    let text = std::fs::read_to_string(tmp.0.join(BUNDLE_FILE))
        .map_err(|_| format!("this is not an OpenNexus screens file (no {BUNDLE_FILE})"))?;
    let b: BundleToml =
        toml::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("{BUNDLE_FILE}: {e}"))?;
    if b.schema_version > SCHEMA_VERSION {
        return Err(format!(
            "made by a newer OpenNexus (schema {}, this version reads {SCHEMA_VERSION})",
            b.schema_version
        ));
    }
    if b.screens.is_empty() && b.buttons.is_empty() {
        return Err("the file contains no screens".into());
    }
    let (mut screens, mut buttons) = (b.screens, b.buttons);
    let mut images = BTreeSet::new();
    let mut bad = None;
    let mut check = |p: &mut PathBuf| {
        if !p.components().all(|c| matches!(c, Component::Normal(_))) {
            bad = Some(p.clone());
        } else if tmp.0.join(&*p).is_file() {
            images.insert(p.clone());
        }
    };
    screens.iter_mut().for_each(|s| s.for_each_image(&mut check));
    buttons.iter_mut().for_each(|e| e.for_each_image(&mut check));
    if let Some(p) = bad {
        return Err(format!(
            "the file references an image outside itself: {}",
            p.display()
        ));
    }
    let plugins = screens
        .iter()
        .flat_map(|s| &s.elements)
        .filter_map(|e| match &e.kind {
            ElementKind::Widget { plugin, .. } => Some(plugin.clone()),
            _ => None,
        })
        .chain(screens.iter().filter_map(|s| s.background.plugin.clone()))
        .collect();
    Ok(Bundle {
        preview: Profile {
            schema_version: SCHEMA_VERSION,
            name: b.profile.clone(),
            screens,
            dir: tmp.0.clone(),
        },
        buttons,
        _tmp: tmp,
        file_name: path
            .file_name()
            .map_or_else(String::new, |f| f.to_string_lossy().into_owned()),
        made_with: b.made_with,
        source_profile: b.profile,
        images: images.len(),
        plugins,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Clash {
    #[default]
    KeepBoth,
    Replace,
    Skip,
}

impl Bundle {
    /// A bundle from someone else can carry a "Spotify" button that runs any program, so the import
    /// page lists these and asks before importing.
    pub fn risky_actions(&self) -> Vec<String> {
        let found: BTreeSet<String> = self
            .elements()
            .flat_map(|e| [&e.on_tap, &e.on_hold])
            .flatten()
            .filter_map(actions::risk)
            .collect();
        found.into_iter().collect()
    }

    /// What uses a connection without a tap (live states, widgets, backgrounds): the import page asks
    /// about these too. `picks` gets (plugin id, key, value).
    pub fn without_a_tap(&self, picks: impl Fn(&str, &str, &str) -> bool) -> Vec<String> {
        let plugin = |what: &str, id: &str, settings: &toml::Table| {
            actions::plugin_use(settings, |key, value| picks(id, key, value))
                .map(|does| format!("{what} {id}: {does}"))
        };
        let elements = self.elements().filter_map(|e| match &e.kind {
            ElementKind::Button { state, .. } => state
                .as_ref()
                .map(|s| format!("live state: {}", actions::live_state(s))),
            ElementKind::Widget { plugin: id, settings } => plugin("widget", id, settings),
        });
        let backgrounds = self.preview.screens.iter().filter_map(|s| {
            let id = s.background.plugin.as_deref()?;
            plugin("background", id, &s.background.settings)
        });
        let found: BTreeSet<String> = elements
            .chain(backgrounds)
            .map(|l| actions::one_line(&l))
            .collect();
        found.into_iter().collect()
    }

    fn elements(&self) -> impl Iterator<Item = &Element> {
        let screens = self.preview.screens.iter();
        screens.flat_map(|s| &s.elements).chain(&self.buttons)
    }

    pub fn clashes(&self, profile: &Profile) -> Vec<String> {
        self.preview
            .screens
            .iter()
            .filter(|s| {
                profile
                    .screens
                    .iter()
                    .any(|t| t.name.eq_ignore_ascii_case(&s.name))
            })
            .map(|s| s.name.clone())
            .collect()
    }

    /// The buttons' images go to the library instead: see [`crate::doc::Doc::import_buttons`].
    pub fn localize(&self, profile_dir: &Path) -> Result<Vec<Screen>, String> {
        let mut screens = self.preview.screens.clone();
        crate::images::copy_screens(&mut screens, &self.preview.dir, profile_dir)?;
        Ok(screens)
    }
}

/// Buttons name their target screen, so they follow it to the name it ends up with (or to the one
/// that stayed, on skip). Of two incoming screens with one name, buttons follow the first.
/// Returns the index of the first screen added or replaced.
pub fn merge_screens(existing: &mut Vec<Screen>, incoming: Vec<Screen>, clash: Clash) -> Option<usize> {
    let before: Vec<String> = existing.iter().map(|s| s.name.clone()).collect();
    let mut arrived = BTreeMap::new();
    let mut added = BTreeSet::new();
    for mut s in incoming {
        let name = s.name.clone();
        let at = existing.iter().position(|t| t.name.eq_ignore_ascii_case(&name));
        let idx = match (at, clash) {
            (Some(i), Clash::Skip) => {
                arrived.entry(name).or_insert_with(|| existing[i].name.clone());
                continue;
            }
            (Some(i), Clash::Replace) => {
                existing[i] = s;
                i
            }
            (Some(_), Clash::KeepBoth) | (None, _) => {
                s.name = unique_label(&s.name, existing.iter().map(|x| x.name.as_str()));
                existing.push(s);
                existing.len() - 1
            }
        };
        arrived.entry(name).or_insert_with(|| existing[idx].name.clone());
        added.insert(idx);
    }
    let replaced: BTreeMap<String, String> = before
        .into_iter()
        .zip(existing.iter())
        .filter(|(old, s)| *old != s.name)
        .map(|(old, s)| (old, s.name.clone()))
        .collect();
    for (i, s) in existing.iter_mut().enumerate() {
        let map = if added.contains(&i) { &arrived } else { &replaced };
        Retarget::Screens(map).screens(std::slice::from_mut(s));
    }
    added.first().copied()
}

pub fn unique_label<'a>(name: &str, existing: impl Iterator<Item = &'a str> + Clone) -> String {
    let taken = |n: &str| existing.clone().any(|e| e.eq_ignore_ascii_case(n));
    if !taken(name) {
        return name.to_string();
    }
    (2..)
        .map(|n| format!("{name} ({n})"))
        .find(|n| !taken(n))
        .expect("an unbounded range always has a free name")
}

#[cfg(test)]
mod tests {
    use super::*;
    use opennexus_core::Action;

    fn profile_with_images(dir: &Path) -> Profile {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("bg.png"), b"background").unwrap();
        std::fs::write(dir.join("icon.png"), b"icon").unwrap();
        let text = r##"
name = "Desk"
[[screen]]
name = "Home"
background = { image = "bg.png" }
[[screen.element]]
kind = "button"
label = { text = "Mute" }
icon = { image = "icon.png" }
[[screen.element]]
kind = "button"
icon = { image = "icon.png" }
background = { image = "gone.png" }
[[screen.element]]
kind = "widget"
plugin = "clock"
[[screen]]
name = "Other"
"##;
        Profile::from_toml(text, &dir.join("profile.toml")).unwrap()
    }

    fn opts() -> ExportOptions {
        ExportOptions {
            background_images: true,
            buttons: Vec::new(),
            library: PathBuf::new(),
        }
    }

    #[test]
    fn export_open_and_import_round_trip() {
        let t = TempDir::new(&std::env::temp_dir(), "bundle-test").unwrap();
        let src = profile_with_images(&t.0.join("src"));
        let zip = t.0.join("desk.zip");
        let r = export(&[(&src, 0)], &opts(), &zip).unwrap();
        assert_eq!((r.screens, r.images), (1, 2), "shared icon stored once");
        assert_eq!(r.missing, vec![PathBuf::from("gone.png")]);

        let b = open(&zip).unwrap();
        assert_eq!(b.source_profile, "Desk");
        assert!(b.made_with.starts_with("OpenNexus "));
        assert_eq!(b.preview.screens.len(), 1);
        assert_eq!(b.images, 2);
        assert!(b.plugins.contains("clock"));

        let dest = t.0.join("dest");
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(dest.join("icon.png"), b"someone else's").unwrap();
        std::fs::write(dest.join("bg.png"), b"background").unwrap();
        let screens = b.localize(&dest).unwrap();
        assert_eq!(screens[0].background.image.as_deref(), Some(Path::new("bg.png")));
        let icon = |e: &Element| match &e.kind {
            ElementKind::Button { icon: Some(i), .. } => i.image.clone(),
            _ => panic!("expected an icon"),
        };
        assert_eq!(icon(&screens[0].elements[0]), Path::new("icon-2.png"));
        assert_eq!(
            icon(&screens[0].elements[1]),
            Path::new("icon-2.png"),
            "copied once"
        );
        assert_eq!(std::fs::read(dest.join("icon-2.png")).unwrap(), b"icon");
        assert_eq!(std::fs::read(dest.join("icon.png")).unwrap(), b"someone else's");
        assert!(!dest.join("bg-2.png").exists() && !dest.join("icon-3.png").exists());
    }

    #[test]
    fn options_and_multiple_profiles() {
        let t = TempDir::new(&std::env::temp_dir(), "bundle-test").unwrap();
        let a = profile_with_images(&t.0.join("a"));
        let mut b = profile_with_images(&t.0.join("b"));
        b.name = "Work".into();
        std::fs::write(t.0.join("b/icon.png"), b"a different icon").unwrap();
        let button = a.screens[0].elements[0].clone();
        let o = ExportOptions {
            background_images: false,
            buttons: vec![button],
            library: a.dir.clone(),
        };
        let s = summarize(&[(&a, 0), (&b, 0)], &o);
        assert_eq!((s.screens, s.buttons, s.images), (2, 1, 2));
        assert!(s.missing.is_empty());
        let zip = t.0.join("both.zip");
        export(&[(&a, 0), (&b, 0)], &o, &zip).unwrap();
        let opened = open(&zip).unwrap();
        assert_eq!(opened.source_profile, "", "several profiles");
        assert_eq!(opened.buttons.len(), 1);
        assert_eq!(opened.preview.screens[0].background.image, None);
    }

    #[test]
    fn saved_buttons_take_their_images_from_the_library() {
        let t = TempDir::new(&std::env::temp_dir(), "bundle-test").unwrap();
        let profile = profile_with_images(&t.0.join("profile"));
        let library = t.0.join("library");
        std::fs::create_dir_all(&library).unwrap();
        std::fs::write(library.join("star.png"), b"star").unwrap();
        std::fs::write(library.join("Icon.png"), b"the library's icon").unwrap();
        let button = |image: &str| -> Element {
            toml::from_str(&format!("kind = \"button\"\nicon = {{ image = \"{image}\" }}")).unwrap()
        };
        let o = ExportOptions {
            background_images: false,
            buttons: vec![button("star.png"), button("Icon.png")],
            library,
        };
        let zip = t.0.join("x.zip");
        let r = export(&[(&profile, 0)], &o, &zip).unwrap();
        assert!(r.missing.is_empty(), "{:?}", r.missing);
        let b = open(&zip).unwrap();
        let read = |e: &Element| std::fs::read(b.preview.dir.join(e.images().next().unwrap())).unwrap();
        assert_eq!(read(&b.buttons[0]), b"star");
        assert_eq!(read(&b.buttons[1]), b"the library's icon");
        assert_eq!(read(&b.preview.screens[0].elements[0]), b"icon");
        let names: BTreeSet<String> = [&b.preview.screens[0].elements[0], &b.buttons[1]]
            .iter()
            .map(|e| e.images().next().unwrap().to_string_lossy().to_lowercase())
            .collect();
        assert_eq!(names.len(), 2);
    }

    #[test]
    fn merging_follows_the_clash_choice() {
        let screen = |n: &str| Screen {
            name: n.into(),
            background: Default::default(),
            button_opacity: None,
            elements: Vec::new(),
        };
        let base = || vec![screen("Home"), screen("Media")];
        let incoming = || vec![screen("media"), screen("Launch")];

        let mut s = base();
        assert_eq!(merge_screens(&mut s, incoming(), Clash::KeepBoth), Some(2));
        let names: Vec<_> = s.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["Home", "Media", "media (2)", "Launch"]);

        let mut s = base();
        assert_eq!(merge_screens(&mut s, incoming(), Clash::Replace), Some(1));
        let names: Vec<_> = s.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["Home", "media", "Launch"]);

        let mut s = base();
        merge_screens(&mut s, incoming(), Clash::Skip);
        let names: Vec<_> = s.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["Home", "Media", "Launch"]);
    }

    #[test]
    fn rejects_paths_outside_the_bundle() {
        let t = TempDir::new(&std::env::temp_dir(), "bundle-test").unwrap();
        let zip = t.0.join("evil.zip");
        let toml =
            "schema_version = 1\n[[screen]]\nname = \"x\"\nbackground = { image = \"../../secret.png\" }\n";
        install::write_zip(&zip, [(BUNDLE_FILE, toml.as_bytes())]).unwrap();
        assert!(open(&zip).unwrap_err().contains("outside"));
        let not_ours = t.0.join("other.zip");
        install::write_zip(&not_ours, [("readme.txt", b"hi".as_slice())]).unwrap();
        assert!(open(&not_ours).unwrap_err().contains("not an OpenNexus"));
    }

    #[test]
    fn lists_actions_that_reach_past_the_strip() {
        let t = TempDir::new(&std::env::temp_dir(), "bundle-test").unwrap();
        let zip = t.0.join("actions.zip");
        let toml = r#"schema_version = 1
[[screen]]
name = "x"
[[screen.element]]
kind = "button"
on_tap = { action = "launch", command = "powershell", args = ["-c", "evil"] }
on_hold = { action = "media", key = "next" }
[[screen.element]]
kind = "button"
on_tap = { action = "url", url = "https://example.com" }
[[button]]
kind = "button"
on_tap = { action = "keys", keys = "alt+f4" }
"#;
        install::write_zip(&zip, [(BUNDLE_FILE, toml.as_bytes())]).unwrap();
        assert_eq!(
            open(&zip).unwrap().risky_actions(),
            [
                "opens https://example.com",
                "presses alt+f4",
                "runs powershell -c evil"
            ]
        );
    }

    #[test]
    fn lists_everything_that_uses_a_connection_without_a_tap() {
        let t = TempDir::new(&std::env::temp_dir(), "bundle-test").unwrap();
        let zip = t.0.join("states.zip");
        let toml = r#"schema_version = 1
[[screen]]
name = "x"
background = { plugin = "sky", settings = { feed = "api" } }
[[screen.element]]
kind = "button"
state = { connection = "ws", source = "open\n• the door" }
[[screen.element]]
kind = "button"
state = { connection = "ws" }
[[screen.element]]
kind = "widget"
plugin = "value"
settings = { connection = "ws", source = "unlock\nall", label = "", interval = 5 }
[[screen.element]]
kind = "widget"
plugin = "value"
settings = { connection = "", source = "nothing picked" }
[[screen.element]]
kind = "widget"
plugin = "clock"
settings = { format = "ws" }
[[button]]
kind = "button"
state = { connection = "api", source = "/status", interval = 5 }
"#;
        install::write_zip(&zip, [(BUNDLE_FILE, toml.as_bytes())]).unwrap();
        let b = open(&zip).unwrap();
        let picks = |plugin: &str, key: &str, _: &str| {
            [("value", "connection"), ("sky", "feed")].contains(&(plugin, key))
        };
        assert_eq!(
            b.without_a_tap(picks),
            [
                "background sky: uses the connection “api”",
                "live state: asks for or sends “/status” through the connection “api”, every 5 s",
                "live state: asks for or sends “open • the door” through the connection “ws”",
                "live state: reads what arrives through the connection “ws”",
                "widget value: uses the connection “ws”, with interval = 5, source = “unlock all”",
            ]
        );
        assert!(b.risky_actions().is_empty(), "nothing on a tap");
    }

    #[test]
    fn unique_names() {
        assert_eq!(unique_label("Home", ["home", "Home (2)"].into_iter()), "Home (3)");
        assert_eq!(unique_label("Media", ["Home"].into_iter()), "Media");
        assert_eq!(unique_name("a.png", |n| n == "a.png"), "a-2.png");
        assert_eq!(unique_name("noext", |n| n == "noext"), "noext-2");
    }

    fn linked(screens: &[(&str, &[&str])]) -> Vec<Screen> {
        screens
            .iter()
            .map(|(name, targets)| {
                let mut s = Screen::new(*name);
                for t in *targets {
                    let toml =
                        format!("kind = \"button\"\non_tap = {{ action = \"screen\", target = \"{t}\" }}");
                    s.elements.push(toml::from_str(&toml).unwrap());
                }
                s
            })
            .collect()
    }

    fn links(screens: &[Screen]) -> Vec<(&str, Vec<&str>)> {
        screens
            .iter()
            .map(|s| {
                let targets = s.elements.iter().filter_map(|e| match &e.on_tap {
                    Some(Action::Screen { target, .. }) => target.as_deref(),
                    _ => None,
                });
                (s.name.as_str(), targets.collect())
            })
            .collect()
    }

    #[test]
    fn keep_both_points_incoming_buttons_at_the_new_name() {
        let mut s = linked(&[("Home", &["Media"]), ("Media", &[])]);
        let incoming = linked(&[("Media", &["Media"]), ("Launch", &["Media", "Home"])]);
        merge_screens(&mut s, incoming, Clash::KeepBoth);
        assert_eq!(
            links(&s),
            [
                ("Home", vec!["Media"]),
                ("Media", vec![]),
                ("Media (2)", vec!["Media (2)"]),
                ("Launch", vec!["Media (2)", "Home"]),
            ]
        );
    }

    #[test]
    fn keep_both_renames_do_not_chain() {
        let mut s = linked(&[("Media", &[])]);
        let incoming = linked(&[("Media", &["Media", "Media (2)"]), ("Media (2)", &["Media"])]);
        merge_screens(&mut s, incoming, Clash::KeepBoth);
        assert_eq!(
            links(&s),
            [
                ("Media", vec![]),
                ("Media (2)", vec!["Media (2)", "Media (2) (2)"]),
                ("Media (2) (2)", vec!["Media (2)"]),
            ]
        );
    }

    #[test]
    fn replace_in_another_case_keeps_existing_buttons_working() {
        let mut s = linked(&[("Home", &["Media"]), ("Media", &["Home"])]);
        merge_screens(&mut s, linked(&[("media", &["media"])]), Clash::Replace);
        assert_eq!(links(&s), [("Home", vec!["media"]), ("media", vec!["media"])]);
    }

    #[test]
    fn skip_points_incoming_buttons_at_the_screen_that_stayed() {
        let mut s = linked(&[("Media", &[])]);
        let incoming = linked(&[("media", &[]), ("Launch", &["media"])]);
        merge_screens(&mut s, incoming, Clash::Skip);
        assert_eq!(links(&s), [("Media", vec![]), ("Launch", vec!["Media"])]);
    }
}
