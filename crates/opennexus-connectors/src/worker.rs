use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, TryRecvError, unbounded};
use opennexus_core::{Action, Auth, Connection, ConnectionKind, Watch};

use crate::ws::Ws;
use crate::{Browse, CONNECT_TIMEOUT, Cmd, Inner, Item, Owner, SocketCmd, Status, WorkerHandle, WsEvent};

const MAX_BACKOFF: Duration = Duration::from_secs(60);
/// How long a session waits for a message before checking its commands.
pub(crate) const TICK: Duration = Duration::from_millis(50);

pub(crate) fn spawn(inner: &Arc<Inner>, name: String, conn: Connection) -> WorkerHandle {
    let (tx, rx) = unbounded();
    let stop = Arc::new(AtomicBool::new(false));
    let weak = Arc::downgrade(inner);
    let (s, c) = (stop.clone(), conn.clone());
    std::thread::Builder::new()
        .name(format!("conn-{name}"))
        .spawn(move || drive(weak, name, c, rx, s))
        .expect("spawn connection thread");
    WorkerHandle { tx, stop, conn }
}

pub(crate) struct Ctx<'a> {
    weak: &'a Weak<Inner>,
    pub name: &'a str,
    pub conn: &'a Connection,
    pub rx: &'a Receiver<Cmd>,
    stop: &'a AtomicBool,
}

impl Ctx<'_> {
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || self.weak.strong_count() == 0
    }

    pub fn connected(&self, detail: impl Into<String>) {
        if let Some(i) = self.weak.upgrade() {
            i.set_status(self.name, Status::Connected(detail.into()));
        }
    }

    pub fn done(&self, ticket: u64, r: Result<(), String>) {
        if let Some(i) = self.weak.upgrade() {
            i.done(ticket, r);
        }
    }

    pub fn watches(&self) -> Vec<Watch> {
        self.weak
            .upgrade()
            .map(|i| i.watches_on(self.name))
            .unwrap_or_default()
    }

    pub fn update_watches(&self, f: impl Fn(&Watch) -> Option<String>) {
        if let Some(i) = self.weak.upgrade() {
            i.update_watches(self.name, f);
        }
    }

    pub fn inner(&self) -> Option<Arc<Inner>> {
        self.weak.upgrade()
    }
}

pub(crate) struct Ended {
    pub was_connected: bool,
    pub why: String,
}

impl Ended {
    pub fn failed(why: impl Into<String>) -> Self {
        Self {
            was_connected: false,
            why: why.into(),
        }
    }
}

pub(crate) type BrowseReply = Sender<Result<Vec<Item>, String>>;

pub(crate) enum Ran {
    Done(Result<(), String>),
    /// Sent: the adapter keeps the ticket until the server answers.
    Waiting,
    Broken(String),
}

/// One kind of connection inside the shared loop ([`serve`]). An `Err` from any method means the
/// connection is gone and ends the session.
pub(crate) trait Adapter: Sized {
    /// The second value is what the server said about itself, or None while the login is still
    /// under way ([`Adapter::poll`] then reports it).
    fn connect(ctx: &Ctx, secret: Option<String>) -> Result<(Self, Option<String>), String>;

    fn start(&mut self, ctx: &Ctx) -> Result<(), String> {
        self.resync(ctx)
    }

    fn run(&mut self, ctx: &Ctx, ticket: u64, action: Action) -> Ran;

    fn browse(&mut self, what: Browse, reply: BrowseReply) -> Result<(), String>;

    /// Only called once logged in.
    fn resync(&mut self, ctx: &Ctx) -> Result<(), String>;

    /// Only MQTT has somewhere to put one. Only called once logged in.
    fn publish(&mut self, _ctx: &Ctx, _topic: &str, _payload: Vec<u8>, _retain: bool) {}

    /// Waits briefly for one message. `Some` when it finished the login, with what the server said
    /// about itself.
    fn poll(&mut self, ctx: &Ctx) -> Result<Option<String>, String>;

    /// The connection broke: answer every action and list still waiting. Not called on a stop.
    fn lost(&mut self, _ctx: &Ctx, _why: &str) {}

    fn close(&mut self);
}

fn session<A: Adapter>(ctx: &Ctx, secret: Option<String>) -> Ended {
    match A::connect(ctx, secret) {
        Ok((adapter, detail)) => serve(ctx, adapter, detail),
        Err(e) => Ended::failed(e),
    }
}

