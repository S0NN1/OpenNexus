mod fakes;

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use fakes::*;
use opennexus_connectors::{Browse, Hub, Memory, Status};
use opennexus_core::{Action, Connection, ConnectionKind, ObsCommand};
use serde_json::{Value, json};
use tungstenite::Message;

fn hub(secrets: &[(&str, &str)], name: &str, conn: Connection) -> Hub {
    let h = Hub::new(Arc::new(Memory::with(secrets)), || {});
    h.configure(&BTreeMap::from([(name.to_string(), conn)]));
    h
}

fn outcome(h: &Hub, t: u64) -> Result<(), String> {
    let mut done = Vec::new();
    wait_for("the action to finish", || {
        done.extend(h.take_events().done);
        done.iter().any(|(x, _)| *x == t)
    });
    done.into_iter().find(|(x, _)| *x == t).unwrap().1
}

fn connected(h: &Hub, name: &str) -> bool {
    matches!(h.statuses().get(name), Some(Status::Connected(_)))
}

#[test]
fn an_mqtt_action_while_still_connecting_is_answered_at_once() {
    // The port accepts (in the backlog) and never answers: the login stays open.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("mqtt://127.0.0.1:{}", silent.local_addr().unwrap().port());
    let h = hub(&[], "home", Connection::new(ConnectionKind::Mqtt, url));
    let t = h.run(&Action::Mqtt {
        connection: "home".into(),
        topic: "a".into(),
        payload: String::new(),
        retain: false,
    });
    assert_eq!(outcome(&h, t), Err("home is still connecting".into()));
    assert_eq!(h.statuses()["home"], Status::Connecting);
    assert_eq!(
        h.mqtt_publish("home", "a", b"x", false),
        Err("home is not connected".into())
    );
}

fn next(ws: &mut tungstenite::WebSocket<std::net::TcpStream>) -> Option<Value> {
    loop {
        match read_text(ws) {
            Ok(Some(t)) => return serde_json::from_str(&t).ok(),
            Ok(None) => {}
            Err(()) => return None,
        }
    }
}

type Heard = Arc<Mutex<Vec<String>>>;

fn mute_obs(heard: &Heard) -> WsServer {
    let seen = heard.clone();
    WsServer::start(move |ws, kick| {
        send(ws, &json!({"op": 0, "d": {"obsWebSocketVersion": "5.5.2"}}));
        next(ws);
        send(ws, &json!({"op": 2, "d": {}}));
        while !kick.load(Ordering::Relaxed) {
            match read_text(ws) {
                Ok(Some(t)) => seen.lock().unwrap().push(t),
                Ok(None) => {}
                Err(()) => return,
            }
        }
    })
}

fn mute_ha(heard: &Heard) -> WsServer {
    let seen = heard.clone();
    WsServer::start(move |ws, kick| {
        send(ws, &json!({"type": "auth_required"}));
        next(ws);
        send(ws, &json!({"type": "auth_ok", "ha_version": "1"}));
        while !kick.load(Ordering::Relaxed) {
            match read_text(ws) {
                Ok(Some(t)) => seen.lock().unwrap().push(t),
                Ok(None) => {}
                Err(()) => return,
            }
        }
    })
}

fn pending_requests_are_answered(
    (server, heard, requests): (WsServer, Heard, [&str; 2]),
    h: Hub,
    name: &str,
    action: Action,
    list: Browse,
) {
    wait_for("connected", || connected(&h, name));
    let t = h.run(&action);
    let browser = h.clone();
    let listing = {
        let name = name.to_string();
        std::thread::spawn(move || browser.browse(&name, list))
    };
    wait_for("both requests", || {
        let heard = heard.lock().unwrap();
        requests.iter().all(|r| heard.iter().any(|m| m.contains(r)))
    });
    server.kick.store(true, Ordering::Relaxed);
    let why = outcome(&h, t).unwrap_err();
    assert_eq!(listing.join().unwrap(), Err(why));
}

#[test]
fn a_ping_is_answered_while_nothing_is_sent() {
    let answered = Arc::new(AtomicBool::new(false));
    let seen = answered.clone();
    let server = WsServer::start(move |ws, _| {
        let _ = ws.send(Message::Ping("still there?".into()));
        loop {
            match ws.read() {
                Ok(Message::Pong(_)) => return seen.store(true, Ordering::Relaxed),
                Err(tungstenite::Error::Io(e))
                    if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Ok(_) => {}
                Err(_) => return,
            }
        }
    });
    let _h = hub(
        &[],
        "feed",
        Connection::new(ConnectionKind::Websocket, server.url()),
    );
    wait_for("the pong", || answered.load(Ordering::Relaxed));
}

#[test]
fn obs_requests_waiting_when_the_server_goes_are_answered() {
    let heard = Heard::default();
    let server = mute_obs(&heard);
    let h = hub(&[], "obs", Connection::new(ConnectionKind::Obs, server.url()));
    let action = Action::Obs {
        connection: "obs".into(),
        command: ObsCommand::ToggleStream,
        target: String::new(),
    };
    pending_requests_are_answered(
        (server, heard, ["ToggleStream", "GetSceneList"]),
        h,
        "obs",
        action,
        Browse::ObsScenes,
    );
}

#[test]
fn home_assistant_requests_waiting_when_the_server_goes_are_answered() {
    let heard = Heard::default();
    let server = mute_ha(&heard);
    let url = format!("http://127.0.0.1:{}", server.port);
    let h = hub(
        &[("ha", "token")],
        "ha",
        Connection::new(ConnectionKind::HomeAssistant, url),
    );
    let action = Action::HomeAssistant {
        connection: "ha".into(),
        service: "light.toggle".into(),
        entity: String::new(),
        data: String::new(),
    };
    pending_requests_are_answered(
        (server, heard, ["call_service", "get_states"]),
        h,
        "ha",
        action,
        Browse::HaEntities,
    );
}
