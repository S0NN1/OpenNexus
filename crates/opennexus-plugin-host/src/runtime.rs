//! Widgets on hidden screens are not updated, so they cost no CPU.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::{Capability, PluginHost, Services, TouchKind, Widget};
use log::{info, warn};
use opennexus_core::{ElementKind, Profile};
use opennexus_providers::media::{Art, Media, MediaCommand, MediaInfo};
use opennexus_providers::{LocalTime, Reading, Sensors};
use opennexus_render::{BACKGROUND, TextMeasurer, WidgetContent};

struct DaemonServices {
    reduced_motion: bool,
    hub: Option<opennexus_connectors::Hub>,
    text: TextMeasurer,
    sensors: Sensors,
    media: Media,
}

impl Services for DaemonServices {
    fn measure_text(&mut self, text: &str, size: f32) -> f32 {
        self.text.measure(text, size)
    }
    fn now(&mut self) -> LocalTime {
        opennexus_providers::now()
    }
    fn sensors(&mut self, prefix: &str) -> Vec<Reading> {
        self.sensors.read(prefix)
    }
    fn media_now(&mut self, filter: &str) -> Option<MediaInfo> {
        self.media.now(filter)
    }
    fn media_art(&mut self, filter: &str) -> Option<Arc<Art>> {
        self.media.art(filter)
    }
    fn media_control(&mut self, cmd: MediaCommand, filter: &str) {
        self.media.control(cmd, filter);
    }
    fn reduced_motion(&mut self) -> bool {
        self.reduced_motion
    }
    fn hub(&mut self) -> Option<opennexus_connectors::Hub> {
        self.hub.clone()
    }
}

/// The bool is whether the folder is trusted: bundled plugins are, those in `<config>/plugins` need grants.
pub fn plugin_dirs(config: &std::path::Path, extra: Option<PathBuf>) -> Vec<(PathBuf, bool)> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(bin) = exe.parent()
    {
        // Windows installer: next to the binaries.
        dirs.push((bin.join("plugins"), true));
        if let Some(parent) = bin.parent() {
            // Dev builds: target/{debug,release}/opennexusd → target/plugins.
            dirs.push((parent.join("plugins"), true));
            // Linux deb and AppImage: /usr/bin → /usr/lib/opennexus-studio/plugins.
            dirs.push((parent.join("lib/opennexus-studio/plugins"), true));
            // macOS bundle: Contents/MacOS → Contents/Resources/plugins.
            dirs.push((parent.join("Resources/plugins"), true));
        }
    }
    if let Some(e) = extra {
        dirs.push((e, true));
    }
    dirs.push((config.join("plugins"), false));
    dirs
}

struct Slot {
    widget: Result<Widget, String>,
    due: Option<Instant>,
    /// Plugin, settings (JSON) and granted capabilities: [`Widgets::sync`] keeps the instance while
    /// these match.
    made_from: (String, String, Vec<Capability>),
}

/// Returns (plugin, settings, whether it is the screen's background).
fn plugin_at(profile: &Profile, screen: usize, element: usize) -> Option<(&str, &toml::Table, bool)> {
    let sc = profile.screens.get(screen)?;
    if element == BACKGROUND {
        let bg = &sc.background;
        return bg.plugin.as_deref().map(|p| (p, &bg.settings, true));
    }
    match &sc.elements.get(element)?.kind {
        ElementKind::Widget { plugin, settings } => Some((plugin, settings, false)),
        ElementKind::Button { .. } => None,
    }
}

fn plugins_of(profile: &Profile, screen: usize) -> impl Iterator<Item = (usize, &str, &toml::Table, bool)> {
    let n = profile.screens.get(screen).map_or(0, |s| s.elements.len());
    (0..n)
        .chain(std::iter::once(BACKGROUND))
        .filter_map(move |i| plugin_at(profile, screen, i).map(|(p, s, bg)| (i, p, s, bg)))
}

/// `slots` is keyed by (screen, element); a background plugin's element is [`BACKGROUND`].
pub struct Widgets {
    host: PluginHost,
    dirs: Vec<(PathBuf, bool)>,
    services: Arc<Mutex<DaemonServices>>,
    grants: HashMap<String, Vec<Capability>>,
    slots: HashMap<(usize, usize), Slot>,
    provisioned: Option<usize>,
    stamp: Vec<(PathBuf, Option<std::time::SystemTime>)>,
}

