use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, RgbaImage};
use opennexus_core::{AppConfig, Profile, ViewState};
use opennexus_plugin_host::player::Player;
use opennexus_plugin_host::runtime::Widgets;
use opennexus_render::StripImage;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The modification time is set by hand (`stamp`, seconds since the epoch) so two writes differ
/// however coarse the file system's clock is.
fn png(path: &Path, rgba: [u8; 4], stamp: u64) {
    let mut img = StripImage::new(64, 48).unwrap();
    for px in img.data_mut().as_chunks_mut::<4>().0 {
        px.copy_from_slice(&rgba);
    }
    img.save_png(path).unwrap();
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(stamp))
        .unwrap();
}

fn profile(dir: &Path, screens: &str) -> Profile {
    let mut p: Profile = toml::from_str(&format!("name = \"test\"\n{screens}")).unwrap();
    p.dir = dir.to_path_buf();
    p
}

fn bare_player(now: Instant) -> Player {
    let app = AppConfig::default();
    Player::new(Widgets::new(&[], None), &app, now)
}

const VIEW: ViewState = ViewState {
    profile: 0,
    screen: 0,
    pressed: None,
};

fn pixel(img: &StripImage, x: u32, y: u32) -> [u8; 4] {
    let p = img.pixel(x, y).unwrap();
    [p.red(), p.green(), p.blue(), p.alpha()]
}

#[test]
fn an_image_replaced_under_the_same_name_is_redrawn() {
    let dir = scratch("replaced_image");
    png(&dir.join("button.png"), RED, 1_000);
    png(&dir.join("back.png"), RED, 1_000);
    let p = profile(
        &dir,
        r#"
        [[screen]]
        name = "one"
        background = { image = "back.png" }
        [[screen.element]]
        kind = "button"
        size = 1
        background = { image = "button.png" }
        "#,
    );
    let t0 = Instant::now();
    let mut player = bare_player(t0);
    let img = player.render(&p, VIEW, t0);
    assert_eq!((pixel(img, 50, 24), pixel(img, 400, 24)), (RED, RED));
    assert!(!player.files_changed(t0), "nothing was touched");

    png(&dir.join("button.png"), BLUE, 2_000);
    png(&dir.join("back.png"), BLUE, 2_000);
    assert!(!player.files_changed(t0 + Duration::from_millis(100)));
    assert_eq!(pixel(player.render(&p, VIEW, t0), 50, 24), RED);

    assert!(player.files_changed(t0 + Duration::from_secs(1)));
    let img = player.render(&p, VIEW, t0 + Duration::from_secs(1));
    assert_eq!((pixel(img, 50, 24), pixel(img, 400, 24)), (BLUE, BLUE));
}

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

fn player(app: &AppConfig, now: Instant) -> Option<Player> {
    let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/plugins");
    if !bundled.join("sensors/plugin.wasm").exists() {
        assert!(
            std::env::var_os("CI").is_none(),
            "plugin components missing: `cargo xtask plugins` did not run"
        );
        eprintln!("skipping: run `cargo xtask plugins` first");
        return None;
    }
    Some(Player::new(Widgets::new(&[(bundled, true)], None), app, now))
}

/// Sensors widgets, because `interval_ms` lets the test set when each is due, whatever the time or
/// the machine's load.
fn sensors(ms: &[u32]) -> Profile {
    let elements: String = ms
        .iter()
        .map(|ms| {
            format!(
                "[[screen.element]]\nkind = \"widget\"\nsize = 1\nplugin = \"sensors\"\n\
                 settings = {{ interval_ms = {ms} }}\n"
            )
        })
        .collect();
    profile(Path::new(""), &format!("[[screen]]\nname = \"one\"\n{elements}"))
}

#[test]
fn show_creates_and_updates_widgets_before_they_are_drawn() {
    let t0 = Instant::now();
    let Some(mut player) = player(&AppConfig::default(), t0) else {
        return;
    };
    let p = sensors(&[5_000]);
    // No instance yet: the placeholder has no fill, so the box shows the screen's own colour.
    let img = player.render(&p, VIEW, t0);
    let empty = (pixel(img, 20, 10), pixel(img, 320, 10));
    assert_eq!(empty.0, empty.1);

    assert!(player.show(&p, VIEW, t0));
    assert_eq!(player.next_due(&p, VIEW, t0, false), Some(t0 + secs(5)));
    assert_ne!(pixel(player.render(&p, VIEW, t0), 20, 10), empty.0);

    assert!(!player.show(&p, VIEW, t0 + secs(1)), "nothing is due yet");
    assert!(player.show(&p, VIEW, t0 + secs(5)));
    assert_eq!(
        player.next_due(&p, VIEW, t0 + secs(5), false),
        Some(t0 + secs(10))
    );
}

fn gif(path: &Path, ms: u32) {
    let mut enc = GifEncoder::new(std::fs::File::create(path).unwrap());
    enc.set_repeat(Repeat::Infinite).unwrap();
    for rgba in [RED, BLUE] {
        let img = RgbaImage::from_pixel(64, 48, image::Rgba(rgba));
        let delay = Delay::from_numer_denom_ms(ms, 1);
        enc.encode_frame(Frame::from_parts(img, 0, 0, delay)).unwrap();
    }
}

