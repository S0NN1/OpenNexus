mod fakes;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use fakes::*;
use opennexus_connectors::{Browse, DAEMON, Hub, Memory, Status, WsEvent};
use opennexus_core::{Action, Auth, Connection, ConnectionKind, HttpMethod, ObsCommand, Watch};

fn hub(secrets: &[(&str, &str)], conns: &[(&str, Connection)]) -> Hub {
    let h = Hub::new(Arc::new(Memory::with(secrets)), || {});
    let map: BTreeMap<String, Connection> = conns.iter().map(|(n, c)| (n.to_string(), c.clone())).collect();
    h.configure(&map);
    h
}

fn watch(conn: &str, source: &str, pointer: &str) -> Watch {
    Watch {
        connection: conn.into(),
        source: source.into(),
        pointer: pointer.into(),
        interval: Some(1),
    }
}

fn outcome(h: &Hub, t: u64, done: &mut Vec<(u64, Result<(), String>)>) -> Result<(), String> {
    wait_for("the action to finish", || {
        done.extend(h.take_events().done);
        done.iter().any(|(x, _)| *x == t)
    });
    done.iter().find(|(x, _)| *x == t).unwrap().1.clone()
}

fn connected(h: &Hub, name: &str) -> bool {
    matches!(h.statuses().get(name), Some(Status::Connected(_)))
}