fn serve<A: Adapter>(ctx: &Ctx, mut adapter: A, detail: Option<String>) -> Ended {
    let mut connected = false;
    let mut login = detail;
    let why = 'session: loop {
        if let Some(detail) = login.take() {
            connected = true;
            ctx.connected(detail);
            if let Err(e) = adapter.start(ctx) {
                adapter.lost(ctx, &e);
                break e;
            }
        }
        if ctx.stopped() {
            adapter.close();
            break "stopped".into();
        }
        loop {
            let r = match ctx.rx.try_recv() {
                Ok(Cmd::Stop) | Err(TryRecvError::Disconnected) => {
                    adapter.close();
                    break 'session "stopped".into();
                }
                Ok(Cmd::Run(t, _)) if !connected => {
                    ctx.done(t, Err(format!("{} is still connecting", ctx.name)));
                    Ok(())
                }
                Ok(Cmd::Run(t, action)) => match adapter.run(ctx, t, action) {
                    Ran::Done(r) => {
                        ctx.done(t, r);
                        Ok(())
                    }
                    Ran::Waiting => Ok(()),
                    Ran::Broken(e) => {
                        ctx.done(t, Err(e.clone()));
                        Err(e)
                    }
                },
                Ok(Cmd::Browse(what, reply)) => adapter.browse(what, reply),
                // `start` catches up on the watches after the login. A publish is dropped;
                // `Hub::mqtt_publish` already refuses one while not connected.
                Ok(Cmd::Resync | Cmd::Publish { .. }) if !connected => Ok(()),
                Ok(Cmd::Resync) => adapter.resync(ctx),
                Ok(Cmd::Publish {
                    topic,
                    payload,
                    retain,
                }) => {
                    adapter.publish(ctx, &topic, payload, retain);
                    Ok(())
                }
                Err(TryRecvError::Empty) => break,
            };
            if let Err(e) = r {
                adapter.lost(ctx, &e);
                break 'session e;
            }
        }
        match adapter.poll(ctx) {
            Ok(detail) => login = detail,
            Err(e) => {
                adapter.lost(ctx, &e);
                break e;
            }
        }
    };
    Ended {
        was_connected: connected,
        why,
    }
}

fn drive(weak: Weak<Inner>, name: String, conn: Connection, rx: Receiver<Cmd>, stop: Arc<AtomicBool>) {
    let mut backoff = Duration::from_secs(1);
    loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Some(inner) = weak.upgrade() else { return };
        inner.set_status(&name, Status::Connecting);
        let secret = if conn.uses_secret() {
            inner.secret(&name)
        } else {
            None
        };
        drop(inner);
        let ctx = Ctx {
            weak: &weak,
            name: &name,
            conn: &conn,
            rx: &rx,
            stop: &stop,
        };
        let end = match conn.kind {
            ConnectionKind::Mqtt => session::<crate::mqtt::Mqtt>(&ctx, secret),
            ConnectionKind::Websocket => session::<WebSocket>(&ctx, secret),
            ConnectionKind::Obs => session::<crate::obs::Obs>(&ctx, secret),
            ConnectionKind::HomeAssistant => session::<crate::ha::Ha>(&ctx, secret),
            ConnectionKind::Http => return,
        };
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Some(inner) = weak.upgrade() else { return };
        log::warn!(
            "connection {name}: {} (retrying in {} s)",
            end.why,
            if end.was_connected { 1 } else { backoff.as_secs() }
        );
        inner.disconnected(&name, &end.why);
        drop(inner);
        if end.was_connected {
            backoff = Duration::from_secs(1);
        }
        let until = Instant::now() + backoff;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match rx.recv_timeout(left) {
                Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(cmd) => fail(&weak, cmd, &format!("{name} is not connected: {}", end.why)),
                Err(RecvTimeoutError::Timeout) => break,
            }
        }
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}

pub(crate) fn fail(weak: &Weak<Inner>, cmd: Cmd, why: &str) {
    match cmd {
        Cmd::Run(t, _) => {
            if let Some(i) = weak.upgrade() {
                i.done(t, Err(why.to_string()));
            }
        }
        Cmd::Browse(_, tx) => {
            let _ = tx.send(Err(why.to_string()));
        }
        Cmd::Resync | Cmd::Publish { .. } | Cmd::Stop => {}
    }
}

