//! Studio ↔ daemon protocol over a local socket: one JSON request per line, one JSON response per line.
//! Settings changes don't go through it: the studio writes the TOML files and the daemon hot-reloads them.

#![forbid(unsafe_code)]

use std::io::{self, BufRead, BufReader, Read, Write};

use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{ListenerOptions, Name, Stream};
use opennexus_core::{Action, Connection};
use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;

pub const SOCKET: &str = "opennexus.sock";

const MAX_REQUEST: u64 = 1 << 20;

const UNENCODABLE: &str = r#"{"type":"error","message":"internal: the reply could not be encoded"}"#;

/// A named pipe's default DACL lets other accounts read but not write, so they cannot send
/// requests.
#[cfg(windows)]
fn socket_name(name: &str) -> io::Result<Name<'static>> {
    name.to_string()
        .to_ns_name::<interprocess::local_socket::GenericNamespaced>()
}

/// A socket file in a folder only this user may enter: Linux's abstract namespace has no
/// permissions, so any account could run actions and use saved secrets.
#[cfg(unix)]
fn socket_name(name: &str) -> io::Result<Name<'static>> {
    socket_path(name)?.to_fs_name::<interprocess::local_socket::GenericFilePath>()
}

#[cfg(unix)]
fn socket_path(name: &str) -> io::Result<std::path::PathBuf> {
    opennexus_core::paths::runtime_dir()
        .map(|d| d.join(name))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home folder for the daemon's socket"))
}

#[cfg(unix)]
fn prepare_socket_dir(name: &str) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let path = socket_path(name)?;
    let dir = path
        .parent()
        .expect("socket_path joins a file name onto a folder");
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

#[cfg(windows)]
fn prepare_socket_dir(_name: &str) -> io::Result<()> {
    Ok(())
}

/// A socket file outlives a crashed daemon, so binding replaces it; refuse while a live
/// daemon still answers on it, or a second daemon would take its studio connection.
fn ensure_not_served(name: &str) -> io::Result<()> {
    if cfg!(unix) && Stream::connect(socket_name(name)?).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            "another opennexusd is already serving the studio",
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    Status,
    ShowScreen {
        profile: String,
        screen: String,
    },
    TestAction {
        action: Action,
    },
    /// Not saved: the settings file is written separately.
    Brightness {
        value: u8,
    },
    Reload,
    /// `None` removes it. Kept in the daemon's keychain; the studio never stores or reads secrets.
    SetSecret {
        connection: String,
        secret: Option<String>,
    },
    /// The connection may not be saved yet. Without `secret`, the one saved under `name` is used.
    /// Takes seconds: send it on its own [`Client`], not the status one.
    TestConnection {
        name: String,
        connection: Connection,
        secret: Option<String>,
    },
    /// `what` is `obs-scenes`, `obs-inputs`, `ha-entities` or `ha-services`. Takes seconds.
    Browse {
        connection: String,
        what: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionState {
    pub name: String,
    /// `ready`, `connecting`, `connected` or `failed`.
    pub state: String,
    /// What the server said (connected) or what went wrong (failed).
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub has_secret: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceProblem {
    InUse,
    NotFound,
    CantOpen,
    Other,
    /// A kind from a newer daemon. Without this the whole status would fail to decode.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Status {
    pub protocol: u32,
    pub version: String,
    pub device: Option<String>,
    pub device_error: Option<String>,
    /// Absent from older daemons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_problem: Option<DeviceProblem>,
    pub profile: String,
    pub screen: String,
    pub brightness: u8,
    #[serde(default)]
    pub connections: Vec<ConnectionState>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    Status(Status),
    Ok,
    Error {
        message: String,
    },
    /// A connection test passed: what answered.
    Message {
        message: String,
    },
    /// A [`Request::Browse`] list: (value, label) pairs.
    Items {
        items: Vec<(String, String)>,
    },
}

#[derive(Debug)]
pub struct Client {
    reader: BufReader<Stream>,
}

impl Client {
    pub fn connect() -> io::Result<Self> {
        Self::connect_to(SOCKET)
    }

    pub fn connect_to(name: &str) -> io::Result<Self> {
        Ok(Self {
            reader: BufReader::new(Stream::connect(socket_name(name)?)?),
        })
    }

    pub fn request(&mut self, req: &Request) -> io::Result<Response> {
        let mut line = serde_json::to_string(req).map_err(io::Error::other)?;
        line.push('\n');
        self.reader.get_mut().write_all(line.as_bytes())?;
        let mut reply = String::new();
        if self.reader.read_line(&mut reply)? == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "daemon closed the connection",
            ));
        }
        serde_json::from_str(&reply).map_err(io::Error::other)
    }
}

/// `handle` runs on each client's own thread, so a slow reply holds up only that client.
pub fn serve<F>(handle: F) -> io::Result<std::thread::JoinHandle<()>>
where
    F: Fn(Request) -> Response + Send + Sync + 'static,
{
    serve_at(SOCKET, handle)
}

pub fn serve_at<F>(name: &str, handle: F) -> io::Result<std::thread::JoinHandle<()>>
where
    F: Fn(Request) -> Response + Send + Sync + 'static,
{
    prepare_socket_dir(name)?;
    ensure_not_served(name)?;
    let listener = ListenerOptions::new()
        .name(socket_name(name)?)
        .try_overwrite(true)
        .create_sync()?;
    let handle = std::sync::Arc::new(handle);
    std::thread::Builder::new().name("ipc".into()).spawn(move || {
        for conn in listener.incoming() {
            let conn = match conn {
                Ok(c) => c,
                Err(e) => {
                    log::warn!("ipc: incoming connection failed: {e}");
                    continue;
                }
            };
            let handle = handle.clone();
            let spawned = std::thread::Builder::new()
                .name("ipc-conn".into())
                .spawn(move || serve_connection(conn, &*handle));
            if let Err(e) = spawned {
                log::warn!("ipc: no thread for a studio connection: {e}");
            }
        }
    })
}

