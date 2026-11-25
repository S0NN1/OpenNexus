//! Custom themes: TOML files that override colour tokens (format: `docs/themes.md`). A file in
//! `<config dir>/themes/` with a bundled theme's id replaces the bundled one.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use serde::Deserialize;

use crate::{Color, Mode, Tokens};

pub const BUILTIN: &[(&str, &str)] = &[
    (
        "catppuccin-mocha",
        include_str!("../themes/catppuccin-mocha.toml"),
    ),
    ("one-dark", include_str!("../themes/one-dark.toml")),
];

/// Not listed as a theme: choosing Dark applies it, so the strip is restyled while the studio keeps
/// its plain dark tokens. [`LIGHT_STRIP`] does the same for Light.
pub const DARK_STRIP: &str = include_str!("../themes/dark-strip.toml");
pub const LIGHT_STRIP: &str = include_str!("../themes/light-strip.toml");

#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    /// File name without `.toml`; what `appearance` in `opennexus.toml` names.
    pub id: String,
    pub name: String,
    pub base: Mode,
    pub colors: HashMap<String, Color>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Base {
    Dark,
    Light,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    name: Option<String>,
    base: Base,
    #[serde(default)]
    studio: BTreeMap<String, String>,
    #[serde(default)]
    strip: BTreeMap<String, String>,
}

impl Theme {
    /// Reports every problem, not just the first, and refuses unknown tokens, so a typo never silently
    /// does nothing.
    pub fn parse(id: &str, text: &str) -> Result<Self, String> {
        let f: File = toml::from_str(text).map_err(|e| e.message().to_string())?;
        let known = Tokens::get().color_names();
        let mut colors = HashMap::new();
        let mut problems = Vec::new();
        for (table, entries, strip) in [("studio", &f.studio, false), ("strip", &f.strip, true)] {
            for (key, value) in entries {
                if !known.contains(&key.as_str()) {
                    problems.push(format!("[{table}] {key}: no such colour token"));
                } else if key.starts_with("strip-") != strip {
                    let right = if strip { "studio" } else { "strip" };
                    problems.push(format!("[{table}] {key}: belongs under [{right}]"));
                } else {
                    match value.parse::<Color>() {
                        Ok(c) => {
                            colors.insert(key.clone(), c);
                        }
                        Err(e) => problems.push(format!("[{table}] {key}: {e}")),
                    }
                }
            }
        }
        if !problems.is_empty() {
            return Err(problems.join("; "));
        }
        Ok(Self {
            id: id.to_string(),
            name: f.name.unwrap_or_else(|| id.to_string()),
            base: match f.base {
                Base::Dark => Mode::Dark,
                Base::Light => Mode::Light,
            },
            colors,
        })
    }
}

pub fn themes_dir(config: &Path) -> PathBuf {
    config.join("themes")
}

#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub id: String,
    /// The id when the file does not parse.
    pub name: String,
    pub builtin: bool,
    pub error: Option<String>,
}

fn user_files(config: &Path) -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = std::fs::read_dir(themes_dir(config))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("toml")))
        .filter_map(|p| Some((p.file_stem()?.to_str()?.to_string(), p)))
        .filter(|(id, _)| !matches!(id.as_str(), "system" | "light" | "dark"))
        .collect();
    out.sort();
    out
}

pub fn list(config: &Path) -> Vec<Listed> {
    let user = user_files(config);
    let listed = |id: &str, text: Result<String, String>, builtin: bool| {
        let parsed = text.and_then(|t| Theme::parse(id, &t));
        Listed {
            id: id.to_string(),
            name: parsed
                .as_ref()
                .map_or_else(|_| id.to_string(), |t| t.name.clone()),
            builtin,
            error: parsed.err(),
        }
    };
    let mut out: Vec<Listed> = BUILTIN
        .iter()
        .filter(|(id, _)| !user.iter().any(|(u, _)| u == id))
        .map(|(id, text)| listed(id, Ok(text.to_string()), true))
        .collect();
    for (id, path) in &user {
        out.push(listed(
            id,
            std::fs::read_to_string(path).map_err(|e| e.to_string()),
            false,
        ));
    }
    out
}

pub fn user_path(config: &Path, id: &str) -> PathBuf {
    themes_dir(config).join(format!("{id}.toml"))
}

pub fn load(config: &Path, id: &str) -> Result<Theme, String> {
    let path = user_path(config, id);
    if path.is_file() {
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        return Theme::parse(id, &text).map_err(|e| format!("{}: {e}", path.display()));
    }
    match BUILTIN.iter().find(|(b, _)| *b == id) {
        Some((_, text)) => Theme::parse(id, text),
        None => Err(format!("no theme {id:?} (looked for {})", path.display())),
    }
}

