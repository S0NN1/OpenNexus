//! The daemon: device, config-watcher, foreground-app and main-loop threads talk over
//! `crossbeam-channel`; nothing polls faster than the device read timeout.

#![forbid(unsafe_code)]
// No console window in release builds (it starts at login); see `logging`.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod actions;
mod autostart;
mod config;
mod connections;
mod device;
mod foreground;
mod logging;
mod main_loop;
mod tray;
#[cfg(target_os = "linux")]
mod upgrade;
use opennexus_plugin_host::runtime as widgets;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, unbounded};
use log::{info, warn};
use opennexus_core::Library;
use opennexus_device::{Display, HidNexus, MockDisplay};

#[derive(Debug)]
pub enum Event {
    Touch { pressed: bool, x: u32 },
    DeviceUp(String),
    DeviceDown(opennexus_ipc::DeviceProblem, String),
    ConfigChanged,
    Foreground(Option<String>),
    Ipc(opennexus_ipc::Request, Sender<opennexus_ipc::Response>),
    Report,
    Connectors,
    Quit,
}

#[derive(Debug)]
pub enum DevCmd {
    Frame(Arc<Vec<u8>>),
    Brightness(u8),
    Shutdown,
}

struct Args {
    config: Option<PathBuf>,
    mock: Option<PathBuf>,
    plugins: Option<PathBuf>,
    no_tray: bool,
}

const HELP: &str = "\
opennexusd [--config DIR] [--mock PNG_DIR] [--no-tray] [--autostart on|off|status]

  --config DIR        config folder (default: per-user config dir)
  --mock DIR          no hardware: write frames as PNGs into DIR
  --no-tray           run without a tray icon (console / service use)
  --plugins DIR       extra bundled-plugin folder (e.g. target/plugins)
  --autostart on|off|status  register, remove or show start-at-login, then exit

Log file: %LOCALAPPDATA%/OpenNexus/data/logs/opennexusd.log (Windows),
~/.local/share/opennexus/logs (Linux), ~/Library/Application Support/OpenNexus/logs (macOS);
also this terminal when started from one. Log level: RUST_LOG=debug";

fn parse_args() -> Args {
    let mut a = Args {
        config: None,
        mock: None,
        plugins: None,
        no_tray: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--config" => a.config = it.next().map(PathBuf::from),
            "--mock" => a.mock = it.next().map(PathBuf::from),
            "--no-tray" => a.no_tray = true,
            "--plugins" => a.plugins = it.next().map(PathBuf::from),
            "--autostart" => {
                let on = match it.next().as_deref() {
                    Some("on") => true,
                    Some("off") => false,
                    Some("status") => {
                        let on = autostart::is_enabled();
                        println!("start at login: {}", if on { "on" } else { "off" });
                        std::process::exit(0);
                    }
                    _ => {
                        eprintln!("--autostart takes on|off|status");
                        std::process::exit(2);
                    }
                };
                match autostart::set(on) {
                    Ok(()) => println!("start at login: {}", if on { "on" } else { "off" }),
                    Err(e) => {
                        eprintln!("start at login: {e}");
                        std::process::exit(1);
                    }
                }
                std::process::exit(0);
            }
            "-h" | "--help" => {
                println!("{HELP}");
                std::process::exit(0);
            }
            other => {
                eprintln!("unknown argument {other:?} (see --help)");
                std::process::exit(2);
            }
        }
    }
    a
}

fn opener(mock: Option<PathBuf>) -> device::Opener {
    Box::new(move || {
        if let Some(dir) = &mock {
            let display = Box::new(MockDisplay::with_png_dir(dir)?) as Box<dyn Display>;
            return Ok((display, format!("mock display → {}", dir.display())));
        }
        let mut nx = HidNexus::open(Duration::from_secs(5))?;
        let info = nx
            .info()
            .map(|i| format!("{} fw {}", i.product, i.firmware))
            .unwrap_or_default();
        Ok((Box::new(nx) as Box<dyn Display>, info))
    })
}

