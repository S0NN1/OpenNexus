//! Talks to `opennexusd` on its own thread, so the UI never blocks on the socket.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use opennexus_ipc::{Client, Request, Response, Status};

pub fn exe() -> Option<std::path::PathBuf> {
    let p = std::env::current_exe()
        .ok()?
        .parent()?
        .join(format!("opennexusd{}", std::env::consts::EXE_SUFFIX));
    p.is_file().then_some(p)
}

/// In an AppImage the binaries' mount goes away with this process, so run the AppImage itself
/// with `--daemon`, which holds the mount (see `run_daemon` in `main`).
pub fn command() -> Option<std::process::Command> {
    if let Some(image) = std::env::var_os("APPIMAGE") {
        let mut cmd = std::process::Command::new(image);
        cmd.arg("--daemon");
        return Some(cmd);
    }
    exe().map(std::process::Command::new)
}

/// Passes `config` on, so a studio opened with `--config` drives the strip from that folder.
pub fn start(config: &std::path::Path) -> Result<(), String> {
    let mut cmd = command().ok_or("opennexusd was not found next to the studio")?;
    cmd.arg("--config").arg(config);
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Default)]
pub struct DaemonState {
    pub status: Option<Status>,
    /// Set when the daemon is unreachable or a command failed.
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Daemon {
    tx: Sender<Request>,
    state: Arc<Mutex<DaemonState>>,
}

impl Daemon {
    pub fn spawn(repaint: impl Fn() + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let state = Arc::new(Mutex::new(DaemonState::default()));
        let st = state.clone();
        std::thread::Builder::new()
            .name("daemon-ipc".into())
            .spawn(move || worker(rx, st, repaint))
            .expect("spawn ipc thread");
        Self { tx, state }
    }

    pub fn state(&self) -> DaemonState {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Fire-and-forget command; failures show up in `state().error`.
    pub fn send(&self, req: Request) {
        let _ = self.tx.send(req);
    }
}

fn worker(rx: Receiver<Request>, state: Arc<Mutex<DaemonState>>, repaint: impl Fn()) {
    let mut client: Option<Client> = None;
    let mut next_poll = Instant::now();
    loop {
        let wait = next_poll.saturating_duration_since(Instant::now());
        let req = match rx.recv_timeout(wait) {
            Ok(r) => r,
            Err(RecvTimeoutError::Timeout) => {
                next_poll = Instant::now() + Duration::from_secs(1);
                Request::Status
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if client.is_none() {
            client = Client::connect().ok();
        }
        let result = match client.as_mut() {
            Some(c) => c.request(&req).map_err(|e| e.to_string()),
            None => Err("opennexusd is not running".to_string()),
        };
        let mut s = state.lock().unwrap();
        let before = (s.status.clone(), s.error.clone());
        match result {
            Ok(Response::Status(st)) => {
                s.status = Some(st);
                s.error = None;
            }
            Ok(Response::Ok | Response::Message { .. } | Response::Items { .. }) => s.error = None,
            Ok(Response::Error { message }) => s.error = Some(message),
            Err(e) => {
                client = None;
                s.status = None;
                s.error = Some(e);
            }
        }
        let changed = before != (s.status.clone(), s.error.clone());
        drop(s);
        if changed {
            repaint();
        }
    }
}