#[test]
fn http_actions_watches_and_plugin_requests() {
    let server = HttpServer::start(|r| match r.path.as_str() {
        "/api/weather" => (200, r#"{"main":{"temp":19.5}}"#.into()),
        "/missing" => (404, "{}".into()),
        _ => (200, "{}".into()),
    });
    let mut c = Connection::new(ConnectionKind::Http, format!("{}/api", server.url()));
    c.auth = Auth::Bearer;
    c.headers.insert("X-Client".into(), "strip".into());
    let h = hub(&[("api", "s3cret")], &[("api", c)]);
    assert_eq!(h.statuses()["api"], Status::Ready);
    let mut done = Vec::new();

    let t = h.run(&Action::Http {
        connection: Some("api".into()),
        url: "/lights/1".into(),
        method: HttpMethod::Put,
        headers: BTreeMap::from([("Content-Type".into(), "application/json".into())]),
        body: r#"{"on":true}"#.into(),
    });
    assert_eq!(outcome(&h, t, &mut done), Ok(()));
    let r = server
        .requests()
        .into_iter()
        .find(|r| r.path == "/api/lights/1")
        .unwrap();
    assert_eq!(r.method, "PUT");
    assert_eq!(r.body, r#"{"on":true}"#);
    assert_eq!(r.header("authorization"), Some("Bearer s3cret"));
    assert_eq!(r.header("x-client"), Some("strip"));
    assert!(connected(&h, "api"));

    let t = h.run(&Action::Http {
        connection: Some("api".into()),
        url: "../missing".into(),
        method: HttpMethod::Get,
        headers: BTreeMap::new(),
        body: String::new(),
    });
    let t2 = h.run(&Action::Http {
        connection: None,
        url: format!("{}/missing", server.url()),
        method: HttpMethod::Get,
        headers: BTreeMap::new(),
        body: String::new(),
    });
    let _ = outcome(&h, t, &mut done);
    assert!(outcome(&h, t2, &mut done).unwrap_err().contains("HTTP 404"));

    let w = watch("api", "/weather", "/main/temp");
    h.set_watches(DAEMON, std::slice::from_ref(&w));
    wait_for("the polled value", || h.value(&w).as_deref() == Some("19.5"));

    let id = h.http_send(7, Some("api"), "GET", "/weather", &[], &[]).unwrap();
    wait_for("the plugin's response", || {
        if let Some(r) = h.http_take(7, id) {
            let r = r.unwrap();
            assert_eq!(r.status, 200);
            assert_eq!(r.text(), r#"{"main":{"temp":19.5}}"#);
            true
        } else {
            false
        }
    });
    assert!(h.http_send(7, None, "GET", "ftp://x", &[], &[]).is_err());
    assert!(h.http_send(7, Some("nope"), "GET", "/", &[], &[]).is_err());
    let mut ok = 0;
    for _ in 0..12 {
        if h.http_send(8, Some("api"), "GET", "/weather", &[], &[]).is_ok() {
            ok += 1;
        }
    }
    assert!(ok <= 4, "{ok} requests started at once");
    h.release(8);
}

#[test]
fn a_watch_added_before_its_http_connection_is_polled() {
    let server = HttpServer::start(|_| (200, r#"{"v":"here"}"#.into()));
    let h = hub(&[], &[]);
    let w = watch("api", "/state", "/v");
    assert_eq!(h.watch(7, &w), None);
    let api = Connection::new(ConnectionKind::Http, server.url());
    h.configure(&BTreeMap::from([("api".to_string(), api)]));
    wait_for("the polled value", || h.watch(7, &w).as_deref() == Some("here"));
}

#[test]
fn an_edited_http_connection_is_polled_at_once() {
    let old = HttpServer::start(|_| (200, r#"{"v":"old"}"#.into()));
    let new = HttpServer::start(|_| (200, r#"{"v":"new"}"#.into()));
    let api = |url: String| BTreeMap::from([("api".to_string(), Connection::new(ConnectionKind::Http, url))]);
    let h = hub(&[], &[]);
    h.configure(&api(old.url()));
    let mut w = watch("api", "/state", "/v");
    w.interval = Some(3600);
    h.set_watches(DAEMON, std::slice::from_ref(&w));
    wait_for("the first value", || h.value(&w).as_deref() == Some("old"));
    h.configure(&api(new.url()));
    wait_for("the new server's value", || h.value(&w).as_deref() == Some("new"));
}

#[test]
fn mqtt_watches_publishes_and_plugin_subscriptions() {
    let broker = FakeBroker::start(Some(("strip", "pw")));
    broker.publish("home/lamp/state", "ON");
    let mut c = Connection::new(ConnectionKind::Mqtt, broker.url());
    c.username = "strip".into();
    let h = hub(&[("home", "pw")], &[("home", c.clone())]);
    wait_for("connected", || connected(&h, "home"));

    let w = watch("home", "home/lamp/state", "");
    h.set_watches(DAEMON, std::slice::from_ref(&w));
    wait_for("the retained value", || h.value(&w).as_deref() == Some("ON"));
    broker.publish("home/lamp/state", "OFF");
    wait_for("the new value", || h.value(&w).as_deref() == Some("OFF"));

    let mut done = Vec::new();
    let t = h.run(&Action::Mqtt {
        connection: "home".into(),
        topic: "home/lamp/set".into(),
        payload: "ON".into(),
        retain: true,
    });
    assert_eq!(outcome(&h, t, &mut done), Ok(()));
    wait_for("the broker to get it", || {
        broker
            .published
            .lock()
            .unwrap()
            .contains(&("home/lamp/set".into(), "ON".into(), true))
    });

    h.mqtt_subscribe(5, "home", "home/+/temp").unwrap();
    wait_for("the subscription", || {
        broker
            .subscribed
            .lock()
            .unwrap()
            .contains(&"home/+/temp".to_string())
    });
    broker.publish("home/kitchen/temp", "21");
    let mut got = Vec::new();
    wait_for("the plugin's message", || {
        got.extend(h.mqtt_take(5));
        !got.is_empty()
    });
    assert_eq!(got[0].topic, "home/kitchen/temp");
    assert_eq!(got[0].payload, b"21");
    assert!(h.mqtt_subscribe(5, "home", "a/#/b").is_err());
    h.mqtt_publish("home", "from/plugin", b"x", false).unwrap();
    assert!(h.mqtt_publish("home", "bad/+", b"x", false).is_err());

    let err = h.test("home", &c, Some("wrong")).unwrap_err();
    assert!(err.contains("refused"), "{err}");
    assert!(h.test("home", &c, None).is_ok());

    let mut elsewhere = c.clone();
    elsewhere.url = "mqtt://127.0.0.1:1".into();
    let err = h.test("home", &elsewhere, None).unwrap_err();
    assert!(err.contains("address changed"), "{err}");
}

#[test]
fn a_late_mqtt_receiver_gets_the_retained_message_and_nobody_else_does() {
    let broker = FakeBroker::start(None);
    broker.publish("lamp", r#"{"on":true,"level":1}"#);
    let c = Connection::new(ConnectionKind::Mqtt, broker.url());
    let h = hub(&[], &[("home", c)]);
    wait_for("connected", || connected(&h, "home"));
    let take = |owner, what| {
        let mut got = Vec::new();
        wait_for(what, || {
            got.extend(h.mqtt_take(owner));
            !got.is_empty()
        });
        got
    };

    h.mqtt_subscribe(5, "home", "lamp").unwrap();
    assert!(take(5, "the first plugin's message")[0].retained);
    let on = watch("home", "lamp", "/on");
    h.watch(5, &on);
    wait_for("the first watch", || h.value(&on).as_deref() == Some("true"));

    // Not retained, so the broker still keeps the older message.
    h.mqtt_publish("home", "lamp", br#"{"on":false,"level":2}"#, false)
        .unwrap();
    take(5, "the live message");
    wait_for("the live value", || h.value(&on).as_deref() == Some("false"));

    h.mqtt_subscribe(6, "home", "lamp").unwrap();
    let late = take(6, "the second plugin's message");
    assert!(late[0].retained);
    let level = watch("home", "lamp", "/level");
    h.watch(6, &level);
    wait_for("the second watch", || h.value(&level).as_deref() == Some("1"));
    assert_eq!(h.mqtt_take(5), [], "no repeat");
    assert_eq!(
        h.value(&on).as_deref(),
        Some("false"),
        "not put back to the older one"
    );
}

#[test]
fn websocket_watches_actions_reconnects_and_plugin_sockets() {
    let server = echo_server();
    let h = hub(
        &[],
        &[("live", Connection::new(ConnectionKind::Websocket, server.url()))],
    );
    wait_for("connected", || connected(&h, "live"));
    let w = watch("live", "hello", "");
    h.set_watches(DAEMON, std::slice::from_ref(&w));
    wait_for("the echo", || h.value(&w).as_deref() == Some("echo:hello"));

    let mut done = Vec::new();
    let t = h.run(&Action::Websocket {
        connection: "live".into(),
        message: "ping".into(),
    });
    assert_eq!(outcome(&h, t, &mut done), Ok(()));
    wait_for("the new echo", || h.value(&w).as_deref() == Some("echo:ping"));

    server.kick.store(true, Ordering::Relaxed);
    wait_for("the value to go", || h.value(&w).is_none());
    server.kick.store(false, Ordering::Relaxed);
    wait_for("reconnected", || h.value(&w).as_deref() == Some("echo:hello"));
    assert!(*server.accepted.lock().unwrap() >= 2);

    let id = h.ws_open(3, &server.url()).unwrap();
    let mut ev = Vec::new();
    wait_for("open", || {
        ev.extend(h.ws_take(3, id));
        ev.contains(&WsEvent::Open)
    });
    h.ws_send(3, id, "hi").unwrap();
    wait_for("the echo", || {
        ev.extend(h.ws_take(3, id));
        ev.contains(&WsEvent::Text("echo:hi".into()))
    });
    let second = h.ws_open(3, "live").unwrap();
    assert!(h.ws_open(3, "live").is_err(), "two sockets at most");
    h.ws_close(3, second);
    h.release(3);
    assert!(h.ws_open(4, "nope").is_err());
}

#[test]
fn obs_login_state_actions_and_browsing() {
    let obs = FakeObs::start("hunter2");
    let c = Connection::new(ConnectionKind::Obs, obs.server.url());
    let h = hub(&[("obs", "hunter2")], &[("obs", c.clone())]);
    wait_for("connected", || connected(&h, "obs"));
    assert_eq!(
        h.statuses()["obs"],
        Status::Connected("OBS WebSocket 5.5.2".into())
    );

    let scene = watch("obs", "scene", "");
    let rec = watch("obs", "recording", "");
    let mic = watch("obs", "muted:Mic", "");
    h.set_watches(DAEMON, &[scene.clone(), rec.clone(), mic.clone()]);
    wait_for("the state", || {
        h.value(&scene).as_deref() == Some("Intro")
            && h.value(&rec).as_deref() == Some("true")
            && h.value(&mic).as_deref() == Some("false")
    });

    let mut done = Vec::new();
    let t = h.run(&Action::Obs {
        connection: "obs".into(),
        command: ObsCommand::Scene,
        target: "Live".into(),
    });
    assert_eq!(outcome(&h, t, &mut done), Ok(()));
    wait_for("the scene event", || h.value(&scene).as_deref() == Some("Live"));
    let t = h.run(&Action::Obs {
        connection: "obs".into(),
        command: ObsCommand::ToggleMute,
        target: "Mic".into(),
    });
    assert_eq!(outcome(&h, t, &mut done), Ok(()));
    wait_for("muted", || h.value(&mic).as_deref() == Some("true"));
    let t = h.run(&Action::Obs {
        connection: "obs".into(),
        command: ObsCommand::SaveReplay,
        target: String::new(),
    });
    assert!(
        outcome(&h, t, &mut done).is_err(),
        "the fake has no replay buffer"
    );
    obs.events
        .lock()
        .unwrap()
        .push(serde_json::json!({"op": 5, "d": {"eventType": "RecordStateChanged", "eventData": {"outputActive": false}}}));
    wait_for("the record event", || h.value(&rec).as_deref() == Some("false"));

    let scenes: Vec<String> = h
        .browse("obs", Browse::ObsScenes)
        .unwrap()
        .into_iter()
        .map(|i| i.value)
        .collect();
    assert_eq!(scenes, ["Intro", "Live", "Outro"]);
    assert_eq!(h.browse("obs", Browse::ObsInputs).unwrap()[0].value, "Mic");
    assert!(h.browse("obs", Browse::HaEntities).is_err());
    assert!(
        obs.request_types()
            .contains(&"SetCurrentProgramScene".to_string())
    );

    assert_eq!(h.test("obs", &c, None).unwrap(), "OBS WebSocket 5.5.2");
    assert_eq!(
        h.test("obs", &c, Some("nope")).unwrap_err(),
        "OBS refused the password"
    );

    let id = h.ws_open(9, "obs").unwrap();
    let mut ev = Vec::new();
    wait_for("open", || {
        ev.extend(h.ws_take(9, id));
        ev.contains(&WsEvent::Open)
    });
    h.ws_send(
        9,
        id,
        r#"{"op":6,"d":{"requestType":"GetInputList","requestId":"p1","requestData":{}}}"#,
    )
    .unwrap();
    wait_for("the plugin's answer", || {
        ev.extend(h.ws_take(9, id));
        ev.iter()
            .any(|e| matches!(e, WsEvent::Text(t) if t.contains("\"p1\"")))
    });
}

#[test]
fn home_assistant_states_services_and_browsing() {
    let ha = FakeHa::start("long-lived");
    let c = Connection::new(ConnectionKind::HomeAssistant, ha.url());
    let h = hub(&[("ha", "long-lived")], &[("ha", c.clone())]);
    wait_for("connected", || connected(&h, "ha"));
    assert_eq!(
        h.statuses()["ha"],
        Status::Connected("Home Assistant 2026.11.1".into())
    );

    let desk = watch("ha", "light.desk", "");
    let temp = watch("ha", "sensor.temp", "/attributes/unit_of_measurement");
    h.set_watches(DAEMON, &[desk.clone(), temp.clone()]);
    wait_for("the states", || {
        h.value(&desk).as_deref() == Some("on") && h.value(&temp).as_deref() == Some("°C")
    });

    let mut done = Vec::new();
    let t = h.run(&Action::HomeAssistant {
        connection: "ha".into(),
        service: "light.toggle".into(),
        entity: "light.desk".into(),
        data: String::new(),
    });
    assert_eq!(outcome(&h, t, &mut done), Ok(()));
    wait_for("the new state", || h.value(&desk).as_deref() == Some("off"));
    let call = ha.calls.lock().unwrap()[0].clone();
    assert_eq!(call["target"]["entity_id"], "light.desk");

    let t = h.run(&Action::HomeAssistant {
        connection: "ha".into(),
        service: "switch.nothing".into(),
        entity: String::new(),
        data: String::new(),
    });
    assert_eq!(outcome(&h, t, &mut done).unwrap_err(), "Service not found.");

    ha.push
        .lock()
        .unwrap()
        .push(serde_json::json!({"entity_id": "light.desk", "state": "on", "attributes": {}}));
    wait_for("the pushed state", || h.value(&desk).as_deref() == Some("on"));

    let entities = h.browse("ha", Browse::HaEntities).unwrap();
    assert_eq!(entities[0].value, "light.desk");
    assert_eq!(entities[0].label, "Desk lamp (light.desk)");
    let services: Vec<String> = h
        .browse("ha", Browse::HaServices)
        .unwrap()
        .into_iter()
        .map(|i| i.value)
        .collect();
    assert_eq!(services, ["light.toggle", "light.turn_on"]);

    assert!(h.test("ha", &c, Some("bad")).unwrap_err().contains("refused"));
    assert!(h.test("ha", &c, None).unwrap().starts_with("Home Assistant"));

    h.set_secret("ha", Some("bad")).unwrap();
    wait_for(
        "the refusal",
        || matches!(h.statuses().get("ha"), Some(Status::Failed(e)) if e.contains("refused")),
    );
    assert!(h.value(&desk).is_none(), "values go when the connection does");
}

#[test]
fn unknown_and_mismatched_connections_fail_fast() {
    let h = hub(
        &[],
        &[("api", Connection::new(ConnectionKind::Http, "http://127.0.0.1:9"))],
    );
    let mut done = Vec::new();
    let t = h.run(&Action::Mqtt {
        connection: "api".into(),
        topic: "a".into(),
        payload: String::new(),
        retain: false,
    });
    assert!(
        outcome(&h, t, &mut done)
            .unwrap_err()
            .contains("HTTP (REST API) connection")
    );
    let t = h.run(&Action::Obs {
        connection: "missing".into(),
        command: ObsCommand::ToggleRecord,
        target: String::new(),
    });
    assert!(outcome(&h, t, &mut done).unwrap_err().contains("no connection"));
    h.configure(&BTreeMap::new());
    assert!(h.statuses().is_empty());
}

#[derive(Debug)]
struct Prompting(std::sync::Mutex<bool>, std::sync::Condvar);

impl opennexus_connectors::Secrets for Prompting {
    fn get(&self, _: &str) -> Result<Option<String>, String> {
        let mut answered = self.0.lock().unwrap();
        while !*answered {
            answered = self.1.wait(answered).unwrap();
        }
        Ok(Some("token".into()))
    }
    fn set(&self, _: &str, _: Option<&str>) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn an_open_keychain_prompt_blocks_nothing() {
    let keychain = Arc::new(Prompting(Default::default(), Default::default()));
    let hub = Hub::new(keychain.clone(), || {});
    let mut api = Connection::new(ConnectionKind::Http, "http://127.0.0.1:9");
    api.auth = Auth::Bearer;
    let mut feed = Connection::new(ConnectionKind::Websocket, "ws://127.0.0.1:9");
    feed.auth = Auth::Bearer;
    hub.configure(&BTreeMap::from([
        ("api".to_string(), api),
        ("feed".to_string(), feed),
    ]));
    let t = std::time::Instant::now();
    assert!(!hub.has_secret("api"));
    assert!(hub.ws_open(5, "feed").unwrap_err().contains("keychain"));
    hub.statuses();
    hub.watch(5, &watch("api", "/x", ""));
    hub.http_send(5, Some("api"), "GET", "/x", &[], b"").unwrap();
    hub.run(&Action::Http {
        connection: Some("api".into()),
        url: "/x".into(),
        method: HttpMethod::Get,
        headers: BTreeMap::new(),
        body: String::new(),
    });
    assert!(
        t.elapsed() < std::time::Duration::from_millis(500),
        "waited on the keychain"
    );

    *keychain.0.lock().unwrap() = true;
    keychain.1.notify_all();
    let t = std::time::Instant::now();
    while !hub.has_secret("api") {
        assert!(
            t.elapsed() < std::time::Duration::from_secs(5),
            "secret never read"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