pub const DESCRIPTIONS: &[(&str, &str)] = &[
    ("bg-canvas", "Page background"),
    ("bg-surface", "Cards and panels"),
    ("bg-surface-raised", "Windows, menus and pop-ups"),
    ("bg-sidebar", "Sidebar"),
    ("bg-control", "Buttons, text fields and drop-downs"),
    ("bg-control-hover", "A control under the pointer"),
    ("bg-selected", "A pressed or selected control"),
    ("text-primary", "Main text"),
    ("text-secondary", "Captions and secondary text"),
    ("text-tertiary", "Hints and placeholder text"),
    ("text-on-accent", "Text on accent-coloured buttons"),
    ("separator", "Lines and card outlines"),
    ("edge-highlight", "Thin highlight along raised edges"),
    ("accent", "Primary buttons, links, sliders and selection"),
    ("accent-hover", "The accent under the pointer"),
    ("success", "Connected and done states"),
    ("warning", "Warning text and icons"),
    ("warning-bg", "Warning notice background"),
    ("danger", "Delete buttons and errors"),
    ("scrim", "Shade behind dialogs, and window shadows"),
    (
        "strip-bg",
        "Strip: screen background when a screen sets none (and the strip area in the studio)",
    ),
    ("strip-button", "Strip: button fill when a button sets none"),
    (
        "strip-button-pressed",
        "Strip: pressed fill of a button without its own accent (keep it opaque); also its outline when `strip-accent` isn't set",
    ),
    (
        "strip-text",
        "Strip: labels and icons left white (the default); studio: the selection outline on the strip preview",
    ),
    (
        "strip-text-secondary",
        "Strip: widget placeholders; studio: the keyboard focus ring on the strip",
    ),
    (
        "strip-accent",
        "Strip: outline of a button without its own accent (themes only; the standard look keeps grey)",
    ),
    ("strip-dot", "Strip: page dots"),
    ("strip-dot-active", "Strip: the current page's dot"),
    ("strip-track", "Reserved for widgets (progress tracks)"),
    ("tape-saffron", "Label tape: the current screen and active items"),
    ("tape-on-saffron", "Text on saffron tape"),
    ("tape-teal", "Label tape: page title"),
    ("tape-indigo", "Label tape: page title"),
    ("tape-brick", "Label tape: page title"),
    ("tape-graphite", "Label tape: page title"),
    ("tape-on-hue", "Text on teal, indigo, brick and graphite tape"),
    ("tape-neutral", "Label tape: element and screen names"),
    ("tape-on-neutral", "Text on neutral tape"),
];

pub fn docs_table() -> String {
    let t = Tokens::get();
    let mut out = String::from(
        "| Token | Table | Dark default | Light default | What it paints |\n|---|---|---|---|---|\n",
    );
    for name in t.color_names() {
        let what = DESCRIPTIONS
            .iter()
            .find(|(n, _)| *n == name)
            .map_or("", |(_, d)| *d);
        let table = if name.starts_with("strip-") {
            "strip"
        } else {
            "studio"
        };
        out.push_str(&format!(
            "| `{name}` | `[{table}]` | `{}` | `{}` | {what} |\n",
            t.base_color(Mode::Dark, name),
            t.base_color(Mode::Light, name),
        ));
    }
    out
}