pub(crate) fn headers_with(conn: &Connection, secret: Option<&str>) -> Result<Vec<(String, String)>, String> {
    let mut h: Vec<(String, String)> = conn.headers.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    let need = || {
        secret
            .map(str::to_string)
            .ok_or("no token or password saved".to_string())
    };
    match conn.auth {
        Auth::None => {}
        Auth::Bearer => h.push(("Authorization".into(), format!("Bearer {}", need()?))),
        Auth::Basic => h.push((
            "Authorization".into(),
            crate::http::basic(&conn.username, &need()?),
        )),
        Auth::Header => h.push((conn.auth_header.clone(), need()?)),
    }
    Ok(h)
}

struct WebSocket {
    ws: Ws,
    sent: HashSet<String>,
}

impl Adapter for WebSocket {
    fn connect(ctx: &Ctx, _: Option<String>) -> Result<(Self, Option<String>), String> {
        let inner = ctx.inner().ok_or("stopped")?;
        let headers = inner.auth_headers(ctx.name, ctx.conn, true)?;
        drop(inner);
        let ws = Ws::connect(&ctx.conn.url, &headers, ctx.conn.insecure, CONNECT_TIMEOUT)?;
        let socket = Self {
            ws,
            sent: HashSet::new(),
        };
        Ok((socket, Some("connected".into())))
    }

    fn run(&mut self, _: &Ctx, _: u64, action: Action) -> Ran {
        let Action::Websocket { message, .. } = action else {
            return Ran::Done(Err("not a WebSocket action".into()));
        };
        match self.ws.send(&message) {
            Ok(()) => Ran::Done(Ok(())),
            Err(e) => Ran::Broken(e),
        }
    }

    fn browse(&mut self, _: Browse, reply: BrowseReply) -> Result<(), String> {
        let _ = reply.send(Err("a WebSocket connection has nothing to list".into()));
        Ok(())
    }

    /// A watch's source is a message to send once connected (a subscription request).
    fn resync(&mut self, ctx: &Ctx) -> Result<(), String> {
        for w in ctx.watches() {
            if !w.source.is_empty() && self.sent.insert(w.source.clone()) {
                self.ws.send(&w.source)?;
            }
        }
        Ok(())
    }

    fn poll(&mut self, ctx: &Ctx) -> Result<Option<String>, String> {
        if let Some(text) = self.ws.recv(TICK)? {
            ctx.update_watches(|w| crate::value::extract(&text, &w.pointer));
        }
        Ok(None)
    }

    fn close(&mut self) {
        self.ws.close();
    }
}

pub(crate) enum Login {
    None,
    Obs(Option<String>),
    Ha(String),
}

pub(crate) struct SocketPlan {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub insecure: bool,
    pub login: Login,
}

fn connect_plan(p: &SocketPlan) -> Result<Ws, String> {
    match &p.login {
        Login::None => Ws::connect(&p.url, &p.headers, p.insecure, CONNECT_TIMEOUT),
        Login::Obs(pw) => crate::obs::login(&p.url, p.insecure, pw.as_deref()).map(|(ws, _)| ws),
        Login::Ha(token) => crate::ha::login(&p.url, p.insecure, token).map(|(ws, _)| ws),
    }
}

