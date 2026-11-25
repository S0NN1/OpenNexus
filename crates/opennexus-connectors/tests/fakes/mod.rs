#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tungstenite::{Message, WebSocket};

pub fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(
            t.elapsed() < Duration::from_secs(8),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn listen() -> (TcpListener, u16) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    (l, port)
}

#[derive(Debug, Clone)]
pub struct SeenRequest {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl SeenRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

pub struct HttpServer {
    pub port: u16,
    pub seen: Arc<Mutex<Vec<SeenRequest>>>,
}

impl HttpServer {
    pub fn start(respond: impl Fn(&SeenRequest) -> (u16, String) + Send + Sync + 'static) -> Self {
        let (l, port) = listen();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s2 = seen.clone();
        let respond = Arc::new(respond);
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let (seen, respond) = (s2.clone(), respond.clone());
                std::thread::spawn(move || {
                    let _ = serve_http(c, &seen, &*respond);
                });
            }
        });
        Self { port, seen }
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn requests(&self) -> Vec<SeenRequest> {
        self.seen.lock().unwrap().clone()
    }
}

fn serve_http(
    c: TcpStream,
    seen: &Mutex<Vec<SeenRequest>>,
    respond: &(dyn Fn(&SeenRequest) -> (u16, String) + Send + Sync),
) -> std::io::Result<()> {
    let mut r = BufReader::new(c.try_clone()?);
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let mut parts = line.split_whitespace();
        let method = parts.next().unwrap_or_default().to_string();
        let path = parts.next().unwrap_or_default().to_string();
        let mut headers = Vec::new();
        let mut len = 0usize;
        loop {
            let mut h = String::new();
            r.read_line(&mut h)?;
            let h = h.trim_end();
            if h.is_empty() {
                break;
            }
            if let Some((k, v)) = h.split_once(':') {
                if k.eq_ignore_ascii_case("content-length") {
                    len = v.trim().parse().unwrap_or(0);
                }
                headers.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
        let mut body = vec![0; len];
        r.read_exact(&mut body)?;
        let req = SeenRequest {
            method,
            path,
            headers,
            body: String::from_utf8_lossy(&body).into_owned(),
        };
        let (status, out) = respond(&req);
        seen.lock().unwrap().push(req);
        let mut w = c.try_clone()?;
        write!(
            w,
            "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n{out}",
            out.len()
        )?;
        w.flush()?;
    }
}

pub struct WsServer {
    pub port: u16,
    pub accepted: Arc<Mutex<usize>>,
    pub kick: Arc<AtomicBool>,
}

impl WsServer {
    pub fn start(session: impl Fn(&mut WebSocket<TcpStream>, &AtomicBool) + Send + Sync + 'static) -> Self {
        let (l, port) = listen();
        let accepted = Arc::new(Mutex::new(0));
        let kick = Arc::new(AtomicBool::new(false));
        let (a2, k2) = (accepted.clone(), kick.clone());
        let session = Arc::new(session);
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let (a, k, session) = (a2.clone(), k2.clone(), session.clone());
                std::thread::spawn(move || {
                    let _ = c.set_read_timeout(Some(Duration::from_millis(50)));
                    let Ok(mut ws) = tungstenite::accept(c) else {
                        return;
                    };
                    *a.lock().unwrap() += 1;
                    session(&mut ws, &k);
                });
            }
        });
        Self { port, accepted, kick }
    }

    pub fn url(&self) -> String {
        format!("ws://127.0.0.1:{}", self.port)
    }
}

/// Next text message, or None on timeout; Err when the client left.
pub fn read_text(ws: &mut WebSocket<TcpStream>) -> Result<Option<String>, ()> {
    match ws.read() {
        Ok(Message::Text(t)) => Ok(Some(t.to_string())),
        Ok(Message::Close(_)) => Err(()),
        Ok(_) => Ok(None),
        Err(tungstenite::Error::Io(e))
            if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            Ok(None)
        }
        Err(_) => Err(()),
    }
}

pub fn send(ws: &mut WebSocket<TcpStream>, v: &Value) {
    let _ = ws.send(Message::text(v.to_string()));
}

pub fn echo_server() -> WsServer {
    WsServer::start(|ws, kick| {
        loop {
            if kick.load(Ordering::Relaxed) {
                let _ = ws.close(None);
                let _ = ws.flush();
                return;
            }
            match read_text(ws) {
                Ok(Some(t)) => {
                    let _ = ws.send(Message::text(format!("echo:{t}")));
                }
                Ok(None) => {}
                Err(()) => return,
            }
        }
    })
}

