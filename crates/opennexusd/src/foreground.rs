//! Linux reads `_NET_ACTIVE_WINDOW` over X11, which covers X11 sessions and XWayland apps (most games)
//! under Wayland.

use crossbeam_channel::Sender;
use opennexus_core::AutoSwitchRule;

use crate::Event;

#[derive(Debug)]
pub struct AutoSwitch {
    manual: String,
    forced: Option<String>,
}

impl AutoSwitch {
    pub fn new(initial: String) -> Self {
        Self {
            manual: initial,
            forced: None,
        }
    }

    pub fn on_foreground(&mut self, app: Option<&str>, rules: &[AutoSwitchRule]) -> Option<String> {
        let hit = app
            .and_then(|a| rules.iter().find(|r| r.app.eq_ignore_ascii_case(a)))
            .map(|r| r.profile.clone());
        match (hit, self.forced.take()) {
            (Some(p), Some(prev)) if p == prev => {
                self.forced = Some(prev);
                None
            }
            (Some(p), _) => {
                self.forced = Some(p.clone());
                Some(p)
            }
            (None, Some(_)) => Some(self.manual.clone()),
            (None, None) => None,
        }
    }

    pub fn on_profile_changed(&mut self, name: &str) {
        if self.forced.as_deref() != Some(name) {
            self.manual = name.to_string();
            self.forced = None;
        }
    }
}

pub fn spawn(tx: Sender<Event>) {
    #[cfg(any(windows, target_os = "macos"))]
    pid::spawn(tx);
    #[cfg(target_os = "linux")]
    x11::spawn(tx);
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = tx;
        log::info!("foreground-app auto-switch is not supported on this platform yet");
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod pid {
    use std::time::Duration;

    use crossbeam_channel::Sender;
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

    use crate::Event;

    const INTERVAL: Duration = Duration::from_secs(1);

    pub fn spawn(tx: Sender<Event>) {
        std::thread::Builder::new()
            .name("foreground".into())
            .spawn(move || {
                let Ok(mut sys) = System::new() else { return };
                let mut last: Option<String> = None;
                loop {
                    std::thread::sleep(INTERVAL);
                    let name = opennexus_platform::foreground_pid().and_then(|pid| {
                        let pid = Pid::from_u32(pid);
                        sys.refresh_processes_specifics(
                            ProcessesToUpdate::Some(&[pid]),
                            true,
                            ProcessRefreshKind::nothing(),
                        );
                        sys.process(pid).map(|p| p.name().to_string_lossy().into_owned())
                    });
                    if name != last {
                        if tx.send(Event::Foreground(name.clone())).is_err() {
                            return;
                        }
                        last = name;
                    }
                }
            })
            .expect("spawn foreground thread");
    }
}

#[cfg(target_os = "linux")]
mod x11 {
    use std::time::Duration;

    use crossbeam_channel::Sender;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, Window};
    use x11rb::rust_connection::RustConnection;

    use crate::Event;

    const INTERVAL: Duration = Duration::from_secs(1);

    pub fn spawn(tx: Sender<Event>) {
        let Ok((conn, screen)) = x11rb::connect(None) else {
            log::info!("foreground-app auto-switch needs X11 or XWayland (no display found)");
            return;
        };
        std::thread::Builder::new()
            .name("foreground".into())
            .spawn(move || {
                let root = conn.setup().roots[screen].root;
                let mut last: Option<String> = None;
                loop {
                    std::thread::sleep(INTERVAL);
                    let name = active_pid(&conn, root).and_then(exe_name);
                    if name != last {
                        log::debug!("foreground app: {name:?}");
                        if tx.send(Event::Foreground(name.clone())).is_err() {
                            return;
                        }
                        last = name;
                    }
                }
            })
            .expect("spawn foreground thread");
    }

    fn atom(conn: &RustConnection, name: &[u8]) -> Option<u32> {
        Some(conn.intern_atom(true, name).ok()?.reply().ok()?.atom)
    }

    fn cardinal(conn: &RustConnection, win: Window, prop: u32, kind: AtomEnum) -> Option<u32> {
        let r = conn
            .get_property(false, win, prop, kind, 0, 1)
            .ok()?
            .reply()
            .ok()?;
        r.value32()?.next().filter(|&v| v != 0)
    }

    fn active_pid(conn: &RustConnection, root: Window) -> Option<u32> {
        let win = cardinal(conn, root, atom(conn, b"_NET_ACTIVE_WINDOW")?, AtomEnum::WINDOW)?;
        cardinal(conn, win, atom(conn, b"_NET_WM_PID")?, AtomEnum::CARDINAL)
    }

    /// Executable file name (`/proc/<pid>/comm` is cut at 15 characters, so read `exe`).
    fn exe_name(pid: u32) -> Option<String> {
        let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
        Some(exe.file_name()?.to_string_lossy().into_owned())
    }

    #[cfg(test)]
    #[test]
    fn exe_name_of_self() {
        let me = std::env::current_exe().unwrap();
        assert_eq!(
            exe_name(std::process::id()).as_deref(),
            me.file_name().and_then(|n| n.to_str())
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Vec<AutoSwitchRule> {
        vec![AutoSwitchRule {
            app: "Game.exe".into(),
            profile: "Gaming".into(),
        }]
    }

    #[test]
    fn switches_and_restores() {
        let mut a = AutoSwitch::new("Default".into());
        assert_eq!(a.on_foreground(Some("explorer.exe"), &rules()), None);
        assert_eq!(a.on_foreground(Some("game.exe"), &rules()), Some("Gaming".into()));
        a.on_profile_changed("Gaming");
        assert_eq!(
            a.on_foreground(Some("game.exe"), &rules()),
            None,
            "no repeat while it stays"
        );
        assert_eq!(
            a.on_foreground(Some("explorer.exe"), &rules()),
            Some("Default".into())
        );
        a.on_profile_changed("Default");
        assert_eq!(a.on_foreground(None, &rules()), None);
    }

    #[test]
    fn manual_choice_is_remembered() {
        let mut a = AutoSwitch::new("Default".into());
        a.on_profile_changed("Work");
        a.on_foreground(Some("game.exe"), &rules());
        a.on_profile_changed("Gaming");
        assert_eq!(a.on_foreground(Some("code.exe"), &rules()), Some("Work".into()));
    }
}