static ACTIVE: RwLock<Option<Arc<Theme>>> = RwLock::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn set_active(theme: Option<Theme>) {
    let mut a = ACTIVE.write().unwrap_or_else(|e| e.into_inner());
    if a.as_deref() != theme.as_ref() {
        *a = theme.map(Arc::new);
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn active() -> Option<Arc<Theme>> {
    ACTIVE.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Moves whenever the active theme changes, so renderers know to rebuild their style.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

pub(crate) fn color(name: &str) -> Option<Color> {
    ACTIVE
        .read()
        .ok()?
        .as_ref()
        .and_then(|t| t.colors.get(name).copied())
}

/// On error the plain tokens stay active and the error is returned to log or show.
pub fn apply_appearance(config: &Path, appearance: &opennexus_core::Appearance) -> Result<(), String> {
    match appearance {
        opennexus_core::Appearance::Theme(id) => match load(config, id) {
            Ok(t) => {
                set_active(Some(t));
                Ok(())
            }
            Err(e) => {
                set_active(None);
                Err(e)
            }
        },
        opennexus_core::Appearance::Dark => {
            set_active(Theme::parse("dark", DARK_STRIP).ok());
            Ok(())
        }
        opennexus_core::Appearance::Light => {
            set_active(Theme::parse("light", LIGHT_STRIP).ok());
            Ok(())
        }
        _ => {
            set_active(None);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_themes_parse_and_set_every_colour() {
        let all = Tokens::get().color_names();
        for (id, text) in BUILTIN {
            let t = Theme::parse(id, text).unwrap_or_else(|e| panic!("{id}: {e}"));
            assert_eq!(t.base, Mode::Dark);
            let mut missing: Vec<_> = all.iter().filter(|n| !t.colors.contains_key(**n)).collect();
            missing.sort();
            assert!(
                missing.is_empty(),
                "{id} is a complete example; missing {missing:?}"
            );
            assert_eq!(
                t.colors["strip-button-pressed"].0[3], 255,
                "{id}: the pressed fill must be opaque"
            );
        }
    }

    #[test]
    fn every_token_is_described() {
        let names = Tokens::get().color_names();
        for n in &names {
            assert!(DESCRIPTIONS.iter().any(|(d, _)| d == n), "{n} has no description");
        }
        for (d, _) in DESCRIPTIONS {
            assert!(names.contains(d), "{d} is described but no longer a token");
        }
    }

    #[test]
    fn theme_guide_lists_the_current_tokens() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/themes.md");
        let doc = std::fs::read_to_string(&path).expect("docs/themes.md");
        let (begin, end) = ("<!-- tokens:begin -->\n", "<!-- tokens:end -->");
        let (a, b) = (
            doc.find(begin).expect("begin marker") + begin.len(),
            doc.find(end).expect("end marker"),
        );
        let table = docs_table();
        if std::env::var_os("UPDATE_DOCS").is_some() {
            std::fs::write(&path, format!("{}{table}{}", &doc[..a], &doc[b..])).unwrap();
        } else {
            assert_eq!(
                &doc[a..b],
                table,
                "docs/themes.md is out of date: UPDATE_DOCS=1 cargo test -p opennexus-theme"
            );
        }
    }

    #[test]
    fn dark_and_light_restyle_only_the_strip() {
        let strip: Vec<_> = Tokens::get()
            .color_names()
            .into_iter()
            .filter(|n| n.starts_with("strip-"))
            .collect();
        for (id, text) in [("dark", DARK_STRIP), ("light", LIGHT_STRIP)] {
            let t = Theme::parse(id, text).unwrap();
            assert!(
                strip.iter().all(|n| t.colors.contains_key(*n)),
                "{id}: every strip colour"
            );
            assert!(
                t.colors.keys().all(|k| k.starts_with("strip-")),
                "{id}: no studio colours"
            );
            assert_eq!(t.colors["strip-button-pressed"].0[3], 255, "{id}");
        }
        let light = Theme::parse("light", LIGHT_STRIP).unwrap();
        let saffron = Tokens::get().base_color(Mode::Light, "tape-saffron");
        assert_eq!(
            light.colors["strip-accent"], saffron,
            "Light uses the studio's saffron"
        );
    }

    #[test]
    fn problems_are_all_reported() {
        let e = Theme::parse(
            "x",
            "base = \"dark\"\n[studio]\naccnet = \"#fff000\"\nstrip-bg = \"#000000\"\n[strip]\nstrip-dot = \"red\"\n",
        )
        .unwrap_err();
        assert!(e.contains("accnet: no such colour token"), "{e}");
        assert!(e.contains("strip-bg: belongs under [strip]"), "{e}");
        assert!(e.contains("strip-dot: colour"), "{e}");
        assert!(Theme::parse("x", "base = \"dim\"").is_err());
        let t = Theme::parse("mine", "base = \"light\"\n[studio]\naccent = \"#ff0000\"").unwrap();
        assert_eq!(
            (t.name.as_str(), t.base, t.colors.len()),
            ("mine", Mode::Light, 1)
        );
    }

    #[test]
    fn user_files_replace_bundled_ones_and_are_listed() {
        let dir = std::env::temp_dir().join(format!("opennexus-themes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(themes_dir(&dir)).unwrap();
        std::fs::write(
            user_path(&dir, "one-dark"),
            "name = \"My One Dark\"\nbase = \"dark\"\n[studio]\naccent = \"#ff0000\"\n",
        )
        .unwrap();
        std::fs::write(user_path(&dir, "broken"), "base = 3").unwrap();
        let l = list(&dir);
        let ids: Vec<_> = l.iter().map(|t| (t.id.as_str(), t.builtin)).collect();
        assert_eq!(
            ids,
            [("catppuccin-mocha", true), ("broken", false), ("one-dark", false)]
        );
        assert!(l[1].error.is_some());
        assert_eq!(l[2].name, "My One Dark");
        assert_eq!(load(&dir, "one-dark").unwrap().colors.len(), 1);
        assert!(load(&dir, "catppuccin-mocha").is_ok());
        assert!(load(&dir, "nope").is_err());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn the_active_theme_overrides_tokens() {
        let t = Tokens::get();
        let plain = t.color(Mode::Dark, "strip-bg");
        let g = generation();
        set_active(Some(
            Theme::parse("t", "base = \"dark\"\n[strip]\nstrip-bg = \"#123456\"").unwrap(),
        ));
        assert_eq!(t.color(Mode::Dark, "strip-bg"), Color::rgb(0x12, 0x34, 0x56));
        assert_eq!(t.color(Mode::Light, "strip-bg"), Color::rgb(0x12, 0x34, 0x56));
        assert_ne!(generation(), g);
        set_active(None);
        assert_eq!(t.color(Mode::Dark, "strip-bg"), plain);
    }
}