pub struct FakeObs {
    pub server: WsServer,
    pub requests: Arc<Mutex<Vec<Value>>>,
    pub events: Arc<Mutex<Vec<Value>>>,
}

impl FakeObs {
    pub fn start(password: &'static str) -> Self {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let events: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
        let (r2, e2) = (requests.clone(), events.clone());
        let server = WsServer::start(move |ws, kick| {
            let (salt, challenge) = ("c2FsdA==", "Y2hhbGxlbmdl");
            send(
                ws,
                &json!({"op": 0, "d": {"obsWebSocketVersion": "5.5.2", "rpcVersion": 1,
                    "authentication": {"salt": salt, "challenge": challenge}}}),
            );
            let want = obs_auth(password, salt, challenge);
            let mut identified = false;
            let mut scene = "Intro".to_string();
            let mut muted = false;
            let mut sent_events = 0;
            loop {
                if kick.load(Ordering::Relaxed) {
                    return;
                }
                if identified {
                    let ev = e2.lock().unwrap().clone();
                    for e in &ev[sent_events..] {
                        send(ws, e);
                    }
                    sent_events = ev.len();
                }
                let msg = match read_text(ws) {
                    Ok(Some(t)) => serde_json::from_str::<Value>(&t).unwrap(),
                    Ok(None) => continue,
                    Err(()) => return,
                };
                match msg["op"].as_u64() {
                    Some(1) => {
                        if msg["d"]["authentication"] != want {
                            let _ = ws.close(Some(tungstenite::protocol::CloseFrame {
                                code: 4009.into(),
                                reason: "Authentication failed.".into(),
                            }));
                            let _ = ws.flush();
                            return;
                        }
                        identified = true;
                        send(ws, &json!({"op": 2, "d": {"negotiatedRpcVersion": 1}}));
                    }
                    Some(6) => {
                        let d = &msg["d"];
                        r2.lock().unwrap().push(d.clone());
                        let kind = d["requestType"].as_str().unwrap_or_default();
                        let mut data = json!({});
                        let mut ok = true;
                        match kind {
                            "GetStreamStatus" => data = json!({"outputActive": false}),
                            "GetRecordStatus" => data = json!({"outputActive": true}),
                            "GetCurrentProgramScene" => data = json!({"currentProgramSceneName": scene}),
                            "GetInputMute" => data = json!({"inputMuted": muted}),
                            "GetSceneList" => {
                                data = json!({"scenes": [{"sceneName": "Outro"}, {"sceneName": "Live"}, {"sceneName": "Intro"}]})
                            }
                            "GetInputList" => data = json!({"inputs": [{"inputName": "Mic"}]}),
                            "SetCurrentProgramScene" => {
                                scene = d["requestData"]["sceneName"]
                                    .as_str()
                                    .unwrap_or_default()
                                    .to_string();
                                send(
                                    ws,
                                    &json!({"op": 5, "d": {"eventType": "CurrentProgramSceneChanged", "eventData": {"sceneName": scene}}}),
                                );
                            }
                            "ToggleInputMute" => {
                                muted = !muted;
                                send(
                                    ws,
                                    &json!({"op": 5, "d": {"eventType": "InputMuteStateChanged", "eventData": {"inputName": "Mic", "inputMuted": muted}}}),
                                );
                            }
                            "ToggleStream" | "ToggleRecord" => {}
                            _ => ok = false,
                        }
                        send(
                            ws,
                            &json!({"op": 7, "d": {"requestType": kind, "requestId": d["requestId"],
                                "requestStatus": {"result": ok, "code": if ok {100} else {204}, "comment": if ok { Value::Null } else { json!("unknown request") }},
                                "responseData": data}}),
                        );
                    }
                    _ => {}
                }
            }
        });
        Self {
            server,
            requests,
            events,
        }
    }

    pub fn request_types(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .map(|d| d["requestType"].as_str().unwrap_or_default().to_string())
            .collect()
    }
}

fn obs_auth(password: &str, salt: &str, challenge: &str) -> String {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    let b64 = base64::engine::general_purpose::STANDARD;
    let secret = b64.encode(Sha256::digest(format!("{password}{salt}")));
    b64.encode(Sha256::digest(format!("{secret}{challenge}")))
}

pub struct FakeHa {
    pub server: WsServer,
    pub calls: Arc<Mutex<Vec<Value>>>,
    pub push: Arc<Mutex<Vec<Value>>>,
}