pub(crate) fn plugin_socket(
    weak: Weak<Inner>,
    owner: Owner,
    id: u32,
    plan: SocketPlan,
    rx: Receiver<SocketCmd>,
) {
    let event = |ev: WsEvent| weak.upgrade().is_some_and(|i| i.socket_event(owner, id, ev));
    let mut ws = match connect_plan(&plan) {
        Ok(ws) => ws,
        Err(e) => {
            event(WsEvent::Closed(e));
            return;
        }
    };
    if !event(WsEvent::Open) {
        ws.close();
        return;
    }
    loop {
        loop {
            match rx.try_recv() {
                Ok(SocketCmd::Send(t)) => {
                    if let Err(e) = ws.send(&t) {
                        event(WsEvent::Closed(e));
                        return;
                    }
                }
                Ok(SocketCmd::Close) | Err(TryRecvError::Disconnected) => {
                    ws.close();
                    return;
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        match ws.recv(TICK) {
            Ok(Some(t)) => {
                if !event(WsEvent::Text(t)) {
                    ws.close();
                    return;
                }
            }
            Ok(None) => {}
            Err(e) => {
                event(WsEvent::Closed(e));
                return;
            }
        }
    }
}

pub(crate) fn test(inner: &Inner, conn: &Connection, secret: Option<&str>) -> Result<String, String> {
    match conn.kind {
        ConnectionKind::Http => {
            let req = crate::HttpRequest {
                method: "GET".into(),
                url: conn.url.clone(),
                headers: headers_with(conn, secret)?,
                body: Vec::new(),
            };
            let resp = crate::http_once(inner, req, conn.insecure)?;
            match resp.status {
                401 | 403 => Err(format!(
                    "the server refused the credentials (HTTP {})",
                    resp.status
                )),
                s => Ok(format!("the server answered HTTP {s}")),
            }
        }
        ConnectionKind::Websocket => {
            let mut ws = Ws::connect(
                &conn.url,
                &headers_with(conn, secret)?,
                conn.insecure,
                CONNECT_TIMEOUT,
            )?;
            ws.close();
            Ok("connected".into())
        }
        ConnectionKind::Mqtt => crate::mqtt::test(conn, secret),
        ConnectionKind::Obs => {
            let (mut ws, detail) = crate::obs::login(&conn.url, conn.insecure, secret)?;
            ws.close();
            Ok(detail)
        }
        ConnectionKind::HomeAssistant => {
            let token = secret.ok_or("add the access token first")?;
            let (mut ws, detail) =
                crate::ha::login(&crate::ha::websocket_url(&conn.url), conn.insecure, token)?;
            ws.close();
            Ok(detail)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    use crossbeam_channel::{Sender, bounded};

    use super::*;
    use crate::{Browse, Hub, Item, Memory};

    type Log = Rc<RefCell<Vec<String>>>;
    type Listed = Receiver<Result<Vec<Item>, String>>;

    #[derive(Default)]
    struct Fake {
        log: Log,
        script: VecDeque<Result<Option<String>, String>>,
        waiting: Vec<u64>,
    }

    impl Fake {
        fn note(&self, what: impl Into<String>) {
            self.log.borrow_mut().push(what.into());
        }
    }

    impl Adapter for Fake {
        fn connect(_: &Ctx, _: Option<String>) -> Result<(Self, Option<String>), String> {
            Err("no server".into())
        }

        fn run(&mut self, _: &Ctx, ticket: u64, action: Action) -> Ran {
            let Action::Websocket { message, .. } = action else {
                return Ran::Done(Err("not a fake action".into()));
            };
            self.note(format!("run {message}"));
            match message.as_str() {
                "break" => Ran::Broken("broke".into()),
                "wait" => {
                    self.waiting.push(ticket);
                    Ran::Waiting
                }
                _ => Ran::Done(Ok(())),
            }
        }

        fn browse(&mut self, _: Browse, reply: Sender<Result<Vec<Item>, String>>) -> Result<(), String> {
            self.note("browse");
            let _ = reply.send(Err("nothing".into()));
            Ok(())
        }

        fn resync(&mut self, _: &Ctx) -> Result<(), String> {
            self.note("resync");
            Ok(())
        }

        fn publish(&mut self, _: &Ctx, topic: &str, _: Vec<u8>, _: bool) {
            self.note(format!("publish {topic}"));
        }

        fn poll(&mut self, _: &Ctx) -> Result<Option<String>, String> {
            self.note("poll");
            self.script.pop_front().unwrap_or_else(|| Err("gone".into()))
        }

        fn lost(&mut self, ctx: &Ctx, why: &str) {
            for t in self.waiting.drain(..) {
                ctx.done(t, Err(why.to_string()));
            }
        }

        fn close(&mut self) {
            self.note("close");
        }
    }

    fn run(ticket: u64, message: &str) -> Cmd {
        Cmd::Run(
            ticket,
            Action::Websocket {
                connection: "x".into(),
                message: message.into(),
            },
        )
    }

    fn browse() -> (Cmd, Listed) {
        let (tx, rx) = bounded(1);
        (Cmd::Browse(Browse::ObsScenes, tx), rx)
    }

    fn publish() -> Cmd {
        Cmd::Publish {
            topic: "t".into(),
            payload: Vec::new(),
            retain: false,
        }
    }

    struct Outcome {
        was_connected: bool,
        why: String,
        log: Vec<String>,
        done: Vec<(u64, Result<(), String>)>,
    }

    fn served(
        cmds: Vec<Cmd>,
        detail: Option<&str>,
        script: Vec<Result<Option<String>, String>>,
        stopped: bool,
    ) -> Outcome {
        let hub = Hub::new(Arc::new(Memory::default()), || {});
        let weak = Arc::downgrade(&hub.inner);
        let (tx, rx) = unbounded();
        for c in cmds {
            tx.send(c).unwrap();
        }
        let conn = Connection::new(ConnectionKind::Websocket, "ws://127.0.0.1:9");
        let stop = AtomicBool::new(stopped);
        let ctx = Ctx {
            weak: &weak,
            name: "x",
            conn: &conn,
            rx: &rx,
            stop: &stop,
        };
        let fake = Fake {
            log: Log::default(),
            script: script.into(),
            waiting: Vec::new(),
        };
        let log = fake.log.clone();
        let end = serve(&ctx, fake, detail.map(str::to_string));
        let log = log.borrow().clone();
        Outcome {
            was_connected: end.was_connected,
            why: end.why,
            log,
            done: hub.take_events().done,
        }
    }

    #[test]
    fn stop_closes_the_session_and_nothing_after_it_is_handled() {
        let o = served(vec![Cmd::Stop, run(1, "late")], Some("hi"), vec![], false);
        assert_eq!(o.log, ["resync", "close"]);
        assert_eq!((o.was_connected, o.why.as_str()), (true, "stopped"));
        assert_eq!(o.done, []);

        let o = served(vec![run(1, "late")], None, vec![], true);
        assert_eq!(o.log, ["close"]);
        assert_eq!((o.was_connected, o.why.as_str()), (false, "stopped"));
    }

    #[test]
    fn commands_are_handled_in_order_before_the_next_message() {
        let (list, listed) = browse();
        let cmds = vec![
            run(1, "a"),
            Cmd::Resync,
            list,
            publish(),
            run(2, "wait"),
            run(3, "b"),
        ];
        let o = served(cmds, Some("hi"), vec![Ok(None)], false);
        assert_eq!(
            o.log,
            [
                "resync",
                "run a",
                "resync",
                "browse",
                "publish t",
                "run wait",
                "run b",
                "poll",
                "poll"
            ]
        );
        assert_eq!(o.done, [(1, Ok(())), (3, Ok(())), (2, Err("gone".into()))]);
        assert_eq!(listed.try_recv().unwrap(), Err("nothing".into()));
        assert_eq!((o.was_connected, o.why.as_str()), (true, "gone"));
    }

    #[test]
    fn a_wrong_kind_action_gets_an_error_and_the_session_goes_on() {
        let wrong = Cmd::Run(
            1,
            Action::Mqtt {
                connection: "x".into(),
                topic: "t".into(),
                payload: String::new(),
                retain: false,
            },
        );
        let o = served(vec![wrong, run(2, "a")], Some("hi"), vec![], false);
        assert_eq!(o.done, [(1, Err("not a fake action".into())), (2, Ok(()))]);
    }

    #[test]
    fn a_run_that_breaks_the_connection_answers_its_ticket_and_drops_the_session() {
        let o = served(vec![run(1, "break"), run(2, "late")], Some("hi"), vec![], false);
        assert_eq!(o.done, [(1, Err("broke".into()))]);
        assert_eq!(o.log, ["resync", "run break"]);
        assert_eq!((o.was_connected, o.why.as_str()), (true, "broke"));
    }

    #[test]
    fn a_broken_connection_answers_what_was_still_waiting() {
        let cmds = vec![run(1, "wait"), run(2, "break")];
        let o = served(cmds, Some("hi"), vec![], false);
        assert_eq!(o.done, [(2, Err("broke".into())), (1, Err("broke".into()))]);
    }

    #[test]
    fn while_still_connecting_actions_are_refused_and_lists_still_answered() {
        let (list, listed) = browse();
        let cmds = vec![run(1, "early"), Cmd::Resync, publish(), list];
        let o = served(cmds, None, vec![Ok(Some("hi".into()))], false);
        assert_eq!(o.done, [(1, Err("x is still connecting".into()))]);
        assert_eq!(listed.try_recv().unwrap(), Err("nothing".into()));
        assert_eq!(o.log, ["browse", "poll", "resync", "poll"]);
        assert!(o.was_connected);

        let o = served(vec![], None, vec![Err("refused".into())], false);
        assert_eq!((o.was_connected, o.why.as_str()), (false, "refused"));
    }
}
