//! Runs widget plugins (WebAssembly components), each in its own `Store`: a trap, fuel exhaustion or
//! bad output disables only that widget. Gated imports need the capability in `plugin.toml` and the
//! user's grant (bundled plugins need no grant). HTTP and WebSocket reach a `[network]` host or a
//! picked connection; MQTT needs a picked connection and a `[network]` topic. Credentials never
//! reach the plugin.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use log::{debug, info, warn};
use opennexus_connectors::{Hub, WsEvent};
use opennexus_core::{ConnectionKind, Watch};
pub use opennexus_pack::{API_VERSION, Capability, Choice, Manifest, Network, Setting, SettingKind};
use opennexus_render::ops as r;
use std::sync::atomic::{AtomicU64, Ordering};
use wasmtime::component::{Component, HasSelf, Linker};
use wasmtime::{Config, Engine, Store, StoreLimits, StoreLimitsBuilder};

pub mod player;
pub mod runtime;

mod bindings {
    wasmtime::component::bindgen!({
        path: "../opennexus-plugin-api/wit",
        world: "widget",
    });
}

use bindings::opennexus::plugin::{host, types as wit};

/// Fuel per export call: a few ms of wasm.
pub const FUEL_PER_CALL: u64 = 50_000_000;
pub const MEMORY_LIMIT: usize = 16 << 20;
#[derive(Debug, thiserror::Error)]
pub enum PluginError {
    #[error("{0}: {1}")]
    Io(PathBuf, std::io::Error),
    #[error("{0}: {1}")]
    Manifest(PathBuf, String),
    #[error("plugin {0}: {1}")]
    Wasm(String, String),
}

pub trait Services: Send {
    fn measure_text(&mut self, text: &str, size: f32) -> f32;
    fn now(&mut self) -> opennexus_providers::LocalTime;
    /// `prefix` matches the start of a reading's id; "" is every reading.
    fn sensors(&mut self, prefix: &str) -> Vec<opennexus_providers::Reading>;
    fn media_now(&mut self, filter: &str) -> Option<media::MediaInfo>;
    fn media_art(&mut self, filter: &str) -> Option<Arc<media::Art>>;
    fn media_control(&mut self, cmd: media::MediaCommand, filter: &str);
    fn reduced_motion(&mut self) -> bool;
    /// None in the studio's preview: connections run in the daemon.
    fn hub(&mut self) -> Option<Hub>;
}

static NEXT_OWNER: AtomicU64 = AtomicU64::new(opennexus_connectors::DAEMON + 1);

use opennexus_providers::media;

type SharedServices = Arc<Mutex<dyn Services>>;

struct Loaded {
    manifest: Manifest,
    wasm: PathBuf,
    component: std::cell::OnceCell<Result<Component, String>>,
    trusted: bool,
}

pub struct PluginHost {
    engine: Engine,
    linker: Linker<State>,
    plugins: HashMap<String, Loaded>,
    services: SharedServices,
    cache_dir: Option<PathBuf>,
}

