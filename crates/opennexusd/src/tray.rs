//! Linux uses a StatusNotifierItem over D-Bus (`ksni`), so the daemon loads no GTK.

use std::path::{Path, PathBuf};

use log::{info, warn};

#[cfg(target_os = "linux")]
pub use linux::{quit, run, show};
#[cfg(any(windows, target_os = "macos"))]
pub use native::{quit, run, show};

/// Icon edge length in pixels (the 16 pt glyph at 2×).
const ICON: usize = 32;

#[cfg(any(windows, target_os = "linux"))]
const fn glyph_rgb(light_area: bool) -> [u8; 3] {
    if light_area {
        [0x1c, 0x1c, 0x1e]
    } else {
        [0xf2, 0xf2, 0xf7]
    }
}

/// The "Open Slot" mark (see `cargo xtask app-icons`): an outlined strip with a gap in its top edge and a
/// solid chip dropping through it.
fn icon_rgba(rgb: [u8; 3]) -> Vec<u8> {
    const S: usize = ICON;
    const SS: usize = 4; // supersampling per axis
    // (x0, y0, x1, y1, radius) in pixels.
    type RRect = (f32, f32, f32, f32, f32);
    fn inside((x0, y0, x1, y1, r): RRect, x: f32, y: f32) -> bool {
        if !(x0..=x1).contains(&x) || !(y0..=y1).contains(&y) {
            return false;
        }
        let (cx, cy) = (x.clamp(x0 + r, x1 - r), y.clamp(y0 + r, y1 - r));
        (x - cx).powi(2) + (y - cy).powi(2) <= r * r
    }
    const RING: RRect = (2.0, 14.0, 30.0, 26.0, 4.0);
    const RING_IN: RRect = (4.0, 16.0, 28.0, 24.0, 2.0);
    const CHIP: RRect = (15.0, 4.0, 21.0, 20.0, 1.5);
    let covered = |x: f32, y: f32| {
        let gap = (13.0..23.0).contains(&x) && y < 16.0;
        inside(CHIP, x, y) || (inside(RING, x, y) && !inside(RING_IN, x, y) && !gap)
    };
    let mut rgba = vec![0u8; S * S * 4];
    for y in 0..S {
        for x in 0..S {
            let hits = (0..SS * SS)
                .filter(|i| {
                    let fx = x as f32 + ((i % SS) as f32 + 0.5) / SS as f32;
                    let fy = y as f32 + ((i / SS) as f32 + 0.5) / SS as f32;
                    covered(fx, fy)
                })
                .count();
            if hits > 0 {
                let a = (hits * 255 / (SS * SS)) as u8;
                rgba[(y * S + x) * 4..][..4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], a]);
            }
        }
    }
    rgba
}

fn studio_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let name = if cfg!(windows) {
        "opennexus-studio.exe"
    } else {
        "opennexus-studio"
    };
    let studio = exe.with_file_name(name);
    if studio.is_file() {
        Some(studio)
    } else {
        warn!("studio not found at {}: tray entry disabled", studio.display());
        None
    }
}