impl FakeHa {
    pub fn start(token: &'static str) -> Self {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let push: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
        let (c2, p2) = (calls.clone(), push.clone());
        let server = WsServer::start(move |ws, kick| {
            send(ws, &json!({"type": "auth_required", "ha_version": "2026.11.1"}));
            let mut authed = false;
            let mut sub_id = 0;
            let mut pushed = 0;
            let mut desk = "on".to_string();
            loop {
                if kick.load(Ordering::Relaxed) {
                    return;
                }
                if sub_id > 0 {
                    let p = p2.lock().unwrap().clone();
                    for new_state in &p[pushed..] {
                        send(
                            ws,
                            &json!({"id": sub_id, "type": "event", "event": {"event_type": "state_changed",
                            "data": {"entity_id": new_state["entity_id"], "new_state": new_state}}}),
                        );
                    }
                    pushed = p.len();
                }
                let msg = match read_text(ws) {
                    Ok(Some(t)) => serde_json::from_str::<Value>(&t).unwrap(),
                    Ok(None) => continue,
                    Err(()) => return,
                };
                let id = msg["id"].clone();
                match msg["type"].as_str().unwrap_or_default() {
                    "auth" => {
                        if msg["access_token"] == token {
                            authed = true;
                            send(ws, &json!({"type": "auth_ok", "ha_version": "2026.11.1"}));
                        } else {
                            send(
                                ws,
                                &json!({"type": "auth_invalid", "message": "Invalid access token"}),
                            );
                            return;
                        }
                    }
                    _ if !authed => return,
                    "subscribe_events" => {
                        sub_id = id.as_u64().unwrap_or(0);
                        send(
                            ws,
                            &json!({"id": id, "type": "result", "success": true, "result": null}),
                        );
                    }
                    "get_states" => send(
                        ws,
                        &json!({"id": id, "type": "result", "success": true, "result": [
                            {"entity_id": "light.desk", "state": desk, "attributes": {"friendly_name": "Desk lamp"}},
                            {"entity_id": "sensor.temp", "state": "21.5", "attributes": {"unit_of_measurement": "°C", "friendly_name": "Temperature"}}
                        ]}),
                    ),
                    "get_services" => send(
                        ws,
                        &json!({"id": id, "type": "result", "success": true, "result": {
                            "light": {"toggle": {"name": "Toggle"}, "turn_on": {"name": "Turn on"}}}}),
                    ),
                    "call_service" => {
                        c2.lock().unwrap().push(msg.clone());
                        if msg["domain"] == "light" && msg["service"] == "toggle" {
                            desk = if desk == "on" { "off".into() } else { "on".into() };
                            send(
                                ws,
                                &json!({"id": sub_id, "type": "event", "event": {"event_type": "state_changed",
                                "data": {"entity_id": "light.desk", "new_state": {"entity_id": "light.desk", "state": desk, "attributes": {}}}}}),
                            );
                            send(
                                ws,
                                &json!({"id": id, "type": "result", "success": true, "result": {}}),
                            );
                        } else {
                            send(
                                ws,
                                &json!({"id": id, "type": "result", "success": false,
                                "error": {"code": "not_found", "message": "Service not found."}}),
                            );
                        }
                    }
                    _ => {}
                }
            }
        });
        Self { server, calls, push }
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.server.port)
    }
}

pub struct FakeBroker {
    pub port: u16,
    /// Messages clients published: (topic, payload, retain).
    pub published: Arc<Mutex<Vec<(String, String, bool)>>>,
    pub subscribed: Arc<Mutex<Vec<String>>>,
    clients: Clients,
    retained: Retained,
}

/// Each client's socket and the filters it subscribed to.
type Clients = Arc<Mutex<Vec<(Arc<Mutex<TcpStream>>, Arc<Mutex<Vec<String>>>)>>>;
type Retained = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

fn write_packet(s: &Mutex<TcpStream>, p: rumqttc::Packet) {
    let mut buf = bytes::BytesMut::new();
    p.write(&mut buf, 1 << 20).unwrap();
    let _ = s.lock().unwrap().write_all(&buf);
}