impl std::fmt::Debug for PluginHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginHost")
            .field("plugins", &self.plugins.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl PluginHost {
    pub fn new(services: SharedServices) -> Self {
        let mut cfg = Config::new();
        cfg.consume_fuel(true);
        let engine = Engine::new(&cfg).expect("wasmtime engine");
        let mut linker = Linker::new(&engine);
        bindings::Widget::add_to_linker::<State, HasSelf<State>>(&mut linker, |s| s)
            .expect("link host imports");
        Self {
            engine,
            linker,
            plugins: HashMap::new(),
            services,
            cache_dir: None,
        }
    }

    /// Cached native code skips compilation at later starts, and with it the compiler's working memory.
    pub fn set_cache_dir(&mut self, dir: PathBuf) {
        self.cache_dir = Some(dir);
    }

    fn component<'a>(&self, p: &'a Loaded) -> Result<&'a Component, String> {
        p.component
            .get_or_init(|| {
                let t = Instant::now();
                let r = compile_cached(&self.engine, &p.manifest.id, &p.wasm, self.cache_dir.as_deref());
                if let Ok((_, from_cache)) = &r {
                    info!(
                        "plugin {} {} ready in {:?}{}",
                        p.manifest.id,
                        p.manifest.version,
                        t.elapsed(),
                        if *from_cache { " (cached)" } else { "" }
                    );
                }
                r.map(|(c, _)| c)
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    pub fn unload_all(&mut self) {
        self.plugins.clear();
    }

    /// `trusted` dirs hold bundled plugins. Later dirs override earlier ones with the same id.
    pub fn load_dir(&mut self, dir: &Path, trusted: bool) -> Vec<PluginError> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut errors = Vec::new();
        for e in entries.flatten() {
            // The installer's staging folders and backups.
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if e.path().join("plugin.toml").is_file()
                && let Err(err) = self.load_one(&e.path(), trusted)
            {
                errors.push(err);
            }
        }
        errors
    }

    fn load_one(&mut self, dir: &Path, trusted: bool) -> Result<(), PluginError> {
        let mpath = dir.join("plugin.toml");
        let text = std::fs::read_to_string(&mpath).map_err(|e| PluginError::Io(mpath.clone(), e))?;
        let manifest = Manifest::parse(&text).map_err(|e| PluginError::Manifest(mpath.clone(), e))?;
        let wasm = dir.join("plugin.wasm");
        if let Err(e) = std::fs::metadata(&wasm) {
            return Err(PluginError::Io(wasm, e));
        }
        debug!(
            "plugin {} {} found ({}{:?})",
            manifest.id,
            manifest.version,
            if trusted { "bundled, " } else { "" },
            manifest.capabilities
        );
        self.plugins.insert(
            manifest.id.clone(),
            Loaded {
                manifest,
                wasm,
                component: std::cell::OnceCell::new(),
                trusted,
            },
        );
        Ok(())
    }

    pub fn is_bundled(&self, id: &str) -> bool {
        self.plugins.get(id).is_some_and(|p| p.trusted)
    }

    pub fn manifests(&self) -> impl Iterator<Item = &Manifest> {
        self.plugins.values().map(|p| &p.manifest)
    }

    /// `granted` is ignored for bundled plugins, which get every capability they declare.
    pub fn instantiate(
        &self,
        id: &str,
        settings_json: &str,
        granted: &[Capability],
    ) -> Result<Widget, String> {
        let p = self.plugins.get(id).ok_or_else(|| "not installed".to_string())?;
        let caps: BTreeSet<Capability> = if p.trusted {
            p.manifest.capabilities.clone()
        } else {
            p.manifest
                .capabilities
                .iter()
                .copied()
                .filter(|c| granted.contains(c))
                .collect()
        };
        let hub = self.services.lock().ok().and_then(|mut s| s.hub());
        let state = State {
            id: id.to_string(),
            caps,
            services: self.services.clone(),
            owner: NEXT_OWNER.fetch_add(1, Ordering::Relaxed),
            hub,
            connections: picked_connections(&p.manifest, settings_json),
            network: p.manifest.network.clone(),
            created: Instant::now(),
            limits: StoreLimitsBuilder::new()
                .memory_size(MEMORY_LIMIT)
                .instances(4)
                .tables(16)
                .build(),
        };
        let mut store = Store::new(&self.engine, state);
        store.limiter(|s| &mut s.limits);
        store.set_fuel(FUEL_PER_CALL).map_err(|e| e.to_string())?;
        let component = self.component(p)?;
        let inst = bindings::Widget::instantiate(&mut store, component, &self.linker)
            .map_err(|e| format!("{e:#}"))?;
        let mut w = Widget {
            store,
            inst,
            failed: None,
        };
        w.call(|inst, store| inst.call_init(store, settings_json))?
            .map_err(|e| format!("init: {e}"))?;
        Ok(w)
    }
}

/// The bool is true when the native code came from the cache.
fn compile_cached(
    engine: &Engine,
    id: &str,
    wasm: &Path,
    cache_dir: Option<&Path>,
) -> Result<(Component, bool), String> {
    use std::hash::{Hash, Hasher};
    let bytes = std::fs::read(wasm).map_err(|e| format!("{}: {e}", wasm.display()))?;
    let compile = || Component::new(engine, &bytes).map_err(|e| format!("{e:#}"));
    let Some(dir) = cache_dir else {
        return compile().map(|c| (c, false));
    };

    // The engine hash covers the wasmtime version, target and config, so a stale entry is never
    // looked up again.
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    engine.precompile_compatibility_hash().hash(&mut h);
    let safe_id: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let path = dir.join(format!("{safe_id}-{:016x}.cwasm", h.finish()));

    if path.is_file() {
        match load_precompiled(engine, &path) {
            Ok(c) => return Ok((c, true)),
            Err(e) => warn!("plugin {id}: ignoring cache entry {}: {e:#}", path.display()),
        }
    }
    let component = compile()?;
    match component.serialize() {
        Ok(native) => {
            let _ = std::fs::create_dir_all(dir);
            if let Ok(entries) = std::fs::read_dir(dir) {
                for e in entries.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if name.starts_with(&format!("{safe_id}-")) && name.ends_with(".cwasm") {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
            if opennexus_pack::write_atomic(&path, &native).is_err() {
                warn!("plugin {id}: could not write compile cache in {}", dir.display());
            }
        }
        Err(e) => warn!("plugin {id}: could not serialize compiled code: {e:#}"),
    }
    Ok((component, false))
}

#[allow(unsafe_code)]
fn load_precompiled(engine: &Engine, path: &Path) -> wasmtime::Result<Component> {
    // SAFETY: the per-user cache holds only what the daemon or studio serialized; wasmtime rejects
    // other versions and configs. The file is mapped, so it must not change while in use: entries
    // are replaced by rename (`write_atomic`) or unlinked, never edited. Anyone able to write here
    // can already run code as the user.
    unsafe { Component::deserialize_file(engine, path) }
}

fn picked_connections(m: &Manifest, settings_json: &str) -> Vec<String> {
    let Ok(serde_json::Value::Object(v)) = serde_json::from_str::<serde_json::Value>(settings_json) else {
        return Vec::new();
    };
    m.settings
        .iter()
        .filter(|s| s.kind == SettingKind::Connection)
        .filter_map(|s| v.get(&s.key)?.as_str())
        .filter(|c| !c.is_empty())
        .map(str::to_string)
        .collect()
}

struct State {
    id: String,
    caps: BTreeSet<Capability>,
    services: SharedServices,
    owner: u64,
    hub: Option<Hub>,
    connections: Vec<String>,
    network: Network,
    created: Instant,
    limits: StoreLimits,
}

impl Drop for State {
    fn drop(&mut self) {
        if let Some(h) = &self.hub {
            h.release(self.owner);
        }
    }
}

const PREVIEW: &str =
    "connections work on the strip (the OpenNexus service runs them), not in the studio's preview";
const MAX_SEND: usize = 1 << 20;

fn url_host(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let auth = rest.split(['/', '?', '#']).next()?;
    let hostport = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
    let host = if let Some(v6) = hostport.strip_prefix('[') {
        v6.split(']').next()?
    } else {
        hostport.split(':').next()?
    };
    (!host.is_empty()).then(|| host.to_string())
}

impl State {
    fn need(&self, cap: Capability) -> Result<(), String> {
        if self.caps.contains(&cap) {
            Ok(())
        } else {
            Err(format!("capability {} is not granted", cap.name()))
        }
    }

    fn hub(&self) -> Result<&Hub, String> {
        self.hub.as_ref().ok_or_else(|| PREVIEW.to_string())
    }

    fn picked(&self, name: &str) -> Result<(), String> {
        if self.connections.iter().any(|c| c == name) {
            Ok(())
        } else {
            Err(format!(
                "connection {name:?} is not picked in this element's settings"
            ))
        }
    }

    fn allowed_url(&self, url: &str) -> Result<(), String> {
        let host = url_host(url).ok_or_else(|| format!("{url:?} is not an absolute URL"))?;
        if self.network.allows_host(&host) {
            Ok(())
        } else {
            Err(format!("{host} is not in the plugin's [network] hosts"))
        }
    }
}

impl wit::Host for State {}

impl host::Host for State {
    fn log(&mut self, level: wit::LogLevel, message: String) {
        let msg: String = message.chars().take(500).collect();
        match level {
            wit::LogLevel::Error => warn!("[{}] {msg}", self.id),
            wit::LogLevel::Warn => warn!("[{}] {msg}", self.id),
            wit::LogLevel::Info => info!("[{}] {msg}", self.id),
            wit::LogLevel::Debug => debug!("[{}] {msg}", self.id),
        }
    }

    fn measure_text(&mut self, text: String, size: f32) -> f32 {
        self.services
            .lock()
            .map(|mut s| s.measure_text(&text, size.clamp(1.0, 200.0)))
            .unwrap_or(0.0)
    }

    fn uptime_ms(&mut self) -> u64 {
        self.created.elapsed().as_millis() as u64
    }

    fn prefers_reduced_motion(&mut self) -> bool {
        self.services
            .lock()
            .map(|mut s| s.reduced_motion())
            .unwrap_or(false)
    }

    fn now(&mut self) -> Option<wit::LocalTime> {
        if !self.caps.contains(&Capability::Clock) {
            return None;
        }
        let t = self.services.lock().ok()?.now();
        Some(wit::LocalTime {
            year: t.year,
            month: t.month,
            day: t.day,
            hour: t.hour,
            minute: t.minute,
            second: t.second,
            millisecond: t.millisecond,
            weekday: t.weekday,
        })
    }

    fn sensors(&mut self, prefix: String) -> Vec<wit::Reading> {
        if !self.caps.contains(&Capability::Sensors) {
            return Vec::new();
        }
        let Ok(mut s) = self.services.lock() else {
            return Vec::new();
        };
        s.sensors(&prefix)
            .into_iter()
            .map(|r| wit::Reading {
                id: r.id,
                label: r.label,
                value: r.value,
                unit: r.unit,
            })
            .collect()
    }

    fn media_now(&mut self, source_filter: String) -> Option<wit::MediaInfo> {
        if !self.caps.contains(&Capability::Media) {
            return None;
        }
        let i = self.services.lock().ok()?.media_now(&source_filter)?;
        Some(wit::MediaInfo {
            title: i.title,
            artist: i.artist,
            album: i.album,
            source: i.source,
            playing: i.playing,
            position_ms: i.position_ms,
            duration_ms: i.duration_ms,
            track_key: i.track_key,
        })
    }

    fn media_art(&mut self, source_filter: String) -> Option<wit::Art> {
        if !self.caps.contains(&Capability::Media) {
            return None;
        }
        let a = self.services.lock().ok()?.media_art(&source_filter)?;
        Some(wit::Art {
            width: a.width,
            height: a.height,
            rgba: a.rgba.clone(),
        })
    }

    fn media_control(&mut self, command: wit::MediaCommand, source_filter: String) {
        if !self.caps.contains(&Capability::Media) {
            return;
        }
        let cmd = match command {
            wit::MediaCommand::PlayPause => media::MediaCommand::PlayPause,
            wit::MediaCommand::Next => media::MediaCommand::Next,
            wit::MediaCommand::Prev => media::MediaCommand::Prev,
        };
        if let Ok(mut s) = self.services.lock() {
            s.media_control(cmd, &source_filter);
        }
    }

    fn http_send(&mut self, r: wit::HttpRequest) -> Result<u64, String> {
        self.need(Capability::Http)?;
        if r.body.len() > MAX_SEND || r.headers.len() > 64 {
            return Err("the request is too large".into());
        }
        let connection = if r.connection.is_empty() {
            self.allowed_url(&r.url)?;
            None
        } else {
            self.picked(&r.connection)?;
            Some(r.connection.as_str())
        };
        self.hub()?
            .http_send(self.owner, connection, &r.method, &r.url, &r.headers, &r.body)
    }

    fn http_result(&mut self, id: u64) -> Option<Result<wit::HttpResponse, String>> {
        let hub = self.hub.as_ref()?;
        hub.http_take(self.owner, id).map(|r| {
            r.map(|x| wit::HttpResponse {
                status: x.status,
                headers: x.headers,
                body: x.body,
            })
        })
    }

    fn mqtt_subscribe(&mut self, connection: String, filter: String) -> Result<(), String> {
        self.need(Capability::Mqtt)?;
        self.picked(&connection)?;
        if !self.network.allows_subscribe(&filter) {
            return Err(format!("{filter} is not in the plugin's [network] subscribe"));
        }
        self.hub()?.mqtt_subscribe(self.owner, &connection, &filter)
    }

    fn mqtt_publish(
        &mut self,
        connection: String,
        topic: String,
        payload: Vec<u8>,
        retain: bool,
    ) -> Result<(), String> {
        self.need(Capability::Mqtt)?;
        self.picked(&connection)?;
        if !self.network.allows_publish(&topic) {
            return Err(format!("{topic} is not in the plugin's [network] publish"));
        }
        if payload.len() > MAX_SEND {
            return Err("the payload is too large".into());
        }
        self.hub()?.mqtt_publish(&connection, &topic, &payload, retain)
    }

    fn mqtt_take(&mut self) -> Vec<wit::MqttMessage> {
        let Some(hub) = &self.hub else { return Vec::new() };
        hub.mqtt_take(self.owner)
            .into_iter()
            .map(|m| wit::MqttMessage {
                connection: m.connection,
                topic: m.topic,
                payload: m.payload,
                retained: m.retained,
            })
            .collect()
    }

    fn ws_open(&mut self, target: String) -> Result<u32, String> {
        self.need(Capability::Websocket)?;
        if opennexus_connectors::is_ws_url(&target) {
            self.allowed_url(&target)?;
        } else {
            self.picked(&target)?;
        }
        self.hub()?.ws_open(self.owner, &target)
    }

    fn ws_send(&mut self, socket: u32, text: String) -> Result<(), String> {
        if text.len() > MAX_SEND {
            return Err("the message is too large".into());
        }
        self.hub()?.ws_send(self.owner, socket, &text)
    }

    fn ws_take(&mut self, socket: u32) -> Vec<wit::WsEvent> {
        let Some(hub) = &self.hub else { return Vec::new() };
        hub.ws_take(self.owner, socket)
            .into_iter()
            .map(|e| match e {
                WsEvent::Open => wit::WsEvent::Open,
                WsEvent::Text(t) => wit::WsEvent::Text(t),
                WsEvent::Closed(why) => wit::WsEvent::Closed(why),
            })
            .collect()
    }

    fn ws_close(&mut self, socket: u32) {
        if let Some(h) = &self.hub {
            h.ws_close(self.owner, socket);
        }
    }

    fn watch(&mut self, spec: wit::WatchSpec) -> Option<String> {
        self.picked(&spec.connection).ok()?;
        let hub = self.hub.as_ref()?;
        let cap = match hub.kind(&spec.connection)? {
            ConnectionKind::Http => Capability::Http,
            ConnectionKind::Mqtt => {
                if !self.network.allows_subscribe(&spec.source) {
                    return None;
                }
                Capability::Mqtt
            }
            ConnectionKind::Websocket | ConnectionKind::Obs | ConnectionKind::HomeAssistant => {
                Capability::Websocket
            }
        };
        if !self.caps.contains(&cap) {
            return None;
        }
        hub.watch(
            self.owner,
            &Watch {
                connection: spec.connection,
                source: spec.source,
                pointer: spec.pointer,
                interval: (spec.interval_s > 0).then_some(spec.interval_s),
            },
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchKind {
    Press,
    Release,
    Tap,
    Hold,
}

pub struct Widget {
    store: Store<State>,
    inst: bindings::Widget,
    failed: Option<String>,
}

impl std::fmt::Debug for Widget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Widget")
            .field("id", &self.store.data().id)
            .field("failed", &self.failed)
            .finish()
    }
}

/// Limits on what one frame may send the renderer: too many ops disables the plugin, an oversized
/// image is dropped.
const MAX_OPS: usize = 4096;
const MAX_IMAGE_BYTES: usize = 640 * 48 * 4 * 4;

impl Widget {
    pub fn owner(&self) -> u64 {
        self.store.data().owner
    }

    pub fn error(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    fn call<T>(
        &mut self,
        f: impl FnOnce(&bindings::Widget, &mut Store<State>) -> wasmtime::Result<T>,
    ) -> Result<T, String> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        let _ = self.store.set_fuel(FUEL_PER_CALL);
        match f(&self.inst, &mut self.store) {
            Ok(v) => Ok(v),
            Err(e) => {
                let msg = if self.store.get_fuel().is_ok_and(|f| f == 0) {
                    "stopped: used too much CPU".to_string()
                } else {
                    format!("crashed: {}", e.root_cause())
                };
                warn!("plugin {} {msg}", self.store.data().id);
                self.failed = Some(msg.clone());
                Err(msg)
            }
        }
    }

    /// Time until the widget wants a redraw. None: nothing scheduled, or it failed.
    pub fn update(&mut self) -> Option<Duration> {
        self.call(|i, s| i.call_update(s))
            .ok()
            .flatten()
            .map(|ms| Duration::from_millis(u64::from(ms.clamp(16, 3_600_000))))
    }

    pub fn render(&mut self, width: u32, height: u32) -> Result<Vec<r::DrawOp>, String> {
        let ops = self.call(|i, s| i.call_render(s, width, height))?;
        if ops.len() > MAX_OPS {
            let msg = format!("too many draw ops ({})", ops.len());
            self.failed = Some(msg.clone());
            return Err(msg);
        }
        Ok(ops.into_iter().filter_map(convert).collect())
    }

    /// `x` is widget-local. True if the widget wants a redraw.
    pub fn touch(&mut self, kind: TouchKind, x: f32) -> bool {
        let kind = match kind {
            TouchKind::Press => wit::TouchKind::Press,
            TouchKind::Release => wit::TouchKind::Release,
            TouchKind::Tap => wit::TouchKind::Tap,
            TouchKind::Hold => wit::TouchKind::Hold,
        };
        self.call(|i, s| i.call_on_touch(s, wit::Touch { kind, x }))
            .unwrap_or(false)
    }
}

fn color(c: wit::Color) -> opennexus_core::Color {
    opennexus_core::Color([c.r, c.g, c.b, c.a])
}

fn rect(x: wit::Rect) -> r::Rect {
    r::Rect {
        x: x.x,
        y: x.y,
        w: x.w,
        h: x.h,
    }
}

fn finite(v: &[f32]) -> bool {
    v.iter().all(|x| x.is_finite())
}

fn convert(op: wit::DrawOp) -> Option<r::DrawOp> {
    Some(match op {
        wit::DrawOp::FillRect(f) if finite(&[f.rect.x, f.rect.y, f.rect.w, f.rect.h, f.radius]) => {
            r::DrawOp::FillRect {
                rect: rect(f.rect),
                radius: f.radius.max(0.0),
                color: color(f.color),
            }
        }
        wit::DrawOp::StrokeRect(f)
            if finite(&[f.rect.x, f.rect.y, f.rect.w, f.rect.h, f.radius, f.width]) =>
        {
            r::DrawOp::StrokeRect {
                rect: rect(f.rect),
                radius: f.radius.max(0.0),
                width: f.width.clamp(0.1, 48.0),
                color: color(f.color),
            }
        }
        wit::DrawOp::Circle(c) if finite(&[c.cx, c.cy, c.r]) => r::DrawOp::Circle {
            cx: c.cx,
            cy: c.cy,
            r: c.r.max(0.0),
            color: color(c.color),
        },
        wit::DrawOp::Line(l) if finite(&[l.x0, l.y0, l.x1, l.y1, l.width]) => r::DrawOp::Line {
            x0: l.x0,
            y0: l.y0,
            x1: l.x1,
            y1: l.y1,
            width: l.width.clamp(0.1, 48.0),
            color: color(l.color),
        },
        wit::DrawOp::Text(t) if finite(&[t.x, t.y, t.size]) => r::DrawOp::Text {
            text: t.text.chars().take(256).collect(),
            x: t.x,
            y: t.y,
            size: t.size.clamp(4.0, 96.0),
            color: color(t.color),
            align: match t.align {
                wit::Align::Start => r::Align::Start,
                wit::Align::Center => r::Align::Center,
                wit::Align::End => r::Align::End,
            },
        },
        wit::DrawOp::Image(i) if i.rgba.len() <= MAX_IMAGE_BYTES => r::DrawOp::Image {
            width: i.width,
            height: i.height,
            rgba: i.rgba,
            dest: rect(i.dest),
        },
        wit::DrawOp::PushClip(c) => r::DrawOp::PushClip(rect(c)),
        wit::DrawOp::PopClip => r::DrawOp::PopClip,
        wit::DrawOp::FillRect(_)
        | wit::DrawOp::StrokeRect(_)
        | wit::DrawOp::Circle(_)
        | wit::DrawOp::Line(_)
        | wit::DrawOp::Text(_)
        | wit::DrawOp::Image(_) => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::url_host;

    #[test]
    fn the_host_of_a_url_is_what_a_request_reaches() {
        let host = |url| url_host(url).unwrap_or_default();
        assert_eq!(host("https://example.com/x?y#z"), "example.com");
        assert_eq!(host("https://user@[::1]:8080/x"), "::1");
        assert_eq!(host("http://allowed.com@evil.com/"), "evil.com");
        assert_eq!(host("http://evil.com/@allowed.com"), "evil.com");
        assert_eq!(host("http://evil.com?@allowed.com"), "evil.com");
        assert_eq!(url_host("example.com/x"), None);
        assert_eq!(url_host("http:///x"), None);
    }
}
