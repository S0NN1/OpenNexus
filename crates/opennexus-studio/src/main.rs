//! The desktop editor for the iCUE Nexus strip. It edits the TOML files the daemon reads and
//! previews the strip with the daemon's own renderer.

#![forbid(unsafe_code)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod action_drafts;
mod actions;
mod app;
mod bundle;
mod connections;
mod daemon;
mod dialog;
mod doc;
mod icons;
mod images;
mod model;
mod motion;
mod pages;
mod placement;
mod preview;
mod saved;
mod theme;
mod ui;

use std::path::PathBuf;

fn arg(name: &str) -> Option<String> {
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == name {
            return args.next();
        }
    }
    None
}

fn config_dir() -> PathBuf {
    if let Some(dir) = arg("--config") {
        return PathBuf::from(dir);
    }
    opennexus_core::paths::config_dir()
}

/// `exec` keeps this process, and so the AppImage's mount, alive while the daemon runs.
fn run_daemon() -> ! {
    let Some(exe) = daemon::exe() else {
        eprintln!("opennexusd was not found next to opennexus-studio");
        std::process::exit(1);
    };
    let mut cmd = std::process::Command::new(exe);
    cmd.args(std::env::args_os().skip(2));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        eprintln!("cannot start opennexusd: {}", cmd.exec());
        std::process::exit(1);
    }
    #[cfg(not(unix))]
    std::process::exit(cmd.status().ok().and_then(|s| s.code()).unwrap_or(1));
}

fn window_icon() -> egui::IconData {
    let png = include_bytes!("../../../packaging/icons/icon-64.png");
    let Ok(pm) = opennexus_icons::Pixmap::decode_png(png) else {
        return egui::IconData::default();
    };
    egui::IconData {
        width: pm.width(),
        height: pm.height(),
        rgba: pm
            .pixels()
            .iter()
            .flat_map(|p| {
                let c = p.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            })
            .collect(),
    }
}

struct Tee(Option<std::sync::Mutex<std::fs::File>>);

impl std::io::Write for Tee {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Some(f) = &self.0
            && let Ok(mut f) = f.lock()
        {
            let _ = f.write_all(buf);
        }
        let _ = std::io::stderr().write_all(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        if let Some(f) = &self.0
            && let Ok(mut f) = f.lock()
        {
            let _ = f.flush();
        }
        Ok(())
    }
}

/// "Report a problem" picks this log up by its file name.
fn init_logging() {
    let tee = Tee(opennexus_core::paths::open_log("opennexus-studio").map(std::sync::Mutex::new));
    env_logger::Builder::from_env(
        env_logger::Env::default()
            .default_filter_or("warn,opennexus_studio=info,opennexus_plugin_host=info,opennexus_theme=info"),
    )
    .target(env_logger::Target::Pipe(Box::new(tee)))
    .init();
    log::info!("OpenNexus Studio {} starting", env!("CARGO_PKG_VERSION"));
}

fn main() -> eframe::Result {
    // The AppImage runs only the studio: `<AppImage> --daemon [args]` becomes opennexusd.
    if std::env::args().nth(1).as_deref() == Some("--daemon") {
        run_daemon();
    }
    init_logging();
    let root = config_dir();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("OpenNexus Studio")
            // Wayland ignores window icons: the dock matches this to opennexus-studio.desktop.
            .with_app_id("opennexus-studio")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([1040.0, 660.0])
            .with_icon(window_icon()),
        wgpu_options: low_power_gpu(),
        ..Default::default()
    };
    eframe::run_native(
        "OpenNexus Studio",
        options,
        Box::new(move |cc| {
            let app = app::App::new(cc, root);
            match arg("--theme").as_deref() {
                Some("light") => cc.egui_ctx.set_theme(egui::ThemePreference::Light),
                Some("dark") => cc.egui_ctx.set_theme(egui::ThemePreference::Dark),
                _ => {}
            }
            Ok(Box::new(app))
        }),
    )
}

/// The editor needs no discrete GPU: the integrated one saves power and avoids NVK, which
/// garbled all text on a GeForce 940MX (Linux). `WGPU_POWER_PREF` overrides.
fn low_power_gpu() -> eframe::egui_wgpu::WgpuConfiguration {
    use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew, wgpu::PowerPreference};
    WgpuConfiguration {
        wgpu_setup: WgpuSetup::CreateNew(WgpuSetupCreateNew {
            power_preference: PowerPreference::from_env().unwrap_or(PowerPreference::LowPower),
            // eframe fills in the display handle.
            ..WgpuSetupCreateNew::without_display_handle()
        }),
        ..Default::default()
    }
}
