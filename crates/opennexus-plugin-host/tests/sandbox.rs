use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use opennexus_plugin_host::{Capability, PluginHost, Services};
use opennexus_providers::media::{Art, Media, MediaCommand, MediaInfo};
use opennexus_providers::{LocalTime, Reading};
use opennexus_render::ops::DrawOp;

static COMMANDS: Mutex<Vec<(MediaCommand, String)>> = Mutex::new(Vec::new());

struct Fake {
    media: Media,
    calm: bool,
    second: u8,
}

fn track(title: &str, playing: bool) -> MediaInfo {
    MediaInfo {
        title: title.into(),
        artist: "DJ Isaac".into(),
        album: "On the Edge".into(),
        source: "Spotify.exe".into(),
        playing,
        position_ms: 83_000,
        duration_ms: 239_000,
        track_key: title.len() as u64,
    }
}

impl Services for Fake {
    fn reduced_motion(&mut self) -> bool {
        self.calm
    }
    fn hub(&mut self) -> Option<opennexus_connectors::Hub> {
        None
    }
    fn media_now(&mut self, filter: &str) -> Option<MediaInfo> {
        self.media.now(filter)
    }
    fn media_art(&mut self, filter: &str) -> Option<Arc<Art>> {
        self.media.art(filter)
    }
    fn media_control(&mut self, cmd: MediaCommand, filter: &str) {
        COMMANDS.lock().unwrap().push((cmd, filter.to_string()));
    }
    fn measure_text(&mut self, text: &str, size: f32) -> f32 {
        text.len() as f32 * size * 0.5
    }
    fn now(&mut self) -> LocalTime {
        LocalTime {
            year: 2026,
            month: 11,
            day: 16,
            hour: 9,
            minute: 5,
            second: self.second,
            millisecond: 250,
            weekday: 0,
        }
    }
    fn sensors(&mut self, prefix: &str) -> Vec<Reading> {
        assert_eq!(
            prefix, "cpu.usage",
            "the sensors widget asks only for its own reading"
        );
        vec![Reading {
            id: "cpu.usage".into(),
            label: "CPU".into(),
            value: 42.0,
            unit: "%".into(),
        }]
    }
}

fn target() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target")
}

fn host() -> Option<PluginHost> {
    host_with(false, "On the Edge")
}

fn host_with(calm: bool, title: &str) -> Option<PluginHost> {
    host_for(calm, Some(track(title, true)))
}

fn host_for(calm: bool, session: Option<MediaInfo>) -> Option<PluginHost> {
    host_at(calm, session, 2)
}