fn open_studio(exe: &Path, config_dir: &Path) {
    match std::process::Command::new(exe)
        .arg("--config")
        .arg(config_dir)
        .spawn()
    {
        Ok(_) => info!("studio started"),
        Err(e) => warn!("open studio ({}): {e}", exe.display()),
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod native {
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    use crossbeam_channel::Sender;
    use log::{info, warn};
    use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, TrayIconBuilder};

    use super::{ICON, icon_rgba, open_studio, studio_path};
    use crate::{Event, autostart};

    static VISIBLE: AtomicBool = AtomicBool::new(true);
    static THREAD: AtomicU32 = AtomicU32::new(0);

    pub fn show(on: bool) {
        if VISIBLE.swap(on, Ordering::Relaxed) != on {
            let tid = THREAD.load(Ordering::Relaxed);
            if tid != 0 {
                opennexus_platform::wake_message_loop(tid);
            }
        }
    }

    pub fn run(config_dir: &Path, events: Sender<Event>) {
        THREAD.store(opennexus_platform::current_thread_id(), Ordering::Relaxed);
        let title = MenuItem::new(format!("OpenNexus {}", env!("CARGO_PKG_VERSION")), false, None);
        let studio_exe = studio_path();
        let studio = MenuItem::new("Open studio", studio_exe.is_some(), None);
        let open_cfg = MenuItem::new("Open config folder", true, None);
        let reload = MenuItem::new("Reload config", true, None);
        let login = CheckMenuItem::new("Start at login", true, autostart::is_enabled(), None);
        let report = MenuItem::new("Report a problem…", true, None);
        let quit = MenuItem::new("Quit", true, None);
        let menu = Menu::new();
        let sep = PredefinedMenuItem::separator();
        if let Err(e) = menu.append_items(&[
            &title, &sep, &studio, &open_cfg, &reload, &login, &sep, &report, &sep, &quit,
        ]) {
            warn!("tray menu: {e}");
        }

        let icon_for = |rgb| Icon::from_rgba(icon_rgba(rgb), ICON as u32, ICON as u32).expect("valid icon");
        // Windows draws the glyph as given, so it follows the taskbar theme. No posted message
        // reports a theme change, so a 2 s loop timer checks it.
        #[cfg(windows)]
        let mut light = opennexus_platform::light_tray_area();
        #[cfg(windows)]
        let icon = icon_for(super::glyph_rgb(light));
        // Menu-bar icons are templates: only alpha counts, and macOS tints them. NSApp must exist first.
        #[cfg(target_os = "macos")]
        let icon = {
            opennexus_platform::init_app();
            icon_for([0, 0, 0])
        };
        let builder = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("OpenNexus");
        #[cfg(windows)]
        let builder = builder.with_icon(icon);
        #[cfg(target_os = "macos")]
        let builder = builder.with_icon_templated(icon);
        let tray = builder.build();
        let tray = match tray {
            Ok(t) => t,
            Err(e) => {
                warn!("tray icon unavailable: {e}");
                // Still run the loop so Ctrl+C / Quit handling stays identical.
                opennexus_platform::run_message_loop(|| {});
                return;
            }
        };

        let cfg = config_dir.to_path_buf();
        let mut shown = true;
        let mut apply = move |tray: &tray_icon::TrayIcon| {
            let want = VISIBLE.load(Ordering::Relaxed);
            if want != shown {
                match tray.set_visible(want) {
                    Ok(()) => {
                        shown = want;
                        info!("tray icon {}", if want { "shown" } else { "hidden" });
                    }
                    Err(e) => warn!("tray icon visibility: {e}"),
                }
            }
        };
        apply(&tray);
        #[cfg(windows)]
        opennexus_platform::start_loop_timer(2000);
        opennexus_platform::run_message_loop(move || {
            apply(&tray);
            #[cfg(windows)]
            {
                let now = opennexus_platform::light_tray_area();
                if now != light {
                    light = now;
                    if let Err(e) = tray.set_icon(Some(icon_for(super::glyph_rgb(now)))) {
                        warn!("tray icon: {e}");
                    }
                }
            }
            while let Ok(ev) = MenuEvent::receiver().try_recv() {
                if ev.id == studio.id() {
                    if let Some(exe) = &studio_exe {
                        open_studio(exe, &cfg);
                    }
                } else if ev.id == open_cfg.id() {
                    if let Err(e) = opennexus_platform::open_folder(&cfg) {
                        warn!("open {}: {e}", cfg.display());
                    }
                } else if ev.id == reload.id() {
                    let _ = events.send(Event::ConfigChanged);
                } else if ev.id == login.id() {
                    let want = login.is_checked();
                    if let Err(e) = autostart::set(want) {
                        warn!("start at login: {e}");
                        login.set_checked(!want);
                    }
                } else if ev.id == report.id() {
                    let _ = events.send(Event::Report);
                } else if ev.id == quit.id() {
                    let _ = events.send(Event::Quit);
                }
            }
        });
    }

    pub fn quit(main_tid: u32) {
        opennexus_platform::quit_message_loop(main_tid);
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, Ordering};

    use crossbeam_channel::Sender;
    use ksni::blocking::TrayMethods;
    use ksni::menu::{CheckmarkItem, StandardItem};
    use ksni::{MenuItem, ToolTip};
    use log::warn;

    use super::{ICON, glyph_rgb, icon_rgba, open_studio, studio_path};
    use crate::{Event, autostart};

    static STOP: AtomicBool = AtomicBool::new(false);
    static MAIN: OnceLock<std::thread::Thread> = OnceLock::new();
    static VISIBLE: AtomicBool = AtomicBool::new(true);
    static HANDLE: OnceLock<ksni::blocking::Handle<Tray>> = OnceLock::new();

    #[derive(Debug)]
    struct Tray {
        cfg: PathBuf,
        studio: Option<PathBuf>,
        events: Sender<Event>,
        login: bool,
        visible: bool,
        light: bool,
    }

    impl ksni::Tray for Tray {
        fn id(&self) -> String {
            "opennexus".into()
        }

        // StatusNotifier hosts hide Passive items, so this is the live show/hide.
        fn status(&self) -> ksni::Status {
            if self.visible {
                ksni::Status::Active
            } else {
                ksni::Status::Passive
            }
        }

        fn title(&self) -> String {
            "OpenNexus".into()
        }

        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            // StatusNotifierItem wants ARGB32 in network byte order.
            let mut data = icon_rgba(glyph_rgb(self.light));
            data.as_chunks_mut::<4>()
                .0
                .iter_mut()
                .for_each(|px| px.rotate_right(1));
            vec![ksni::Icon {
                width: ICON as i32,
                height: ICON as i32,
                data,
            }]
        }

        fn tool_tip(&self) -> ToolTip {
            ToolTip {
                title: "OpenNexus".into(),
                ..Default::default()
            }
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            vec![
                StandardItem {
                    label: format!("OpenNexus {}", env!("CARGO_PKG_VERSION")),
                    enabled: false,
                    ..Default::default()
                }
                .into(),
                MenuItem::Separator,
                StandardItem {
                    label: "Open studio".into(),
                    enabled: self.studio.is_some(),
                    activate: Box::new(|t: &mut Self| {
                        if let Some(exe) = &t.studio {
                            open_studio(exe, &t.cfg);
                        }
                    }),
                    ..Default::default()
                }
                .into(),
                StandardItem {
                    label: "Open config folder".into(),
                    activate: Box::new(|t: &mut Self| {
                        if let Err(e) = opennexus_platform::open_folder(&t.cfg) {
                            warn!("open {}: {e}", t.cfg.display());
                        }
                    }),
                    ..Default::default()
                }
                .into(),
                StandardItem {
                    label: "Reload config".into(),
                    activate: Box::new(|t: &mut Self| {
                        let _ = t.events.send(Event::ConfigChanged);
                    }),
                    ..Default::default()
                }
                .into(),
                CheckmarkItem {
                    label: "Start at login".into(),
                    checked: self.login,
                    activate: Box::new(|t: &mut Self| match autostart::set(!t.login) {
                        Ok(()) => t.login = !t.login,
                        Err(e) => warn!("start at login: {e}"),
                    }),
                    ..Default::default()
                }
                .into(),
                MenuItem::Separator,
                StandardItem {
                    label: "Report a problem…".into(),
                    activate: Box::new(|t: &mut Self| {
                        let _ = t.events.send(Event::Report);
                    }),
                    ..Default::default()
                }
                .into(),
                MenuItem::Separator,
                StandardItem {
                    label: "Quit".into(),
                    activate: Box::new(|t: &mut Self| {
                        let _ = t.events.send(Event::Quit);
                    }),
                    ..Default::default()
                }
                .into(),
            ]
        }
    }

    pub fn run(config_dir: &Path, events: Sender<Event>) {
        let _ = MAIN.set(std::thread::current());
        let tray = Tray {
            cfg: config_dir.to_path_buf(),
            studio: studio_path(),
            events,
            login: autostart::is_enabled(),
            visible: VISIBLE.load(Ordering::Relaxed),
            light: opennexus_platform::light_tray_area(),
        };
        // `upgrade` restarts in place with the same pid, so ksni's pid-based bus name would race the host's
        // cleanup of the old one. Register by unique name instead.
        match tray.disable_dbus_name(true).spawn() {
            Ok(h) => {
                let _ = HANDLE.set(h);
                show(VISIBLE.load(Ordering::Relaxed)); // in case it changed while spawning
            }
            Err(e) => warn!("tray icon unavailable (no StatusNotifier host?): {e}"),
        }
        let mut light = opennexus_platform::light_tray_area();
        while !STOP.load(Ordering::Acquire) {
            std::thread::park_timeout(std::time::Duration::from_secs(2));
            let now = opennexus_platform::light_tray_area();
            if now != light {
                light = now;
                if let Some(h) = HANDLE.get() {
                    h.update(|t| t.light = now);
                }
            }
        }
    }

    pub fn show(on: bool) {
        VISIBLE.store(on, Ordering::Relaxed);
        if let Some(h) = HANDLE.get() {
            h.update(|t| t.visible = on);
        }
    }

    pub fn quit(_main_tid: u32) {
        STOP.store(true, Ordering::Release);
        if let Some(t) = MAIN.get() {
            t.unpark();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ICON, icon_rgba};

    fn alpha(rgba: &[u8], x: usize, y: usize) -> u8 {
        rgba[(y * ICON + x) * 4 + 3]
    }

    #[test]
    fn glyph_has_chip_outline_and_gap() {
        let g = icon_rgba([1, 2, 3]);
        assert_eq!(alpha(&g, 18, 10), 255, "chip is solid");
        assert_eq!(alpha(&g, 6, 14), 255, "top edge left of the gap");
        assert_eq!(alpha(&g, 14, 14), 0, "gap cut in the top edge");
        assert_eq!(alpha(&g, 8, 20), 0, "strip interior is open");
        assert_eq!(alpha(&g, 16, 25), 255, "bottom edge");
        assert_eq!(&g[(10 * ICON + 18) * 4..][..3], &[1, 2, 3]);
    }
}