fn serve_connection(conn: Stream, handle: &(impl Fn(Request) -> Response + ?Sized)) {
    let mut reader = BufReader::new(conn);
    let mut line = String::new();
    loop {
        line.clear();
        match (&mut reader).take(MAX_REQUEST + 1).read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(n) if n as u64 > MAX_REQUEST => {
                log::warn!("ipc: request over {MAX_REQUEST} bytes, closing the connection");
                return;
            }
            Ok(_) => {}
        }
        let resp = match serde_json::from_str::<Request>(&line) {
            Ok(req) => handle(req),
            Err(e) => Response::Error {
                message: format!("bad request: {e}"),
            },
        };
        let mut out = serde_json::to_string(&resp).unwrap_or_else(|_| UNENCODABLE.into());
        out.push('\n');
        if reader.get_mut().write_all(out.as_bytes()).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opennexus_core::MediaKey;

    #[test]
    fn wire_format_is_stable() {
        let r = Request::TestAction {
            action: Action::Media {
                key: MediaKey::PlayPause,
            },
        };
        let s = serde_json::to_string(&r).unwrap();
        assert_eq!(
            s,
            r#"{"type":"test_action","action":{"action":"media","key":"play_pause"}}"#
        );
        assert_eq!(serde_json::from_str::<Request>(&s).unwrap(), r);
        let ok = serde_json::to_string(&Response::Ok).unwrap();
        assert_eq!(ok, r#"{"type":"ok"}"#);
    }

    #[test]
    fn round_trip_over_a_real_socket() {
        let name = format!("opennexus-test-{}.sock", std::process::id());
        serve_at(&name, |req| match req {
            Request::Status => Response::Status(Status {
                profile: "Gaming".into(),
                ..Status::default()
            }),
            Request::Brightness { value } if value > 100 => Response::Error {
                message: "0..=100".into(),
            },
            _ => Response::Ok,
        })
        .unwrap();
        let mut c = Client::connect_to(&name).unwrap();
        match c.request(&Request::Status).unwrap() {
            Response::Status(s) => assert_eq!(s.profile, "Gaming"),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            c.request(&Request::Reload).unwrap(),
            Response::Ok,
            "connection is reusable"
        );
        assert!(matches!(
            c.request(&Request::Brightness { value: 200 }).unwrap(),
            Response::Error { .. }
        ));
    }

    #[test]
    fn the_device_problem_is_an_optional_field() {
        let old = r#"{"protocol":1,"version":"0.1.0","device":null,"device_error":"gone","profile":"p","screen":"s","brightness":5}"#;
        let mut status: Status = serde_json::from_str(old).unwrap();
        assert_eq!(status.device_problem, None);
        assert_eq!(
            serde_json::to_string(&status).unwrap(),
            old.replace('}', r#","connections":[]}"#)
        );

        for (problem, wire) in [
            (DeviceProblem::InUse, "in_use"),
            (DeviceProblem::NotFound, "not_found"),
            (DeviceProblem::CantOpen, "cant_open"),
            (DeviceProblem::Other, "other"),
        ] {
            status.device_problem = Some(problem);
            let s = serde_json::to_string(&status).unwrap();
            assert!(s.contains(&format!(r#""device_problem":"{wire}""#)), "{s}");
            assert_eq!(serde_json::from_str::<Status>(&s).unwrap(), status);
        }
        let newer = old.replace(r#""profile""#, r#""device_problem":"on_fire","profile""#);
        let status: Status = serde_json::from_str(&newer).unwrap();
        assert_eq!(status.device_problem, Some(DeviceProblem::Unknown));
        assert_eq!(status.device_error.as_deref(), Some("gone"));
    }

    #[test]
    fn the_encoding_fallback_is_an_error() {
        assert!(matches!(
            serde_json::from_str::<Response>(UNENCODABLE).unwrap(),
            Response::Error { .. }
        ));
    }

    #[test]
    fn oversized_requests_close_the_connection() {
        let name = format!("opennexus-test-big-{}.sock", std::process::id());
        serve_at(&name, |_| Response::Ok).unwrap();
        let mut c = Client::connect_to(&name).unwrap();
        let reload = Request::Reload;
        let mut line = " ".repeat(MAX_REQUEST as usize + 10);
        line.push_str(&serde_json::to_string(&reload).unwrap());
        line.push('\n');
        // The daemon may close before reading it all, so a write error is fine too.
        let _ = c.reader.get_mut().write_all(line.as_bytes());
        let mut reply = String::new();
        assert!(matches!(c.reader.read_line(&mut reply), Ok(0) | Err(_)));
    }

    #[cfg(unix)]
    #[test]
    fn the_socket_folder_is_private_and_not_taken_over() {
        use std::os::unix::fs::PermissionsExt;
        let name = format!("opennexus-test-own-{}.sock", std::process::id());
        serve_at(&name, |_| Response::Ok).unwrap();
        let dir = socket_path(&name).unwrap().parent().unwrap().to_path_buf();
        let mode = std::fs::metadata(dir).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        let second = serve_at(&name, |_| Response::Ok).unwrap_err();
        assert_eq!(second.kind(), io::ErrorKind::AddrInUse);
    }
}
