use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use opennexus_connectors::{Hub, Memory};
use opennexus_core::{Connection, ConnectionKind};
use opennexus_plugin_host::{PluginHost, Services};
use opennexus_providers::media::{Art, MediaCommand, MediaInfo};
use opennexus_providers::{LocalTime, Reading};
use opennexus_render::ops::DrawOp;

struct WithHub(Hub);

impl Services for WithHub {
    fn measure_text(&mut self, text: &str, size: f32) -> f32 {
        text.len() as f32 * size * 0.5
    }
    fn now(&mut self) -> LocalTime {
        opennexus_providers::now()
    }
    fn sensors(&mut self, _: &str) -> Vec<Reading> {
        Vec::new()
    }
    fn media_now(&mut self, _: &str) -> Option<MediaInfo> {
        None
    }
    fn media_art(&mut self, _: &str) -> Option<Arc<Art>> {
        None
    }
    fn media_control(&mut self, _: MediaCommand, _: &str) {}
    fn reduced_motion(&mut self) -> bool {
        false
    }
    fn hub(&mut self) -> Option<Hub> {
        Some(self.0.clone())
    }
}

fn api() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            std::thread::spawn(move || {
                let mut r = BufReader::new(c.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    while {
                        let mut h = String::new();
                        r.read_line(&mut h).unwrap_or(0) > 2
                    } {}
                    let body = r#"{"main":{"temp":19.46}}"#;
                    let mut w = c.try_clone().unwrap();
                    let _ = write!(
                        w,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    );
                }
            });
        }
    });
    port
}

fn texts(ops: &[DrawOp]) -> Vec<String> {
    ops.iter()
        .filter_map(|o| match o {
            DrawOp::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn value_widget_shows_a_polled_value() {
    let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/plugins");
    if !bundled.join("value/plugin.wasm").exists() {
        assert!(
            std::env::var_os("CI").is_none(),
            "run `cargo xtask plugins` first"
        );
        eprintln!("skipping: run `cargo xtask plugins` first");
        return;
    }
    let port = api();
    let hub = Hub::new(Arc::new(Memory::default()), || {});
    hub.configure(&BTreeMap::from([(
        "api".to_string(),
        Connection::new(ConnectionKind::Http, format!("http://127.0.0.1:{port}")),
    )]));
    let mut h = PluginHost::new(Arc::new(Mutex::new(WithHub(hub.clone()))));
    assert!(h.load_dir(&bundled, true).is_empty());

    let settings = r#"{"connection":"api","source":"/weather","pointer":"/main/temp","unit":"°C","decimals":1,"label":"Outside","interval":1}"#;
    let mut w = h.instantiate("value", settings, &[]).unwrap();
    let t = Instant::now();
    loop {
        w.update();
        let shown = texts(&w.render(200, 40).unwrap());
        if shown.contains(&"19.5°C".to_string()) {
            assert!(shown.contains(&"Outside".to_string()));
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(8), "no value: {shown:?}");
        std::thread::sleep(Duration::from_millis(50));
    }

    let mut w = h
        .instantiate("value", r#"{"connection":"nope","source":"x"}"#, &[])
        .unwrap();
    w.update();
    assert!(texts(&w.render(200, 40).unwrap()).contains(&"—".to_string()));
    let mut w = h.instantiate("value", "{}", &[]).unwrap();
    w.update();
    assert!(texts(&w.render(200, 40).unwrap()).contains(&"Pick a connection".to_string()));
}