fn folder_stamp(dirs: &[(PathBuf, bool)]) -> Vec<(PathBuf, Option<std::time::SystemTime>)> {
    let mut out = Vec::new();
    for (dir, _) in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for e in entries.flatten() {
            for f in ["plugin.toml", "plugin.wasm"] {
                let p = e.path().join(f);
                if let Ok(m) = std::fs::metadata(&p) {
                    out.push((p, m.modified().ok()));
                }
            }
        }
    }
    out.sort();
    out
}

impl Widgets {
    pub fn new(dirs: &[(PathBuf, bool)], cache_dir: Option<PathBuf>) -> Self {
        let services = Arc::new(Mutex::new(DaemonServices {
            reduced_motion: false,
            hub: None,
            text: TextMeasurer::new(),
            sensors: Sensors::new(),
            media: Media::new(),
        }));
        let mut host = PluginHost::new(services.clone());
        if let Some(dir) = cache_dir {
            host.set_cache_dir(dir);
        }
        let mut w = Self {
            host,
            dirs: dirs.to_vec(),
            services,
            grants: HashMap::new(),
            slots: HashMap::new(),
            provisioned: None,
            stamp: Vec::new(),
        };
        w.scan();
        w
    }

    fn scan(&mut self) {
        self.stamp = folder_stamp(&self.dirs);
        for (dir, trusted) in &self.dirs {
            for e in self.host.load_dir(dir, *trusted) {
                warn!("{e}");
            }
        }
        let n = self.host.manifests().count();
        info!("{n} plugin(s) available");
    }

    pub fn rescan(&mut self) {
        self.clear();
        self.host.unload_all();
        self.scan();
    }

    pub fn rescan_if_changed(&mut self) -> bool {
        if folder_stamp(&self.dirs) == self.stamp {
            return false;
        }
        self.rescan();
        true
    }

    /// Unload data backends the visible screen does not need (NVML, the media-session watcher); they
    /// start again on demand.
    fn provision(&mut self, profile: &Profile, screen: usize) {
        if self.provisioned == Some(screen) {
            return;
        }
        self.provisioned = Some(screen);
        let needs = |cap: Capability| {
            plugins_of(profile, screen).any(|(_, plugin, _, _)| {
                self.host
                    .manifests()
                    .any(|m| m.id == plugin && m.capabilities.contains(&cap))
            })
        };
        let (sensors, media) = (needs(Capability::Sensors), needs(Capability::Media));
        if let Ok(mut s) = self.services.lock() {
            if !sensors {
                s.sensors.release();
            }
            if !media {
                s.media.stop();
            }
        }
    }

    pub fn for_config(
        root: &std::path::Path,
        app: &opennexus_core::AppConfig,
        extra: Option<PathBuf>,
    ) -> Self {
        let mut w = Self::new(
            &plugin_dirs(root, extra),
            opennexus_core::paths::plugin_cache_dir(),
        );
        w.apply(app);
        w
    }

    pub fn apply(&mut self, app: &opennexus_core::AppConfig) {
        self.set_grants(&app.grants);
        self.set_reduced_motion(
            app.reduce_motion
                .resolve(opennexus_platform::system_reduced_motion),
        );
    }

    /// Widgets restart when it changes, so running animations stop or start at once.
    pub fn set_reduced_motion(&mut self, on: bool) {
        let changed = self
            .services
            .lock()
            .map(|mut s| std::mem::replace(&mut s.reduced_motion, on) != on)
            .unwrap_or(false);
        if changed {
            self.clear();
        }
    }

    /// Drops the running instances: each takes its hub when it is made.
    pub fn set_hub(&mut self, hub: Option<opennexus_connectors::Hub>) {
        if let Ok(mut s) = self.services.lock() {
            s.hub = hub;
        }
        self.clear();
    }

    pub fn wake(&mut self, owners: &std::collections::HashSet<u64>, now: Instant) {
        if owners.is_empty() {
            return;
        }
        for slot in self.slots.values_mut() {
            if let Ok(w) = &slot.widget
                && owners.contains(&w.owner())
            {
                slot.due = Some(now);
            }
        }
    }

    pub fn set_grants(&mut self, grants: &std::collections::BTreeMap<String, Vec<String>>) {
        self.grants = grants
            .iter()
            .map(|(id, caps)| {
                let caps = caps.iter().filter_map(|c| Capability::from_name(c)).collect();
                (id.clone(), caps)
            })
            .collect();
    }

    pub fn manifests(&self) -> Vec<(crate::Manifest, bool)> {
        let mut m: Vec<_> = self
            .host
            .manifests()
            .map(|m| (m.clone(), self.host.is_bundled(&m.id)))
            .collect();
        m.sort_by(|a, b| a.0.name.cmp(&b.0.name));
        m
    }

