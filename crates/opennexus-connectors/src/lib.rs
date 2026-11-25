//! The daemon's network connections for buttons, live states and plugins, behind one [`Hub`].
//! Only [`Hub::test`], [`Hub::browse`] and [`Hub::set_secret`] block; other results wait in
//! [`Hub::take_events`]. The hub adds secrets itself, so plugins never see them.

#![forbid(unsafe_code)]

mod ha;
pub mod http;
mod mqtt;
mod obs;
pub mod secrets;
mod tls;
pub mod value;
mod watches;
mod worker;
pub mod ws;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded, unbounded};
use log::{debug, info, warn};
use opennexus_core::{Action, Connection, ConnectionKind, Watch};

pub use http::{HttpRequest, HttpResponse};
pub use secrets::{Keychain, Memory, Secrets};
use watches::Watches;

/// A plugin instance, or [`DAEMON`] for buttons and live states.
pub type Owner = u64;
pub const DAEMON: Owner = 0;

/// Per plugin. [`DAEMON`] is exempt, except from [`QUEUE`](limits::QUEUE).
pub mod limits {
    pub const HTTP_IN_FLIGHT: usize = 4;
    pub const HTTP_PER_SECOND: u32 = 10;
    /// MQTT or WebSocket messages waiting to be taken; the oldest is dropped first.
    pub const QUEUE: usize = 64;
    pub const SOCKETS: usize = 2;
}

/// Limit for each step of connecting (every address tried, every handshake read, every login
/// answer), so a whole login can take longer.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
pub const BROWSE_TIMEOUT: Duration = Duration::from_secs(6);

/// Shared with the plugin host, which checks URLs against the plugin's hosts and names against
/// its picked connections: it must read a target exactly as [`Hub::ws_open`] does.
pub fn is_ws_url(target: &str) -> bool {
    let lower = target.trim().to_ascii_lowercase();
    lower.starts_with("ws://") || lower.starts_with("wss://")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// HTTP connections before their first request.
    Ready,
    Connecting,
    /// With what the server said about itself ("OBS WebSocket 5.5.2", "HTTP 200").
    Connected(String),
    Failed(String),
}

