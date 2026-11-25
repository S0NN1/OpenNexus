use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use log::{info, warn};
use opennexus_connectors::Hub;
use opennexus_core::{Action, Controller, Effect, Library};
use opennexus_ipc::{DeviceProblem, Request, Response, Status};
use opennexus_plugin_host::player::Player;

use crate::widgets;
use crate::{DevCmd, Event, actions, connections, foreground, tray};

pub fn run(lib: Library, events: &Receiver<Event>, dev: &Sender<DevCmd>, hub: Hub, plugins: Option<PathBuf>) {
    let mut daemon = Daemon::new(lib, dev, hub, plugins);
    loop {
        let now = Instant::now();
        let player_due = daemon.player_due(now);
        let ev = match daemon.next_wake(now, player_due) {
            Some(t) => events.recv_timeout(t.saturating_duration_since(now)),
            None => events.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let now = Instant::now();
        if daemon.live.expire(now) {
            daemon.dirty = true;
        }
        let fx = match ev {
            Ok(Event::Quit) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(ev) => daemon.handle(ev, now),
            Err(RecvTimeoutError::Timeout) => daemon.ctl.tick(now),
        };
        daemon.apply_effects(fx, now);
        daemon.follow_screen(now);
        daemon.draw_if_due(now);
    }
}

struct Daemon<'a> {
    lib: Library,
    dev: &'a Sender<DevCmd>,
    hub: Hub,
    ctl: Controller,
    player: Player,
    live: connections::Live,
    auto: foreground::AutoSwitch,
    actions: actions::Executor,
    frame_interval: Duration,
    last_frame: Option<Instant>,
    dirty: bool,
    shown: (usize, usize),
    brightness: u8,
    device: Option<String>,
    device_error: Option<String>,
    device_problem: Option<DeviceProblem>,
}

impl<'a> Daemon<'a> {
    fn new(lib: Library, dev: &'a Sender<DevCmd>, hub: Hub, plugins: Option<PathBuf>) -> Self {
        apply_theme(&lib);
        let ctl = Controller::new(lib.profiles.clone(), lib.app.active_profile.as_deref());
        let mut widgets = widgets::Widgets::for_config(&lib.root, &lib.app, plugins);
        widgets.set_hub(Some(hub.clone()));
        let now = Instant::now();
        let mut player = Player::new(widgets, &lib.app, now);
        tray::show(lib.app.tray_icon);
        player.show(ctl.profile(), ctl.view(), now);
        let brightness = lib.app.brightness;
        let _ = dev.send(DevCmd::Brightness(brightness));
        Self {
            auto: foreground::AutoSwitch::new(ctl.profile().name.clone()),
            frame_interval: fps_interval(lib.app.max_fps),
            shown: (ctl.view().profile, ctl.view().screen),
            lib,
            dev,
            hub,
            ctl,
            player,
            live: connections::Live::default(),
            actions: actions::Executor::new(),
            last_frame: None,
            dirty: true,
            brightness,
            device: None,
            device_error: None,
            device_problem: None,
        }
    }

    /// An animated background wakes the loop only while someone can see it: a connected strip that is lit.
    fn player_due(&mut self, now: Instant) -> Option<Instant> {
        let visible = self.device.is_some() && self.brightness > 0;
        self.player
            .next_due(self.ctl.profile(), self.ctl.view(), now, visible)
    }