fn main() {
    logging::init();
    let args = parse_args();
    let root = args.config.unwrap_or_else(config::default_dir);
    if let Err(e) = config::ensure_seeded(&root) {
        eprintln!("cannot create config in {}: {e}", root.display());
        std::process::exit(1);
    }
    let lib = match Library::load(&root) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("config error: {e}");
            std::process::exit(1);
        }
    };
    info!("config: {} ({} profiles)", root.display(), lib.profiles.len());
    // Before any thread starts: see `claim_event_queue`.
    #[cfg(target_os = "macos")]
    if !args.no_tray {
        opennexus_platform::claim_event_queue();
    }
    if args.mock.is_none() && opennexus_device::icue_running() {
        warn!("iCUE is running and holds the Nexus; quit iCUE so OpenNexus can drive it");
    }

    let (ev_tx, ev_rx) = unbounded::<Event>();
    let (dev_tx, dev_rx) = unbounded::<DevCmd>();
    {
        let tx = ev_tx.clone();
        ctrlc::set_handler(move || {
            let _ = tx.send(Event::Quit);
        })
        .expect("install Ctrl+C handler");
    }
    let dev_thread = device::spawn(opener(args.mock), device::RETRY, dev_rx, ev_tx.clone());
    let _watcher = config::watch(&root, ev_tx.clone());
    #[cfg(target_os = "linux")]
    let _upgrade = upgrade::watch(ev_tx.clone());
    foreground::spawn(ev_tx.clone());
    let hub = {
        let tx = ev_tx.clone();
        opennexus_connectors::Hub::new(std::sync::Arc::new(opennexus_connectors::Keychain), move || {
            let _ = tx.send(Event::Connectors);
        })
    };
    hub.configure(&lib.app.connections);
    {
        // Connection requests can take seconds, so they are answered here, not in the main loop.
        let tx = ev_tx.clone();
        let hub = hub.clone();
        let served = opennexus_ipc::serve(move |req| {
            if let Some(resp) = connections::answer(&hub, &req) {
                return resp;
            }
            let (rtx, rrx) = crossbeam_channel::bounded(1);
            if tx.send(Event::Ipc(req, rtx)).is_err() {
                return opennexus_ipc::Response::Error {
                    message: "daemon is shutting down".into(),
                };
            }
            rrx.recv_timeout(Duration::from_secs(2))
                .unwrap_or(opennexus_ipc::Response::Error {
                    message: "daemon busy".into(),
                })
        });
        if let Err(e) = served {
            warn!("studio connection unavailable (is another opennexusd running?): {e}");
        }
    }
    // Startup (config parsing, plugin loading, first frames) touches memory that is never used again.
    #[cfg(windows)]
    std::thread::Builder::new()
        .name("trim".into())
        .spawn(|| {
            std::thread::sleep(Duration::from_secs(10));
            opennexus_platform::trim_working_set();
        })
        .expect("spawn trim thread");

    if args.no_tray {
        main_loop::run(lib, &ev_rx, &dev_tx, hub, args.plugins);
    } else {
        run_with_tray(lib, &root, ev_rx, ev_tx, dev_tx.clone(), hub, args.plugins);
    }
    let _ = dev_tx.send(DevCmd::Shutdown);
    let _ = dev_thread.join();
    info!("bye");
    #[cfg(target_os = "linux")]
    upgrade::restart_if_replaced();
}

/// The tray needs the main thread's event loop (Win32 / NSApplication), so the controller loop gets its own.
fn run_with_tray(
    lib: Library,
    root: &std::path::Path,
    ev_rx: Receiver<Event>,
    ev_tx: Sender<Event>,
    dev: Sender<DevCmd>,
    hub: opennexus_connectors::Hub,
    plugins: Option<PathBuf>,
) {
    #[cfg(not(target_os = "linux"))]
    let main_tid = opennexus_platform::current_thread_id();
    #[cfg(target_os = "linux")]
    let main_tid = 0;
    let ctl = std::thread::Builder::new()
        .name("controller".into())
        .spawn(move || {
            main_loop::run(lib, &ev_rx, &dev, hub, plugins);
            tray::quit(main_tid);
        })
        .expect("spawn controller thread");
    tray::run(root, ev_tx);
    let _ = ctl.join();
}