    /// Keeps instances whose widget, settings and grants are unchanged, so those with history (the
    /// sensors graph, a scrolling title) survive an unrelated edit.
    pub fn sync(&mut self, profile: &Profile) {
        let grants = &self.grants;
        self.slots.retain(|(s, i), slot| {
            let Some((plugin, settings, _)) = plugin_at(profile, *s, *i) else {
                return false;
            };
            let json = serde_json::to_string(settings).unwrap_or_else(|_| "{}".into());
            let granted = grants.get(plugin).cloned().unwrap_or_default();
            slot.made_from == (plugin.to_string(), json, granted)
        });
        self.provisioned = None;
    }

    pub fn clear(&mut self) {
        self.slots.clear();
        self.provisioned = None;
    }

    pub fn ensure_screen(&mut self, profile: &Profile, screen: usize, now: Instant) -> bool {
        self.provision(profile, screen);
        let mut created = false;
        for (i, plugin, settings, background) in plugins_of(profile, screen) {
            if self.slots.contains_key(&(screen, i)) {
                continue;
            }
            let json = serde_json::to_string(settings).unwrap_or_else(|_| "{}".into());
            let grants = self.grants.get(plugin).map(Vec::as_slice).unwrap_or(&[]);
            let kind_ok = self.host.manifests().find(|m| m.id == plugin).is_none_or(|m| {
                if background {
                    m.is_background()
                } else {
                    m.is_widget()
                }
            });
            let widget = if kind_ok {
                self.host.instantiate(plugin, &json, grants)
            } else if background {
                Err("not a background plugin".to_string())
            } else {
                Err("not a widget plugin".to_string())
            };
            if let Err(e) = &widget {
                warn!(
                    "{} {plugin}: {e}",
                    if background { "background" } else { "widget" }
                );
            }
            self.slots.insert(
                (screen, i),
                Slot {
                    widget,
                    due: Some(now),
                    made_from: (plugin.to_string(), json, grants.to_vec()),
                },
            );
            created = true;
        }
        created
    }

    pub fn next_due(&self, screen: usize) -> Option<Instant> {
        self.slots
            .iter()
            .filter(|((s, _), _)| *s == screen)
            .filter_map(|(_, slot)| slot.due)
            .min()
    }

    pub fn tick(&mut self, screen: usize, now: Instant) -> bool {
        let mut redraw = false;
        for ((s, _), slot) in self.slots.iter_mut() {
            if *s != screen || slot.due.is_none_or(|d| d > now) {
                continue;
            }
            slot.due = match &mut slot.widget {
                Ok(w) => w.update().map(|d| now + d),
                Err(_) => None,
            };
            redraw = true;
        }
        redraw
    }

    pub fn render_alone(&mut self, plugin: &str, w: u32, h: u32) -> WidgetContent {
        let grants = self.grants.get(plugin).map(Vec::as_slice).unwrap_or(&[]);
        match self.host.instantiate(plugin, "{}", grants) {
            Err(e) => WidgetContent::Error(e.to_string()),
            Ok(mut widget) => {
                widget.update();
                match widget.render(w, h) {
                    Ok(ops) => WidgetContent::Ops(ops),
                    Err(e) => WidgetContent::Error(e),
                }
            }
        }
    }

    pub fn content(&mut self, screen: usize, element: usize, w: u32, h: u32) -> WidgetContent {
        match self.slots.get_mut(&(screen, element)).map(|s| &mut s.widget) {
            None => WidgetContent::Missing,
            Some(Err(e)) => WidgetContent::Error(e.clone()),
            Some(Ok(widget)) => match widget.render(w, h) {
                Ok(ops) => WidgetContent::Ops(ops),
                Err(e) => WidgetContent::Error(e),
            },
        }
    }

    pub fn touch(&mut self, screen: usize, element: usize, hold: bool, x: u32, now: Instant) -> bool {
        let Some(slot) = self.slots.get_mut(&(screen, element)) else {
            return false;
        };
        let Ok(w) = &mut slot.widget else { return false };
        let kind = if hold { TouchKind::Hold } else { TouchKind::Tap };
        let redraw = w.touch(kind, x as f32);
        if redraw {
            slot.due = Some(now);
        }
        redraw
    }
}

impl std::fmt::Debug for Widgets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Widgets")
            .field("live", &self.slots.len())
            .finish_non_exhaustive()
    }
}