fn host_at(calm: bool, session: Option<MediaInfo>, second: u8) -> Option<PluginHost> {
    let (bundled, fixtures) = (target().join("plugins"), target().join("test-plugins"));
    if !bundled.join("clock/plugin.wasm").exists() || !fixtures.join("hostile/plugin.wasm").exists() {
        assert!(
            std::env::var_os("CI").is_none(),
            "plugin components missing: `cargo xtask plugins` did not run"
        );
        eprintln!("skipping: run `cargo xtask plugins` first");
        return None;
    }
    let media = Media::new();
    let art = Art {
        width: 8,
        height: 8,
        rgba: (0..64u8)
            .flat_map(|i| [200, 30 + i * 3, 30 + (i % 8) * 25, 255])
            .collect(),
    };
    media.set_fake(session.into_iter().map(|t| (t, Some(art.clone()))).collect());
    let mut h = PluginHost::new(Arc::new(Mutex::new(Fake { media, calm, second })));
    assert!(h.load_dir(&bundled, true).is_empty());
    assert!(h.load_dir(&fixtures, false).is_empty());
    Some(h)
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
fn clock_renders_time_and_date() {
    let Some(h) = host() else { return };
    let mut w = h.instantiate("clock", r#"{"format":"24h"}"#, &[]).unwrap();
    // The colon blinks, so the next redraw is at the next second: 1000 − 250 ms.
    assert_eq!(w.update(), Some(std::time::Duration::from_millis(750)));
    let wide = texts(&w.render(208, 40).unwrap());
    assert_eq!(wide, ["09:05", "Mon 16 Nov"]);
    let narrow = texts(&w.render(98, 40).unwrap());
    assert_eq!(narrow, ["09:05"]);
}

#[test]
fn blinking_colon_keeps_the_digits_still() {
    let Some(h) = host_at(false, None, 3) else { return };
    let mut w = h.instantiate("clock", r#"{"format":"24h"}"#, &[]).unwrap();
    w.update();
    // The digits stay where "09:05" puts them, centred on 104: the fake font is 0.5 em per
    // character, so it is 50 px wide at 20 px.
    let ops = w.render(208, 40).unwrap();
    let starts: Vec<(String, f32)> = ops
        .iter()
        .filter_map(|o| match o {
            DrawOp::Text {
                text,
                x,
                align: opennexus_render::ops::Align::Start,
                ..
            } => Some((text.clone(), *x)),
            _ => None,
        })
        .collect();
    assert_eq!(starts, [("09".to_string(), 79.0), ("05".to_string(), 109.0)]);
    assert_eq!(texts(&ops), ["09", "05", "Mon 16 Nov"]);
}

#[test]
fn sensors_widget_reads_the_provider() {
    let Some(h) = host() else { return };
    let mut w = h
        .instantiate("sensors", r#"{"sensor":"cpu.usage"}"#, &[])
        .unwrap();
    w.update();
    assert_eq!(texts(&w.render(98, 40).unwrap()), ["CPU", "42%"]);
}

#[test]
fn ungranted_capabilities_return_nothing() {
    let Some(h) = host() else { return };
    let mut none = h.instantiate("hostile", r#"{"mode":"probe"}"#, &[]).unwrap();
    assert_eq!(texts(&none.render(98, 40).unwrap()), ["clock=false sensors=0"]);
    let mut some = h
        .instantiate("hostile", r#"{"mode":"probe"}"#, &[Capability::Clock])
        .unwrap();
    assert_eq!(texts(&some.render(98, 40).unwrap()), ["clock=true sensors=0"]);
}

#[test]
fn infinite_loop_is_stopped_by_fuel() {
    let Some(h) = host() else { return };
    let mut w = h.instantiate("hostile", r#"{"mode":"spin"}"#, &[]).unwrap();
    let t = Instant::now();
    let err = w.render(98, 40).unwrap_err();
    assert!(err.contains("too much CPU"), "{err}");
    assert!(
        t.elapsed().as_secs() < 2,
        "fuel limit should stop it quickly: {:?}",
        t.elapsed()
    );
    assert!(w.render(98, 40).is_err(), "stays disabled");
}

#[test]
fn memory_bomb_is_capped() {
    let Some(h) = host() else { return };
    let mut w = h.instantiate("hostile", r#"{"mode":"alloc"}"#, &[]).unwrap();
    let err = w.render(98, 40).unwrap_err();
    assert!(err.contains("crashed"), "{err}");
}

#[test]
fn panic_disables_only_that_widget() {
    let Some(h) = host() else { return };
    let mut bad = h.instantiate("hostile", r#"{"mode":"trap"}"#, &[]).unwrap();
    assert!(bad.render(98, 40).is_err());
    let mut good = h.instantiate("clock", "{}", &[]).unwrap();
    assert!(good.render(98, 40).is_ok());
}

#[test]
fn reduced_motion_stops_decorative_animation() {
    use std::time::Duration;
    const LONG: &str = "A very long title that will never fit in two slots";
    let Some(h) = host_with(false, LONG) else { return };
    let mut w = h.instantiate("now-playing", "{}", &[]).unwrap();
    w.update();
    let ops = w.render(208, 40).unwrap();
    assert!(
        texts(&ops).iter().filter(|t| *t == LONG).count() == 2,
        "scrolling copies"
    );
    assert_eq!(w.update(), Some(Duration::from_millis(33)));

    let Some(h) = host_with(true, LONG) else { return };
    let mut w = h.instantiate("now-playing", "{}", &[]).unwrap();
    let first = w.update().unwrap();
    assert!(
        first >= Duration::from_millis(100),
        "no track-change animation: {first:?}"
    );
    let t = texts(&w.render(208, 40).unwrap());
    assert!(
        t.iter()
            .any(|s| s.ends_with('…') && LONG.starts_with(s.trim_end_matches('…'))),
        "{t:?}"
    );
    assert!(!t.iter().any(|s| s == LONG), "{t:?}");
    assert!(w.update().unwrap() >= Duration::from_millis(100));

    // The colon is steady, so the clock redraws once a minute: 57.75 s to 09:06.
    let mut c = h.instantiate("clock", r#"{"format":"24h"}"#, &[]).unwrap();
    assert_eq!(c.update(), Some(Duration::from_millis(57_750)));
    assert_eq!(texts(&c.render(98, 40).unwrap()), ["09:05"]);
}

#[test]
fn now_playing_layouts_and_controls() {
    let Some(h) = host() else { return };
    let mut w = h
        .instantiate("now-playing", r#"{"source":"spotify"}"#, &[])
        .unwrap();
    let first = w.update().unwrap();
    assert!(
        first >= std::time::Duration::from_millis(100),
        "no slide-in for the first track: {first:?}"
    );

    let wide = w.render(422, 40).unwrap();
    let t = texts(&wide);
    assert!(t.contains(&"On the Edge".to_string()), "{t:?}");
    assert!(t.contains(&"DJ Isaac".to_string()), "{t:?}");
    // Position keeps advancing while "playing", so only check the format and the total.
    assert!(
        t.iter().any(|s| s.starts_with("1:") && s.ends_with(" / 3:59")),
        "{t:?}"
    );
    assert!(
        wide.iter().any(|o| matches!(
            o,
            DrawOp::Image {
                width: 8,
                height: 8,
                ..
            }
        )),
        "album art"
    );

    let narrow = w.render(98, 40).unwrap();
    assert!(texts(&narrow).is_empty(), "{:?}", texts(&narrow));
    assert!(narrow.iter().any(|o| matches!(o, DrawOp::Image { .. })));

    COMMANDS.lock().unwrap().clear();
    w.touch(opennexus_plugin_host::TouchKind::Tap, 10.0);
    w.touch(opennexus_plugin_host::TouchKind::Hold, 10.0);
    assert_eq!(
        *COMMANDS.lock().unwrap(),
        [
            (MediaCommand::PlayPause, "spotify".to_string()),
            (MediaCommand::Next, "spotify".to_string())
        ]
    );
}

#[test]
fn compiled_code_is_cached_and_reused() {
    let Some(_) = host() else { return };
    let tmp = opennexus_pack::TempDir::new(&std::env::temp_dir(), "cache-test").unwrap();
    let cache = tmp.0.join("compiled");
    let entries = || -> Vec<String> {
        std::fs::read_dir(&cache)
            .map(|it| {
                it.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    };
    for round in 0..2 {
        let mut h = host().unwrap();
        h.set_cache_dir(cache.clone());
        assert!(
            entries().iter().all(|n| n.starts_with("clock-")),
            "nothing compiled before use"
        );
        let mut w = h.instantiate("clock", "{}", &[]).unwrap();
        assert_eq!(texts(&w.render(98, 40).unwrap()), ["09:05"], "round {round}");
        let files = entries();
        assert_eq!(
            files.len(),
            1,
            "one entry, reused rather than duplicated: {files:?}"
        );
        assert!(files[0].starts_with("clock-") && files[0].ends_with(".cwasm"));
    }
    let file = cache.join(&entries()[0]);
    std::fs::write(&file, b"not native code").unwrap();
    let mut h = host().unwrap();
    h.set_cache_dir(cache.clone());
    assert!(h.instantiate("clock", "{}", &[]).is_ok());
    assert!(std::fs::metadata(&file).unwrap().len() > 1000, "rewritten");
}

#[test]
fn unknown_plugin() {
    let Some(h) = host() else { return };
    assert_eq!(h.instantiate("nope", "{}", &[]).unwrap_err(), "not installed");
}

/// Reduced motion keeps these deterministic: no track-change transition and no scrolling.
#[test]
fn widget_snapshots_at_every_width() {
    use opennexus_core::{Profile, ViewState};
    use opennexus_render::testing::{assert_snapshot, stack};
    use opennexus_render::{Renderer, WidgetContent};

    let mut playing_long = track("A title far too long to fit in the space it is given", true);
    playing_long.artist = "An artist with quite a long name as well".into();
    let cases: [(&str, &str, &str, Option<MediaInfo>); 6] = [
        ("clock", "clock", r#"{"format":"24h","date":true}"#, None),
        ("sensors", "sensors", r#"{"sensor":"cpu.usage"}"#, None),
        (
            "now-playing",
            "now-playing",
            "{}",
            Some(track("On the Edge", true)),
        ),
        (
            "now-playing_paused",
            "now-playing",
            "{}",
            Some(track("On the Edge", false)),
        ),
        ("now-playing_long", "now-playing", "{}", Some(playing_long)),
        ("now-playing_nothing", "now-playing", "{}", None),
    ];
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots");
    std::fs::create_dir_all(&dir).unwrap();
    let mut renderer = Renderer::new();
    for (name, plugin, settings, session) in cases {
        let Some(h) = host_for(true, session) else { return };
        let mut w = h.instantiate(plugin, settings, &[]).unwrap();
        w.update();
        let rows: Vec<_> = (1..=6)
            .map(|slots| {
                let toml = format!(
                    "name = \"Snap\"\n[[screen]]\nname = \"W\"\n[[screen.element]]\nkind = \"widget\"\nsize = {slots}\nplugin = \"{plugin}\"\n"
                );
                let profile = Profile::from_toml(&toml, &dir.join("profile.toml")).unwrap();
                let view = ViewState {
                    profile: 0,
                    screen: 0,
                    pressed: None,
                };
                renderer
                    .render_with(&profile, view, &mut |_, width, height| match w.render(width, height) {
                        Ok(ops) => WidgetContent::Ops(ops),
                        Err(e) => WidgetContent::Error(e),
                    })
                    .clone()
            })
            .collect();
        assert_snapshot(&dir.join(format!("{name}.png")), &stack(&rows));
    }
}

#[test]
fn background_plugins_run_under_the_screen_and_only_there() {
    use opennexus_core::Profile;
    use opennexus_plugin_host::runtime::Widgets;
    use opennexus_render::{BACKGROUND, WidgetContent};
    if host().is_none() {
        return;
    }
    let text = r##"
name = "P"
[[screen]]
name = "S"
background = { plugin = "aurora", settings = { speed = "lively" } }
[[screen.element]]
kind = "widget"
plugin = "aurora"
[[screen.element]]
kind = "widget"
plugin = "clock"
[[screen]]
name = "Clock as background"
background = { plugin = "clock" }
"##;
    let p = Profile::from_toml(text, Path::new("profile.toml")).unwrap();
    let mut w = Widgets::new(&[(target().join("plugins"), true)], None);
    let now = Instant::now();
    assert!(w.ensure_screen(&p, 0, now));
    assert!(w.tick(0, now));
    match w.content(0, BACKGROUND, 640, 48) {
        WidgetContent::Ops(ops) => {
            assert_eq!(ops.len(), 80, "one band every 8 px");
            assert!(matches!(ops[0], DrawOp::FillRect { .. }));
        }
        other => panic!("aurora should draw: {other:?}"),
    }
    assert!(w.next_due(0).is_some());
    assert_eq!(
        w.content(0, 0, 98, 40),
        WidgetContent::Error("not a widget plugin".into())
    );
    assert!(matches!(w.content(0, 1, 98, 40), WidgetContent::Ops(_)));
    w.ensure_screen(&p, 1, now);
    assert_eq!(
        w.content(1, BACKGROUND, 640, 48),
        WidgetContent::Error("not a background plugin".into())
    );
    let mut edited = p.clone();
    edited.screens[0].background.settings = Default::default();
    w.sync(&edited);
    assert_eq!(w.content(0, BACKGROUND, 640, 48), WidgetContent::Missing);
    assert!(matches!(w.content(0, 1, 98, 40), WidgetContent::Ops(_)));
}

#[test]
fn a_backup_of_a_plugin_is_not_loaded() {
    let t = opennexus_pack::TempDir::new(&std::env::temp_dir(), "load-dir").unwrap();
    for id in ["kept", ".previous-old"] {
        let dir = t.0.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let name = id.trim_start_matches(".previous-");
        std::fs::write(
            dir.join("plugin.toml"),
            format!("id = \"{name}\"\nname = \"X\"\nversion = \"1.0.0\"\napi = \"0.1\"\n"),
        )
        .unwrap();
        std::fs::write(dir.join("plugin.wasm"), b"").unwrap();
    }
    let services = Fake {
        media: Media::new(),
        calm: false,
        second: 0,
    };
    let mut h = PluginHost::new(Arc::new(Mutex::new(services)));
    let errors = h.load_dir(&t.0, false);
    assert!(errors.is_empty(), "{errors:?}");
    let ids: Vec<_> = h.manifests().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["kept"]);
}