impl FakeBroker {
    pub fn start(login: Option<(&'static str, &'static str)>) -> Self {
        use rumqttc::{ConnAck, ConnectReturnCode, Packet, Publish, QoS, SubAck, SubscribeReasonCode};
        let (l, port) = listen();
        let published = Arc::new(Mutex::new(Vec::new()));
        let subscribed = Arc::new(Mutex::new(Vec::new()));
        let clients: Clients = Arc::default();
        let retained: Retained = Arc::default();
        let (p2, s2, c2, r2) = (
            published.clone(),
            subscribed.clone(),
            clients.clone(),
            retained.clone(),
        );
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let (published, subscribed, clients, retained) =
                    (p2.clone(), s2.clone(), c2.clone(), r2.clone());
                std::thread::spawn(move || {
                    let mut reader = c.try_clone().unwrap();
                    let out = Arc::new(Mutex::new(c));
                    let filters: Arc<Mutex<Vec<String>>> = Arc::default();
                    let mut buf = bytes::BytesMut::new();
                    let mut chunk = [0u8; 4096];
                    loop {
                        let packet = match Packet::read(&mut buf, 1 << 20) {
                            Ok(p) => p,
                            Err(rumqttc::Error::InsufficientBytes(_)) => {
                                match reader.read(&mut chunk) {
                                    Ok(0) | Err(_) => return,
                                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                                }
                                continue;
                            }
                            Err(_) => return,
                        };
                        match packet {
                            Packet::Connect(c) => {
                                let ok = match (login, &c.login) {
                                    (None, _) => true,
                                    (Some((u, p)), Some(l)) => l.username == u && l.password == p,
                                    (Some(_), None) => false,
                                };
                                let code = if ok {
                                    ConnectReturnCode::Success
                                } else {
                                    ConnectReturnCode::BadUserNamePassword
                                };
                                write_packet(&out, Packet::ConnAck(ConnAck::new(code, false)));
                                if !ok {
                                    return;
                                }
                                clients.lock().unwrap().push((out.clone(), filters.clone()));
                            }
                            Packet::Subscribe(s) => {
                                let codes = s
                                    .filters
                                    .iter()
                                    .map(|_| SubscribeReasonCode::Success(QoS::AtMostOnce))
                                    .collect();
                                write_packet(&out, Packet::SubAck(SubAck::new(s.pkid, codes)));
                                for f in &s.filters {
                                    subscribed.lock().unwrap().push(f.path.clone());
                                    filters.lock().unwrap().push(f.path.clone());
                                    for (t, p) in retained.lock().unwrap().iter() {
                                        if opennexus_connectors::value::topic_matches(&f.path, t) {
                                            let mut m = Publish::new(t.clone(), QoS::AtMostOnce, p.clone());
                                            m.retain = true;
                                            write_packet(&out, Packet::Publish(m));
                                        }
                                    }
                                }
                            }
                            Packet::Publish(p) => {
                                published.lock().unwrap().push((
                                    p.topic.clone(),
                                    String::from_utf8_lossy(&p.payload).into_owned(),
                                    p.retain,
                                ));
                                if p.retain {
                                    let mut r = retained.lock().unwrap();
                                    r.retain(|(t, _)| *t != p.topic);
                                    r.push((p.topic.clone(), p.payload.to_vec()));
                                }
                                let p = Publish::new(p.topic.clone(), QoS::AtMostOnce, p.payload.to_vec());
                                for (o, fs) in clients.lock().unwrap().iter() {
                                    if fs
                                        .lock()
                                        .unwrap()
                                        .iter()
                                        .any(|f| opennexus_connectors::value::topic_matches(f, &p.topic))
                                    {
                                        write_packet(o, Packet::Publish(p.clone()));
                                    }
                                }
                            }
                            Packet::PingReq => write_packet(&out, Packet::PingResp),
                            Packet::Disconnect => return,
                            _ => {}
                        }
                    }
                });
            }
        });
        Self {
            port,
            published,
            subscribed,
            clients,
            retained,
        }
    }

    pub fn url(&self) -> String {
        format!("mqtt://127.0.0.1:{}", self.port)
    }

    /// Always retained, so late subscribers get it too.
    pub fn publish(&self, topic: &str, payload: &str) {
        use rumqttc::{Packet, Publish, QoS};
        {
            let mut r = self.retained.lock().unwrap();
            r.retain(|(t, _)| t != topic);
            r.push((topic.to_string(), payload.as_bytes().to_vec()));
        }
        let p = Publish::new(topic, QoS::AtMostOnce, payload.as_bytes().to_vec());
        for (o, fs) in self.clients.lock().unwrap().iter() {
            if fs
                .lock()
                .unwrap()
                .iter()
                .any(|f| opennexus_connectors::value::topic_matches(f, topic))
            {
                write_packet(o, Packet::Publish(p.clone()));
            }
        }
    }
}