#[derive(Debug, Default)]
pub struct Events {
    /// Plugin instances with a result or message waiting, or a watched value that changed.
    pub owners: HashSet<Owner>,
    pub watches_changed: bool,
    /// Finished actions, by the ticket [`Hub::run`] returned.
    pub done: Vec<(u64, Result<(), String>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MqttMessage {
    pub connection: String,
    pub topic: String,
    pub payload: Vec<u8>,
    pub retained: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsEvent {
    /// Connected (and logged in, for OBS and Home Assistant).
    Open,
    Text(String),
    /// Always the last event; the text says why.
    Closed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Browse {
    ObsScenes,
    ObsInputs,
    HaEntities,
    HaServices,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub value: String,
    pub label: String,
}

#[derive(Debug)]
pub(crate) enum Cmd {
    Run(u64, Action),
    Browse(Browse, worker::BrowseReply),
    Resync,
    Publish {
        topic: String,
        payload: Vec<u8>,
        retain: bool,
    },
    Stop,
}

struct WorkerHandle {
    tx: Sender<Cmd>,
    stop: Arc<AtomicBool>,
    conn: Connection,
}

struct Socket {
    tx: Sender<SocketCmd>,
    events: VecDeque<WsEvent>,
}

pub(crate) enum SocketCmd {
    Send(String),
    Close,
}

#[derive(Default)]
struct OwnerBox {
    /// By request id; `None` while the request is still running.
    http: HashMap<u64, Option<Result<HttpResponse, String>>>,
    http_started: VecDeque<Instant>,
    mqtt: VecDeque<MqttMessage>,
    /// (connection, filter), and whether the broker was asked for it on this owner's behalf.
    subs: BTreeMap<(String, String), bool>,
    /// (connection, topic) received since the connection came up.
    heard: HashSet<(String, String)>,
    sockets: HashMap<u32, Socket>,
}

#[derive(Default)]
struct State {
    connections: BTreeMap<String, Connection>,
    workers: HashMap<String, WorkerHandle>,
    status: BTreeMap<String, Status>,
    watches: Watches,
    owners: HashMap<Owner, OwnerBox>,
    events: Events,
}

pub(crate) struct Inner {
    state: Mutex<State>,
    secrets: Arc<dyn Secrets>,
    /// Read once per connection: the keychain can be slow, or ask the user.
    secret_cache: Mutex<HashMap<String, Option<String>>>,
    notify: Box<dyn Fn() + Send + Sync>,
    http: http::Client,
    http_jobs: Sender<HttpJob>,
    ids: AtomicU64,
    /// Ends the poll thread's sleep. Dropped with the hub, which ends the thread.
    poll_wake: Sender<()>,
}

enum Reply {
    Action(u64),
    Owner(Owner, u64),
    Watch(watches::Poll),
    Wait(Sender<Result<HttpResponse, String>>),
}

struct HttpJob {
    connection: Option<String>,
    req: HttpRequest,
    insecure: bool,
    reply: Reply,
}

#[derive(Clone)]
pub struct Hub {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Hub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = self.inner.state.lock();
        f.debug_struct("Hub")
            .field(
                "connections",
                &state
                    .map(|s| s.connections.keys().cloned().collect::<Vec<_>>())
                    .ok(),
            )
            .finish_non_exhaustive()
    }
}

const HTTP_THREADS: usize = 4;

impl Hub {
    /// `notify` is called from any thread whenever there is something for [`Hub::take_events`].
    pub fn new(secrets: Arc<dyn Secrets>, notify: impl Fn() + Send + Sync + 'static) -> Self {
        let (tx, rx) = unbounded::<HttpJob>();
        let (poll_wake, wake_rx) = bounded(1);
        let inner = Arc::new(Inner {
            state: Mutex::new(State::default()),
            secrets,
            secret_cache: Mutex::new(HashMap::new()),
            notify: Box::new(notify),
            http: http::Client::new(),
            http_jobs: tx,
            ids: AtomicU64::new(1),
            poll_wake,
        });
        for i in 0..HTTP_THREADS {
            let rx = rx.clone();
            let weak = Arc::downgrade(&inner);
            std::thread::Builder::new()
                .name(format!("http-{i}"))
                .spawn(move || http_thread(weak, rx))
                .expect("spawn http thread");
        }
        let weak = Arc::downgrade(&inner);
        std::thread::Builder::new()
            .name("watch-poll".into())
            .spawn(move || poll_thread(weak, wake_rx))
            .expect("spawn poll thread");
        Self { inner }
    }

    fn id(&self) -> u64 {
        self.inner.ids.fetch_add(1, Ordering::Relaxed)
    }

    pub fn configure(&self, connections: &BTreeMap<String, Connection>) {
        let mut state = self.inner.lock();
        let gone: Vec<String> = state
            .workers
            .iter()
            .filter(|(name, w)| connections.get(*name) != Some(&w.conn))
            .map(|(n, _)| n.clone())
            .collect();
        for name in gone {
            if let Some(w) = state.workers.remove(&name) {
                stop_worker(&w);
            }
        }
        state.connections = connections.clone();
        state.status.retain(|n, _| connections.contains_key(n));
        for (name, conn) in connections {
            if !has_session(conn.kind) {
                state.status.entry(name.clone()).or_insert(Status::Ready);
                continue;
            }
            if !state.workers.contains_key(name) {
                state.status.insert(name.clone(), Status::Connecting);
                let w = worker::spawn(&self.inner, name.clone(), conn.clone());
                state.workers.insert(name.clone(), w);
            }
        }
        let need: Vec<String> = connections
            .iter()
            .filter(|(_, c)| c.uses_secret())
            .map(|(n, _)| n.clone())
            .collect();
        self.inner.read_secrets(need);
        let changed = state.watches.reconfigure(connections, Instant::now());
        let changed = state.note_watches(changed);
        drop(state);
        self.inner.wake_poller();
        if changed {
            (self.inner.notify)();
        }
    }

    pub fn secret_changed(&self, connection: &str) {
        if let Ok(mut c) = self.inner.secret_cache.lock() {
            c.remove(connection);
        }
        self.inner.read_secrets(vec![connection.to_string()]);
        let mut state = self.inner.lock();
        if let Some(w) = state.workers.remove(connection) {
            stop_worker(&w);
            let w = worker::spawn(&self.inner, connection.to_string(), w.conn.clone());
            state.status.insert(connection.to_string(), Status::Connecting);
            state.workers.insert(connection.to_string(), w);
        }
    }

    pub fn set_secret(&self, connection: &str, secret: Option<&str>) -> Result<(), String> {
        self.inner.secrets.set(connection, secret)?;
        self.secret_changed(connection);
        Ok(())
    }

    /// False too while the secret is still being read. Never reads the keychain itself: that can
    /// wait on a macOS prompt, and the daemon's loop asks this for every status.
    pub fn has_secret(&self, connection: &str) -> bool {
        self.inner.cached_secret(connection).flatten().is_some()
    }

    pub fn kind(&self, connection: &str) -> Option<ConnectionKind> {
        self.inner.lock().connections.get(connection).map(|c| c.kind)
    }

    pub fn statuses(&self) -> BTreeMap<String, Status> {
        self.inner.lock().status.clone()
    }

    pub fn take_events(&self) -> Events {
        std::mem::take(&mut self.inner.lock().events)
    }

    /// The outcome, a refusal included, arrives in [`Events::done`] under the returned ticket.
    pub fn run(&self, action: &Action) -> u64 {
        let ticket = self.id();
        let fail = |e: String| {
            self.inner.done(ticket, Err(e));
            ticket
        };
        match action {
            Action::Http {
                connection,
                url,
                method,
                headers,
                body,
            } => {
                let extra: Vec<(String, String)> =
                    headers.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                match self.inner.http_request(
                    connection.as_deref(),
                    method.as_str(),
                    url,
                    &extra,
                    body.as_bytes(),
                ) {
                    Ok((req, insecure)) => self.inner.queue_http(HttpJob {
                        connection: connection.clone(),
                        req,
                        insecure,
                        reply: Reply::Action(ticket),
                    }),
                    Err(e) => return fail(e),
                }
            }
            other => {
                let (Some(name), Some(want)) = (other.connection(), connection_kind(other)) else {
                    return fail("not a connection action".into());
                };
                let state = self.inner.lock();
                let Some(conn) = state.connections.get(name) else {
                    drop(state);
                    return fail(format!("no connection named {name:?}"));
                };
                if conn.kind != want {
                    let k = conn.kind.label();
                    drop(state);
                    return fail(format!("{name} is a {k} connection"));
                }
                match state.workers.get(name) {
                    Some(w) => {
                        let _ = w.tx.send(Cmd::Run(ticket, other.clone()));
                    }
                    None => {
                        drop(state);
                        return fail(format!("{name} is not running"));
                    }
                }
            }
        }
        ticket
    }

    pub fn set_watches(&self, owner: Owner, watches: &[Watch]) {
        let mut state = self.inner.lock();
        let touched = state.watches.set(owner, watches, Instant::now());
        resync(&state, &touched);
        drop(state);
        self.inner.wake_poller();
    }

    /// Registers the watch on first use. None until a value arrives, and while its connection
    /// is down.
    pub fn watch(&self, owner: Owner, watch: &Watch) -> Option<String> {
        let mut state = self.inner.lock();
        if state.watches.add(owner, watch, Instant::now()) {
            resync(&state, &BTreeSet::from([watch.connection.clone()]));
            self.inner.wake_poller();
        }
        state.watches.value(watch)
    }

    pub fn value(&self, watch: &Watch) -> Option<String> {
        self.inner.lock().watches.value(watch)
    }

    pub fn release(&self, owner: Owner) {
        let mut state = self.inner.lock();
        let mut touched = state.watches.release(owner);
        if let Some(owner_state) = state.owners.remove(&owner) {
            for (c, _) in owner_state.subs.keys() {
                touched.insert(c.clone());
            }
            for s in owner_state.sockets.values() {
                let _ = s.tx.send(SocketCmd::Close);
            }
        }
        state.events.owners.remove(&owner);
        resync(&state, &touched);
    }

    /// `url` is absolute, or a path on `connection` (HTTP or Home Assistant). Returns the id for
    /// [`Hub::http_take`].
    pub fn http_send(
        &self,
        owner: Owner,
        connection: Option<&str>,
        method: &str,
        url: &str,
        headers: &[(String, String)],
        body: &[u8],
    ) -> Result<u64, String> {
        let (req, insecure) = self.inner.http_request(connection, method, url, headers, body)?;
        let id = self.id();
        {
            let mut state = self.inner.lock();
            let owner_state = state.owners.entry(owner).or_default();
            if owner != DAEMON {
                let in_flight = owner_state.http.values().filter(|r| r.is_none()).count();
                if in_flight >= limits::HTTP_IN_FLIGHT {
                    return Err(format!("at most {} requests at a time", limits::HTTP_IN_FLIGHT));
                }
                let now = Instant::now();
                while owner_state
                    .http_started
                    .front()
                    .is_some_and(|t| now - *t >= Duration::from_secs(1))
                {
                    owner_state.http_started.pop_front();
                }
                if owner_state.http_started.len() >= limits::HTTP_PER_SECOND as usize {
                    return Err(format!("at most {} requests per second", limits::HTTP_PER_SECOND));
                }
                owner_state.http_started.push_back(now);
            }
            owner_state.http.insert(id, None);
        }
        self.inner.queue_http(HttpJob {
            connection: connection.map(str::to_string),
            req,
            insecure,
            reply: Reply::Owner(owner, id),
        });
        Ok(id)
    }

    /// Gives the result once. None while the request is running, or if `id` is unknown.
    pub fn http_take(&self, owner: Owner, id: u64) -> Option<Result<HttpResponse, String>> {
        let mut state = self.inner.lock();
        let owner_state = state.owners.get_mut(&owner)?;
        if owner_state.http.get(&id)?.is_some() {
            owner_state.http.remove(&id).flatten()
        } else {
            None
        }
    }

    /// Receive MQTT messages on `connection` matching `filter`; they queue for
    /// [`Hub::mqtt_take`]. Retained messages arrive at once.
    pub fn mqtt_subscribe(&self, owner: Owner, connection: &str, filter: &str) -> Result<(), String> {
        if !value::valid_filter(filter) {
            return Err(format!("invalid topic filter {filter:?}"));
        }
        let mut state = self.inner.lock();
        self.inner.expect_kind(&state, connection, ConnectionKind::Mqtt)?;
        let added = state
            .owners
            .entry(owner)
            .or_default()
            .subs
            .insert((connection.to_string(), filter.to_string()), false)
            .is_none();
        if added {
            resync(&state, &BTreeSet::from([connection.to_string()]));
        }
        Ok(())
    }

    pub fn mqtt_publish(
        &self,
        connection: &str,
        topic: &str,
        payload: &[u8],
        retain: bool,
    ) -> Result<(), String> {
        if !value::valid_topic(topic) {
            return Err(format!("invalid topic {topic:?}"));
        }
        let state = self.inner.lock();
        self.inner.expect_kind(&state, connection, ConnectionKind::Mqtt)?;
        if !matches!(state.status.get(connection), Some(Status::Connected(_))) {
            return Err(format!("{connection} is not connected"));
        }
        let w = state.workers.get(connection).ok_or("not running")?;
        w.tx.send(Cmd::Publish {
            topic: topic.to_string(),
            payload: payload.to_vec(),
            retain,
        })
        .map_err(|_| "not running".to_string())
    }

    pub fn mqtt_take(&self, owner: Owner) -> Vec<MqttMessage> {
        let mut state = self.inner.lock();
        state
            .owners
            .get_mut(&owner)
            .map(|b| b.mqtt.drain(..).collect())
            .unwrap_or_default()
    }

    /// `target` is a `ws://` or `wss://` URL, or the name of a WebSocket, OBS or Home Assistant
    /// connection, which the hub logs in.
    pub fn ws_open(&self, owner: Owner, target: &str) -> Result<u32, String> {
        let plan = self.inner.ws_plan(target)?;
        let id = (self.id() & 0xffff_ffff) as u32;
        let (tx, rx) = unbounded();
        {
            let mut state = self.inner.lock();
            let owner_state = state.owners.entry(owner).or_default();
            if owner != DAEMON && owner_state.sockets.len() >= limits::SOCKETS {
                return Err(format!("at most {} sockets at a time", limits::SOCKETS));
            }
            owner_state.sockets.insert(
                id,
                Socket {
                    tx,
                    events: VecDeque::new(),
                },
            );
        }
        let weak = Arc::downgrade(&self.inner);
        std::thread::Builder::new()
            .name("plugin-ws".into())
            .spawn(move || worker::plugin_socket(weak, owner, id, plan, rx))
            .map_err(|e| e.to_string())?;
        Ok(id)
    }

    pub fn ws_send(&self, owner: Owner, id: u32, text: &str) -> Result<(), String> {
        let state = self.inner.lock();
        let s = state
            .owners
            .get(&owner)
            .and_then(|b| b.sockets.get(&id))
            .ok_or("no such socket")?;
        s.tx.send(SocketCmd::Send(text.to_string()))
            .map_err(|_| "closed".to_string())
    }

    /// Taking [`WsEvent::Closed`] forgets the socket.
    pub fn ws_take(&self, owner: Owner, id: u32) -> Vec<WsEvent> {
        let mut state = self.inner.lock();
        let Some(owner_state) = state.owners.get_mut(&owner) else {
            return Vec::new();
        };
        let Some(s) = owner_state.sockets.get_mut(&id) else {
            return Vec::new();
        };
        let ev: Vec<WsEvent> = s.events.drain(..).collect();
        if ev.iter().any(|e| matches!(e, WsEvent::Closed(_))) {
            owner_state.sockets.remove(&id);
        }
        ev
    }

    pub fn ws_close(&self, owner: Owner, id: u32) {
        let mut state = self.inner.lock();
        if let Some(s) = state.owners.get_mut(&owner).and_then(|b| b.sockets.remove(&id)) {
            let _ = s.tx.send(SocketCmd::Close);
        }
    }

    /// `secret` None: use the saved one. Blocks until the server answers or a timeout. Returns
    /// what the server said about itself.
    pub fn test(&self, name: &str, conn: &Connection, secret: Option<&str>) -> Result<String, String> {
        if let Some(p) = conn.problem() {
            return Err(p);
        }
        let saved;
        let secret = match secret {
            Some(s) => Some(s),
            None => {
                saved = self.saved_secret_for(name, conn)?;
                saved.as_deref()
            }
        };
        worker::test(&self.inner, conn, secret)
    }

    /// Only while `conn` still has the saved address: a secret never goes to an address the
    /// person did not save it with.
    fn saved_secret_for(&self, name: &str, conn: &Connection) -> Result<Option<String>, String> {
        match self.inner.connection(name) {
            Some(saved) if saved.url.trim() == conn.url.trim() => Ok(self.inner.secret(name)),
            Some(_) => Err("the address changed: type the password or token again to test it".into()),
            None => Ok(None),
        }
    }

    /// Blocks for up to [`BROWSE_TIMEOUT`].
    pub fn browse(&self, connection: &str, what: Browse) -> Result<Vec<Item>, String> {
        let (tx, rx) = crossbeam_channel::bounded(1);
        {
            let state = self.inner.lock();
            let want = match what {
                Browse::ObsScenes | Browse::ObsInputs => ConnectionKind::Obs,
                Browse::HaEntities | Browse::HaServices => ConnectionKind::HomeAssistant,
            };
            self.inner.expect_kind(&state, connection, want)?;
            let w = state.workers.get(connection).ok_or("not running")?;
            w.tx.send(Cmd::Browse(what, tx))
                .map_err(|_| "not running".to_string())?;
        }
        rx.recv_timeout(BROWSE_TIMEOUT)
            .map_err(|_| "no answer from the server".to_string())?
    }
}

fn connection_kind(action: &Action) -> Option<ConnectionKind> {
    match action {
        Action::Http { .. } => Some(ConnectionKind::Http),
        Action::Mqtt { .. } => Some(ConnectionKind::Mqtt),
        Action::Websocket { .. } => Some(ConnectionKind::Websocket),
        Action::Obs { .. } => Some(ConnectionKind::Obs),
        Action::HomeAssistant { .. } => Some(ConnectionKind::HomeAssistant),
        Action::Screen { .. }
        | Action::Profile { .. }
        | Action::Url { .. }
        | Action::Launch { .. }
        | Action::Brightness { .. }
        | Action::Keys { .. }
        | Action::Media { .. } => None,
    }
}

fn has_session(kind: ConnectionKind) -> bool {
    match kind {
        ConnectionKind::Http => false,
        ConnectionKind::Mqtt
        | ConnectionKind::Websocket
        | ConnectionKind::Obs
        | ConnectionKind::HomeAssistant => true,
    }
}

fn stop_worker(w: &WorkerHandle) {
    w.stop.store(true, Ordering::Relaxed);
    let _ = w.tx.send(Cmd::Stop);
}

fn resync(state: &State, connections: &BTreeSet<String>) {
    for c in connections {
        if let Some(w) = state.workers.get(c) {
            let _ = w.tx.send(Cmd::Resync);
        }
    }
}

impl State {
    /// True if anything changed: the caller then calls `notify`, after releasing the state lock
    /// (the callback may call back into the hub).
    fn note_watches(&mut self, changed: watches::Changed) -> bool {
        let Some(owners) = changed else { return false };
        self.events.watches_changed = true;
        self.events
            .owners
            .extend(owners.into_iter().filter(|o| *o != DAEMON));
        true
    }
}

impl Inner {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub(crate) fn notify(&self) {
        (self.notify)();
    }

    fn wake_poller(&self) {
        // Full means a wake-up is already waiting.
        let _ = self.poll_wake.try_send(());
    }

    /// Can block for as long as a keychain prompt stays open.
    pub(crate) fn secret(&self, connection: &str) -> Option<String> {
        if let Some(s) = self.cached_secret(connection) {
            return s;
        }
        // Not under the cache's lock: other connections' lookups don't wait on this one.
        let s = match self.secrets.get(connection) {
            Ok(s) => s,
            Err(e) => {
                warn!("connection {connection}: {e}");
                None
            }
        };
        self.secret_cache
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(connection.to_string(), s.clone());
        s
    }

    fn secret_now(&self, connection: &str, wait: bool) -> Result<Option<String>, String> {
        if wait {
            return Ok(self.secret(connection));
        }
        self.cached_secret(connection)
            .ok_or_else(|| "still reading the keychain (answer its prompt if one is open)".into())
    }

    /// `Some(None)`: none is saved. `None`: not read yet.
    fn cached_secret(&self, connection: &str) -> Option<Option<String>> {
        self.secret_cache
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(connection)
            .cloned()
    }

    /// On a thread of its own, because a keychain prompt can hold it up; until it is done
    /// [`Inner::cached_secret`] finds nothing.
    fn read_secrets(self: &Arc<Self>, names: Vec<String>) {
        if names.is_empty() {
            return;
        }
        let weak = Arc::downgrade(self);
        let _ = std::thread::Builder::new().name("secrets".into()).spawn(move || {
            for name in names {
                let Some(inner) = weak.upgrade() else { return };
                inner.secret(&name);
            }
            if let Some(inner) = weak.upgrade() {
                inner.notify();
            }
        });
    }

    fn expect_kind(&self, state: &State, name: &str, kind: ConnectionKind) -> Result<(), String> {
        match state.connections.get(name) {
            None => Err(format!("no connection named {name:?}")),
            Some(c) if c.kind != kind => Err(format!("{name} is a {} connection", c.kind.label())),
            Some(_) => Ok(()),
        }
    }

    pub(crate) fn connection(&self, name: &str) -> Option<Connection> {
        self.lock().connections.get(name).cloned()
    }

    fn http_request(
        &self,
        connection: Option<&str>,
        method: &str,
        url: &str,
        extra: &[(String, String)],
        body: &[u8],
    ) -> Result<(HttpRequest, bool), String> {
        let method = method.trim().to_ascii_uppercase();
        if !["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD"].contains(&method.as_str()) {
            return Err(format!("unsupported method {method}"));
        }
        let (url, mut headers, insecure) = match connection {
            None => {
                let lower = url.trim().to_ascii_lowercase();
                if !(lower.starts_with("http://") || lower.starts_with("https://")) {
                    return Err("the address must start with http:// or https://".into());
                }
                (url.trim().to_string(), Vec::new(), false)
            }
            Some(name) => {
                let conn = self
                    .connection(name)
                    .ok_or_else(|| format!("no connection named {name:?}"))?;
                match conn.kind {
                    ConnectionKind::Http | ConnectionKind::HomeAssistant => {}
                    k @ (ConnectionKind::Mqtt | ConnectionKind::Websocket | ConnectionKind::Obs) => {
                        return Err(format!("{name} is a {} connection, not HTTP", k.label()));
                    }
                }
                // `authorize` adds the connection's headers and secret on the request thread: reading
                // the keychain can wait on its prompt.
                (http::join(&conn.url, url), Vec::new(), conn.insecure)
            }
        };
        headers.extend(extra.iter().cloned());
        Ok((
            HttpRequest {
                method,
                url,
                headers,
                body: body.to_vec(),
            },
            insecure,
        ))
    }

    /// Only on a request thread: it may wait for the keychain.
    fn authorize(&self, name: &str, req: &mut HttpRequest) -> Result<(), String> {
        let conn = self
            .connection(name)
            .ok_or_else(|| format!("no connection named {name:?}"))?;
        let mut h = self.auth_headers(name, &conn, true)?;
        h.append(&mut req.headers);
        req.headers = h;
        Ok(())
    }

    /// With `wait` false (the daemon's loop, plugin calls) a secret not read yet is an error
    /// instead of a wait.
    pub(crate) fn auth_headers(
        &self,
        name: &str,
        conn: &Connection,
        wait: bool,
    ) -> Result<Vec<(String, String)>, String> {
        let missing = || format!("{name} has no saved token or password");
        let secret = || self.secret_now(name, wait);
        if conn.kind == ConnectionKind::HomeAssistant {
            let mut h: Vec<(String, String)> =
                conn.headers.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            h.push((
                "Authorization".into(),
                format!("Bearer {}", secret()?.ok_or_else(missing)?),
            ));
            return Ok(h);
        }
        let secret = if conn.uses_secret() { secret()? } else { None };
        worker::headers_with(conn, secret.as_deref()).map_err(|_| missing())
    }

    fn queue_http(&self, job: HttpJob) {
        if let Err(e) = self.http_jobs.send(job) {
            warn!("http: request threads gone: {e}");
        }
    }

    fn ws_plan(&self, target: &str) -> Result<worker::SocketPlan, String> {
        if is_ws_url(target) {
            return Ok(worker::SocketPlan {
                url: target.trim().to_string(),
                headers: Vec::new(),
                insecure: false,
                login: worker::Login::None,
            });
        }
        let conn = self
            .connection(target)
            .ok_or_else(|| format!("no connection named {target:?}"))?;
        let (url, headers, login) = match conn.kind {
            ConnectionKind::Websocket => (
                conn.url.clone(),
                self.auth_headers(target, &conn, false)?,
                worker::Login::None,
            ),
            ConnectionKind::Obs => (
                conn.url.clone(),
                Vec::new(),
                worker::Login::Obs(self.secret_now(target, false)?),
            ),
            ConnectionKind::HomeAssistant => (
                ha::websocket_url(&conn.url),
                Vec::new(),
                worker::Login::Ha(self.secret_now(target, false)?.ok_or("no saved access token")?),
            ),
            k @ (ConnectionKind::Http | ConnectionKind::Mqtt) => {
                return Err(format!("{target} is a {} connection, not WebSocket", k.label()));
            }
        };
        Ok(worker::SocketPlan {
            url,
            headers,
            insecure: conn.insecure,
            login,
        })
    }

    pub(crate) fn set_status(&self, name: &str, s: Status) {
        let mut state = self.lock();
        if !state.connections.contains_key(name) {
            return;
        }
        // Logged when the state changes, not on every request of a polled HTTP watch.
        let before = state.status.get(name).map(std::mem::discriminant);
        if before != Some(std::mem::discriminant(&s)) {
            match &s {
                Status::Connected(d) => info!("connection {name}: connected ({d})"),
                Status::Failed(e) => debug!("connection {name}: {e}"),
                _ => {}
            }
        }
        state.status.insert(name.to_string(), s);
    }

    pub(crate) fn disconnected(&self, name: &str, why: &str) {
        self.set_status(name, Status::Failed(why.to_string()));
        let mut state = self.lock();
        let changed = state.watches.clear(|w| w.connection == name);
        if state.note_watches(changed) {
            drop(state);
            self.notify();
        }
    }

    pub(crate) fn done(&self, ticket: u64, r: Result<(), String>) {
        if let Err(e) = &r {
            warn!("action failed: {e}");
        }
        self.lock().events.done.push((ticket, r));
        self.notify();
    }

    pub(crate) fn watches_on(&self, name: &str) -> Vec<Watch> {
        self.lock().watches.on(name).cloned().collect()
    }

    pub(crate) fn update_watches(&self, name: &str, f: impl Fn(&Watch) -> Option<String>) {
        let mut state = self.lock();
        let changed = state.watches.update(name, f);
        if state.note_watches(changed) {
            drop(state);
            self.notify();
        }
    }

    /// Each wanted filter, and whether it is new to one of its receivers since the last call. The
    /// broker sends retained messages only in answer to a subscribe, so a new receiver needs one
    /// even on a filter that is already subscribed.
    pub(crate) fn mqtt_filters(&self, name: &str) -> BTreeMap<String, bool> {
        let mut state = self.lock();
        let mut filters = BTreeMap::new();
        let mut add = |filter: &str, new: bool| {
            if value::valid_filter(filter) {
                *filters.entry(filter.to_string()).or_default() |= new;
            }
        };
        state.watches.sources(name, &mut add);
        for ((c, f), asked) in state.owners.values_mut().flat_map(|b| b.subs.iter_mut()) {
            if c == name {
                add(f, !std::mem::replace(asked, true));
            }
        }
        filters
    }

    /// A new session: the broker sends every retained message again.
    pub(crate) fn mqtt_connected(&self, name: &str) {
        let mut state = self.lock();
        state.watches.forget_heard(name);
        for b in state.owners.values_mut() {
            b.heard.retain(|(c, _)| c != name);
        }
    }

    /// A subscribe for one receiver repeats retained messages to all: those that already heard the
    /// topic skip them, since what they have is as new or newer.
    pub(crate) fn mqtt_message(&self, name: &str, topic: &str, payload: &[u8], retained: bool) {
        let text = String::from_utf8_lossy(payload);
        let mut state = self.lock();
        let changed = state.watches.message(name, topic, &text, retained);
        let mut notify = state.note_watches(changed);
        let mut woken = Vec::new();
        for (owner, b) in state.owners.iter_mut() {
            if b.subs
                .keys()
                .any(|(c, f)| c == name && value::topic_matches(f, topic))
            {
                let first = b.heard.insert((name.to_string(), topic.to_string()));
                if retained && !first {
                    continue;
                }
                if b.mqtt.len() >= limits::QUEUE {
                    b.mqtt.pop_front();
                }
                b.mqtt.push_back(MqttMessage {
                    connection: name.to_string(),
                    topic: topic.to_string(),
                    payload: payload.to_vec(),
                    retained,
                });
                woken.push(*owner);
            }
        }
        notify |= !woken.is_empty();
        state.events.owners.extend(woken);
        drop(state);
        if notify {
            self.notify();
        }
    }

    /// False when the plugin has closed or released the socket.
    pub(crate) fn socket_event(&self, owner: Owner, id: u32, ev: WsEvent) -> bool {
        let mut state = self.lock();
        let Some(s) = state.owners.get_mut(&owner).and_then(|b| b.sockets.get_mut(&id)) else {
            return false;
        };
        if s.events.len() >= limits::QUEUE && matches!(ev, WsEvent::Text(_)) {
            s.events.pop_front();
        }
        s.events.push_back(ev);
        state.events.owners.insert(owner);
        drop(state);
        self.notify();
        true
    }
}

fn http_thread(weak: Weak<Inner>, rx: Receiver<HttpJob>) {
    while let Ok(job) = rx.recv() {
        let Some(inner) = weak.upgrade() else { return };
        let mut job = job;
        let r = match &job.connection {
            Some(name) => inner.authorize(name, &mut job.req),
            None => Ok(()),
        }
        .and_then(|()| inner.http.send(&job.req, job.insecure));
        if let Some(name) = &job.connection {
            inner.set_status(
                name,
                match &r {
                    Ok(resp) => Status::Connected(format!("HTTP {}", resp.status)),
                    Err(e) => Status::Failed(e.clone()),
                },
            );
        }
        match job.reply {
            Reply::Action(ticket) => inner.done(
                ticket,
                match r {
                    Ok(resp) if resp.ok() => Ok(()),
                    Ok(resp) => Err(format!(
                        "{} {}: HTTP {}",
                        job.req.method, job.req.url, resp.status
                    )),
                    Err(e) => Err(format!("{} {}: {e}", job.req.method, job.req.url)),
                },
            ),
            Reply::Owner(owner, id) => {
                let mut state = inner.lock();
                if let Some(slot) = state.owners.get_mut(&owner).and_then(|b| b.http.get_mut(&id)) {
                    *slot = Some(r);
                    state.events.owners.insert(owner);
                    drop(state);
                    inner.notify();
                }
            }
            Reply::Watch(poll) => {
                let value = match &r {
                    Ok(resp) if resp.ok() => value::extract(&resp.text(), &poll.watch.pointer),
                    _ => None,
                };
                let mut state = inner.lock();
                let changed = state.watches.polled(&poll, value, Instant::now());
                let changed = state.note_watches(changed);
                drop(state);
                inner.wake_poller();
                if changed {
                    inner.notify();
                }
            }
            Reply::Wait(tx) => {
                let _ = tx.send(r);
            }
        }
    }
}

fn poll_thread(weak: Weak<Inner>, wake: Receiver<()>) {
    loop {
        let Some(inner) = weak.upgrade() else { return };
        let now = Instant::now();
        let due = inner.lock().watches.due(now);
        for poll in due {
            let w = &poll.watch;
            match inner.http_request(Some(&w.connection), "GET", &w.source, &[], &[]) {
                Ok((req, insecure)) => inner.queue_http(HttpJob {
                    connection: Some(w.connection.clone()),
                    req,
                    insecure,
                    reply: Reply::Watch(poll),
                }),
                Err(e) => {
                    debug!("watch {}: {e}", w.connection);
                    inner.lock().watches.postpone(&poll, now);
                }
            }
        }
        let next = inner.lock().watches.next_due();
        // Not held while asleep, so the hub can go.
        drop(inner);
        let woken = match next {
            Some(t) => wake.recv_deadline(t),
            None => wake.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        if woken == Err(RecvTimeoutError::Disconnected) {
            return;
        }
    }
}

pub(crate) fn http_once(inner: &Inner, req: HttpRequest, insecure: bool) -> Result<HttpResponse, String> {
    let (tx, rx) = crossbeam_channel::bounded(1);
    inner.queue_http(HttpJob {
        connection: None,
        req,
        insecure,
        reply: Reply::Wait(tx),
    });
    rx.recv_timeout(http::TIMEOUT + Duration::from_secs(2))
        .map_err(|_| "no answer within 10 seconds".to_string())?
}

#[cfg(test)]
mod tests {
    use opennexus_core::{HttpMethod, MediaKey, ObsCommand};

    use super::*;

    #[test]
    fn every_action_is_routed_to_its_own_kind_of_connection() {
        let c = || "c".to_string();
        let routes = [
            (
                Action::Http {
                    connection: None,
                    url: c(),
                    method: HttpMethod::Get,
                    headers: Default::default(),
                    body: String::new(),
                },
                Some(ConnectionKind::Http),
            ),
            (
                Action::Mqtt {
                    connection: c(),
                    topic: c(),
                    payload: String::new(),
                    retain: false,
                },
                Some(ConnectionKind::Mqtt),
            ),
            (
                Action::Websocket {
                    connection: c(),
                    message: c(),
                },
                Some(ConnectionKind::Websocket),
            ),
            (
                Action::Obs {
                    connection: c(),
                    command: ObsCommand::ToggleStream,
                    target: String::new(),
                },
                Some(ConnectionKind::Obs),
            ),
            (
                Action::HomeAssistant {
                    connection: c(),
                    service: c(),
                    entity: String::new(),
                    data: String::new(),
                },
                Some(ConnectionKind::HomeAssistant),
            ),
            (
                Action::Screen {
                    target: None,
                    direction: None,
                },
                None,
            ),
            (
                Action::Profile {
                    target: None,
                    direction: None,
                },
                None,
            ),
            (Action::Url { url: c() }, None),
            (
                Action::Launch {
                    command: c(),
                    args: Vec::new(),
                },
                None,
            ),
            (Action::Brightness { value: 1 }, None),
            (Action::Keys { keys: c() }, None),
            (Action::Media { key: MediaKey::Mute }, None),
        ];
        for (action, kind) in routes {
            assert_eq!(connection_kind(&action), kind, "{action:?}");
        }
    }

    #[test]
    fn only_http_has_no_session() {
        assert!(!has_session(ConnectionKind::Http));
        assert!(has_session(ConnectionKind::Mqtt));
        assert!(has_session(ConnectionKind::Websocket));
        assert!(has_session(ConnectionKind::Obs));
        assert!(has_session(ConnectionKind::HomeAssistant));
    }
}