    fn next_wake(&self, now: Instant, player_due: Option<Instant>) -> Option<Instant> {
        let frame_due = self
            .dirty
            .then(|| self.last_frame.map_or(now, |t| t + self.frame_interval));
        [
            self.ctl.next_deadline(),
            frame_due,
            player_due,
            self.live.next_change(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn handle(&mut self, ev: Event, now: Instant) -> Vec<Effect> {
        match ev {
            Event::Touch { pressed, x } => self.ctl.touch(pressed, x, now),
            Event::DeviceUp(info) => {
                info!("device connected: {info}");
                self.device = Some(info);
                self.device_error = None;
                self.device_problem = None;
                let _ = self.dev.send(DevCmd::Brightness(self.brightness));
                vec![Effect::Redraw]
            }
            Event::DeviceDown(problem, why) => {
                warn!("device lost: {why}");
                self.device = None;
                self.device_error = Some(why);
                self.device_problem = Some(problem);
                Vec::new()
            }
            Event::Ipc(Request::Reload, reply) => {
                let _ = reply.send(Response::Ok);
                self.reload_config()
            }
            Event::Ipc(req, reply) => {
                let (resp, fx) = self.answer(req);
                let _ = reply.send(resp);
                fx
            }
            Event::ConfigChanged => self.reload_config(),
            Event::Connectors => {
                let ev = self.hub.take_events();
                self.player.wake(&ev.owners, now);
                let at = (self.ctl.view().profile, self.ctl.view().screen);
                if self.live.finished(ev.done, at, now) | ev.watches_changed {
                    self.dirty = true;
                }
                Vec::new()
            }
            Event::Report => {
                self.report();
                Vec::new()
            }
            Event::Foreground(app) => {
                match self.auto.on_foreground(app.as_deref(), &self.lib.app.auto_switch) {
                    Some(target) => self.ctl.switch_profile(Some(&target), None),
                    None => Vec::new(),
                }
            }
            Event::Quit => unreachable!("the loop stops before handling Quit"),
        }
    }

    fn answer(&mut self, req: Request) -> (Response, Vec<Effect>) {
        let error = |message: String| (Response::Error { message }, Vec::new());
        match req {
            Request::Status => (Response::Status(self.status()), Vec::new()),
            Request::ShowScreen { profile, screen } => self.show_screen(&profile, &screen),
            Request::TestAction { action } => {
                let fx = match action {
                    Action::Screen { target, direction } => {
                        self.ctl.switch_screen(target.as_deref(), direction)
                    }
                    Action::Profile { target, direction } => {
                        self.ctl.switch_profile(target.as_deref(), direction)
                    }
                    other => vec![Effect::Run(other, None)],
                };
                (Response::Ok, fx)
            }
            Request::Brightness { value } if value <= 100 => {
                self.brightness = value;
                let _ = self.dev.send(DevCmd::Brightness(value));
                (Response::Ok, Vec::new())
            }
            Request::Brightness { .. } => error("brightness must be 0..=100".into()),
            Request::Reload => unreachable!("handled in `handle`"),
            Request::SetSecret { .. } | Request::TestConnection { .. } | Request::Browse { .. } => {
                error("not handled here".into())
            }
        }
    }

    fn status(&self) -> Status {
        Status {
            protocol: opennexus_ipc::PROTOCOL_VERSION,
            version: env!("CARGO_PKG_VERSION").into(),
            device: self.device.clone(),
            device_error: self.device_error.clone(),
            device_problem: self.device_problem,
            profile: self.ctl.profile().name.clone(),
            screen: self.ctl.screen().name.clone(),
            brightness: self.brightness,
            connections: connections::states(&self.hub),
        }
    }

    fn show_screen(&mut self, profile: &str, screen: &str) -> (Response, Vec<Effect>) {
        let known = self
            .ctl
            .profiles()
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(profile))
            .is_some_and(|p| p.screens.iter().any(|s| s.name == screen));
        if !known {
            let message = format!("no screen {profile}/{screen} (save first?)");
            return (Response::Error { message }, Vec::new());
        }
        let mut fx = self.ctl.switch_profile(Some(profile), None);
        fx.extend(self.ctl.switch_screen(Some(screen), None));
        (Response::Ok, fx)
    }

    fn reload_config(&mut self) -> Vec<Effect> {
        let new = match Library::load(&self.lib.root) {
            Ok(new) => new,
            Err(e) => {
                warn!("config not reloaded: {e}");
                return Vec::new();
            }
        };
        info!("config reloaded ({} profiles)", new.profiles.len());
        if new.app.brightness != self.lib.app.brightness {
            self.brightness = new.app.brightness;
            let _ = self.dev.send(DevCmd::Brightness(self.brightness));
        }
        self.frame_interval = fps_interval(new.app.max_fps);
        if new.app.connections != self.lib.app.connections {
            self.hub.configure(&new.app.connections);
        }
        self.live.forget_screen();
        // A theme file edit arrives here too (the watcher covers `themes/`).
        let theme = opennexus_theme::custom::generation();
        apply_theme(&new);
        if opennexus_theme::custom::generation() != theme {
            self.dirty = true;
        }
        let fx = self.ctl.reload(new.profiles.clone());
        // Widgets whose settings didn't change keep running, with their history. This also picks up
        // plugins the studio installed or removed (it sends a reload).
        if self.player.reload(&new.app, self.ctl.profile()) {
            info!("plugin folders changed, rescanned");
        }
        tray::show(new.app.tray_icon);
        self.lib = new;
        fx
    }

    fn apply_effects(&mut self, fx: Vec<Effect>, now: Instant) {
        for e in fx {
            match e {
                Effect::Redraw => self.dirty = true,
                Effect::ProfileChanged(name) => {
                    info!("profile: {name}");
                    self.auto.on_profile_changed(&name);
                }
                Effect::Run(Action::Brightness { value }, _) => {
                    self.brightness = value.min(100);
                    let _ = self.dev.send(DevCmd::Brightness(self.brightness));
                }
                Effect::Run(action, element) if action.is_connector() => {
                    let ticket = self.hub.run(&action);
                    if let Some(el) = element {
                        let view = self.ctl.view();
                        self.live.started(ticket, (view.profile, view.screen, el));
                    }
                }
                Effect::Run(action, _) => self.actions.run(&action),
                Effect::WidgetTouch { element, hold, x } => {
                    if self.player.touch(self.ctl.view(), element, hold, x, now) {
                        self.dirty = true;
                    }
                }
            }
        }
    }

    fn follow_screen(&mut self, now: Instant) {
        let at = (self.ctl.view().profile, self.ctl.view().screen);
        if at != self.shown {
            info!("screen: {}/{}", self.ctl.profile().name, self.ctl.screen().name);
            // Pick up a changed OS animation setting without polling for it.
            self.player.apply(&self.lib.app);
            tray::show(self.lib.app.tray_icon);
            self.live.forget_screen();
            self.shown = at;
        }
        if self.player.show(self.ctl.profile(), self.ctl.view(), now) {
            self.dirty = true;
        }
    }

    fn draw_if_due(&mut self, now: Instant) {
        if !self.dirty || self.last_frame.is_some_and(|t| now < t + self.frame_interval) {
            return;
        }
        let at = (self.ctl.view().profile, self.ctl.view().screen);
        let mut rgb = vec![0u8; 640 * 48 * 3];
        let live = self.live.render_state(&self.hub, self.ctl.profile(), at);
        self.player
            .render_rgb(self.ctl.profile(), self.ctl.view(), live, now, &mut rgb);
        let _ = self.dev.send(DevCmd::Frame(Arc::new(rgb)));
        self.last_frame = Some(now);
        self.dirty = false;
    }

    /// The tray's way in, for when the studio won't start. Includes no profiles, since the tray asks nothing.
    fn report(&self) {
        let facts = opennexus_report::Facts {
            from: "daemon (tray)".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            daemon_version: None,
            device: self.device.clone(),
            device_error: self.device_error.clone(),
            plugins: self.player.manifests().iter().map(plugin_line).collect(),
        };
        let t = opennexus_providers::now();
        let stamp = format!(
            "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
            t.year, t.month, t.day, t.hour, t.minute, t.second
        );
        match opennexus_report::create(&self.lib.root, &facts, Default::default(), &stamp) {
            Ok(r) => {
                info!("problem report saved: {}", r.zip.display());
                if let Some(dir) = r.zip.parent()
                    && let Err(e) = opennexus_platform::open_folder(dir)
                {
                    warn!("open {}: {e}", dir.display());
                }
                if let Err(e) = open::that_detached(&r.issue_url) {
                    warn!("open the issue page: {e}");
                }
            }
            Err(e) => warn!("problem report failed: {e}"),
        }
    }
}

fn plugin_line((m, bundled): &(opennexus_plugin_host::Manifest, bool)) -> String {
    let origin = if *bundled { "built-in" } else { "third-party" };
    format!("{} {} ({origin}, {:?})", m.id, m.version, m.kinds)
}

/// A broken theme is logged and the plain colours used.
fn apply_theme(lib: &Library) {
    if let Err(e) = opennexus_theme::custom::apply_appearance(&lib.root, &lib.app.appearance) {
        warn!("theme {:?} not used: {e}", lib.app.appearance.as_str());
    }
}

fn fps_interval(fps: u8) -> Duration {
    Duration::from_secs_f64(1.0 / f64::from(fps.clamp(1, 60)))
}
