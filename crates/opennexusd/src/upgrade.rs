//! Linux: restart when a package upgrade replaces this binary, exit when a removal deletes it. Package
//! managers swap in a new file, so only a changed (device, inode) or a missing file counts, not a read.

use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use crossbeam_channel::Sender;
use log::{info, warn};
use notify_debouncer_mini::notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{Debouncer, new_debouncer};

use crate::Event;

static RESTART: OnceLock<PathBuf> = OnceLock::new();

#[derive(Debug, PartialEq)]
enum Change {
    Same,
    Replaced,
    Removed,
}

fn identity(p: &Path) -> Option<(u64, u64)> {
    std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()))
}

fn change(p: &Path, start: (u64, u64)) -> Change {
    match identity(p) {
        None => Change::Removed,
        Some(id) if id == start => Change::Same,
        Some(_) => Change::Replaced,
    }
}

/// Watches the file, not its folder: a watch on `/usr/bin` would wake the daemon whenever any program
/// there starts.
pub fn watch(tx: Sender<Event>) -> Option<Debouncer<RecommendedWatcher>> {
    // Resolved now: after a replacement /proc/self/exe reads "<path> (deleted)".
    let exe = std::env::current_exe().ok()?;
    let start = identity(&exe)?;
    let path = exe.clone();
    let mut deb = new_debouncer(
        Duration::from_millis(500),
        move |res: notify_debouncer_mini::DebounceEventResult| {
            if res.is_err() {
                return;
            }
            match change(&path, start) {
                Change::Same => {}
                Change::Replaced => {
                    info!("{} was replaced (package upgrade): restarting", path.display());
                    let _ = RESTART.set(path.clone());
                    let _ = tx.send(Event::Quit);
                }
                Change::Removed => {
                    info!("{} was removed: exiting", path.display());
                    let _ = tx.send(Event::Quit);
                }
            }
        },
    )
    .map_err(|e| warn!("upgrade watcher unavailable: {e}"))
    .ok()?;
    deb.watcher()
        .watch(&exe, RecursiveMode::NonRecursive)
        .map_err(|e| warn!("cannot watch {}: {e}", exe.display()))
        .ok()?;
    Some(deb)
}

pub fn restart_if_replaced() {
    if let Some(path) = RESTART.get() {
        let err = std::process::Command::new(path)
            .args(std::env::args_os().skip(1))
            .exec();
        warn!("restart {} failed: {err}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_replace_and_remove_but_not_reads() {
        let dir = std::env::temp_dir().join(format!("onx-upgrade-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("opennexusd");
        std::fs::write(&bin, b"old").unwrap();
        let start = identity(&bin).unwrap();
        std::fs::read(&bin).unwrap();
        assert_eq!(change(&bin, start), Change::Same);
        // What dpkg does: write the new file next to it, then rename it over.
        let new = dir.join("opennexusd.dpkg-new");
        std::fs::write(&new, b"new").unwrap();
        std::fs::rename(&new, &bin).unwrap();
        assert_eq!(change(&bin, start), Change::Replaced);
        std::fs::remove_file(&bin).unwrap();
        assert_eq!(change(&bin, start), Change::Removed);
        std::fs::remove_dir_all(dir).ok();
    }
}