/// Reduce motion off, so animations play whatever the test machine prefers.
fn motion() -> AppConfig {
    AppConfig {
        reduce_motion: opennexus_core::ReduceMotion::Off,
        ..AppConfig::default()
    }
}

#[test]
fn a_still_screen_without_widgets_is_never_due() {
    let t0 = Instant::now();
    let mut player = Player::new(Widgets::new(&[], None), &motion(), t0);
    let p = profile(Path::new(""), "[[screen]]\nname = \"one\"\n");
    assert!(!player.show(&p, VIEW, t0));
    assert_eq!(player.next_due(&p, VIEW, t0, true), None);
}

#[test]
fn an_animated_background_is_due_frame_by_frame_only_while_animating() {
    let dir = scratch("animation");
    gif(&dir.join("back.gif"), 200);
    let p = profile(
        &dir,
        "[[screen]]\nname = \"one\"\nbackground = { image = \"back.gif\" }\n",
    );
    let ms = Duration::from_millis;
    let t0 = Instant::now();
    let mut player = Player::new(Widgets::new(&[], None), &motion(), t0);
    player.show(&p, VIEW, t0);
    assert_eq!(pixel(player.render(&p, VIEW, t0), 300, 24), RED);
    assert_eq!(player.next_due(&p, VIEW, t0, false), None);
    assert_eq!(player.next_due(&p, VIEW, t0, true), Some(t0 + ms(200)));
    assert!(!player.show(&p, VIEW, t0 + ms(199)));
    assert!(
        player.show(&p, VIEW, t0 + ms(200)),
        "the next frame's time has come"
    );
    assert_eq!(pixel(player.render(&p, VIEW, t0 + ms(200)), 300, 24), BLUE);
    player.next_due(&p, VIEW, t0 + ms(200), false);
    assert!(!player.show(&p, VIEW, t0 + ms(400)));
}

#[test]
fn next_due_is_the_earlier_of_the_widget_and_the_animation_frame() {
    let dir = scratch("earlier");
    gif(&dir.join("slow.gif"), 8_000);
    gif(&dir.join("fast.gif"), 200);
    let t0 = Instant::now();
    let Some(mut player) = player(&motion(), t0) else {
        return;
    };
    let mut p = sensors(&[5_000]);
    p.dir = dir;
    p.screens[0].background.image = Some("slow.gif".into());
    player.show(&p, VIEW, t0);
    assert_eq!(player.next_due(&p, VIEW, t0, true), Some(t0 + secs(5)));
    p.screens[0].background.image = Some("fast.gif".into());
    assert_eq!(
        player.next_due(&p, VIEW, t0, true),
        Some(t0 + Duration::from_millis(200))
    );
}

#[test]
fn editing_one_widgets_settings_keeps_the_others_state() {
    let t0 = Instant::now();
    let Some(mut player) = player(&AppConfig::default(), t0) else {
        return;
    };
    player.show(&sensors(&[5_000, 9_000]), VIEW, t0);

    let edited = sensors(&[5_000, 8_000]);
    player.sync(&edited);
    assert!(
        player.show(&edited, VIEW, t0 + secs(1)),
        "the edited one is made again"
    );
    assert_eq!(
        player.next_due(&edited, VIEW, t0 + secs(1), false),
        Some(t0 + secs(5))
    );
    assert!(player.show(&edited, VIEW, t0 + secs(5)));
    // The first is next due at 10 s, the edited one at 1 + 8.
    assert_eq!(
        player.next_due(&edited, VIEW, t0 + secs(5), false),
        Some(t0 + secs(9))
    );
}

#[test]
fn another_profile_restarts_the_widgets() {
    let t0 = Instant::now();
    let Some(mut player) = player(&AppConfig::default(), t0) else {
        return;
    };
    let p = sensors(&[5_000]);
    player.show(&p, VIEW, t0);
    let other = ViewState { profile: 1, ..VIEW };
    assert!(player.show(&p, other, t0 + secs(1)));
    assert_eq!(
        player.next_due(&p, other, t0 + secs(1), false),
        Some(t0 + secs(6))
    );
}

#[test]
fn a_reload_reads_images_again_and_keeps_unchanged_widgets() {
    let dir = scratch("reload");
    png(&dir.join("button.png"), RED, 1_000);
    let t0 = Instant::now();
    let app = AppConfig::default();
    let Some(mut player) = player(&app, t0) else {
        return;
    };
    let mut p = sensors(&[5_000]);
    p.dir = dir.clone();
    p.screens[0].elements.push(
        toml::from_str("kind = \"button\"\nslot = 1\nbackground = { image = \"button.png\" }").unwrap(),
    );
    player.show(&p, VIEW, t0);
    assert_eq!(pixel(player.render(&p, VIEW, t0), 160, 24), RED);

    png(&dir.join("button.png"), BLUE, 2_000);
    assert!(!player.reload(&app, &p), "no plugin folder changed");
    assert_eq!(pixel(player.render(&p, VIEW, t0), 160, 24), BLUE);
    assert!(
        !player.show(&p, VIEW, t0 + secs(1)),
        "the widget was not made again"
    );
    assert_eq!(player.next_due(&p, VIEW, t0 + secs(1), false), Some(t0 + secs(5)));
}
