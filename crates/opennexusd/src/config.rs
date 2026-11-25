use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crossbeam_channel::Sender;
use log::{debug, warn};
use notify_debouncer_mini::notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{Debouncer, new_debouncer};

use crate::Event;

pub fn default_dir() -> PathBuf {
    opennexus_core::paths::config_dir()
}

pub use opennexus_core::config::ensure_seeded;

pub fn watch(root: &Path, tx: Sender<Event>) -> Option<Debouncer<RecommendedWatcher>> {
    // Linux inotify also reports opens, and every reload opens the files: only a changed modification time
    // counts. A file seen for the first time counts if it changed after the watcher started.
    let started = SystemTime::now();
    let mut seen: HashMap<PathBuf, Option<SystemTime>> = HashMap::new();
    let mut deb = new_debouncer(
        Duration::from_millis(300),
        move |res: notify_debouncer_mini::DebounceEventResult| match res {
            Ok(events) => {
                let relevant = events
                    .iter()
                    .filter(|e| {
                        e.path.extension().and_then(|x| x.to_str()).is_some_and(|x| {
                            matches!(
                                x.to_ascii_lowercase().as_str(),
                                "toml" | "png" | "apng" | "gif" | "webp"
                            )
                        })
                    })
                    .fold(false, |any, e| {
                        let mtime = std::fs::metadata(&e.path).and_then(|m| m.modified()).ok();
                        any | match seen.insert(e.path.clone(), mtime) {
                            Some(prev) => prev != mtime,
                            None => mtime.is_none_or(|t| t >= started),
                        }
                    });
                if relevant {
                    debug!("config change detected");
                    let _ = tx.send(Event::ConfigChanged);
                }
            }
            Err(e) => warn!("config watcher: {e}"),
        },
    )
    .map_err(|e| warn!("config watcher unavailable: {e}"))
    .ok()?;
    deb.watcher()
        .watch(root, RecursiveMode::Recursive)
        .map_err(|e| warn!("cannot watch {}: {e}", root.display()))
        .ok()?;
    Some(deb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_do_not_trigger_reload() {
        let dir = std::env::temp_dir().join(format!("opennexusd-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        ensure_seeded(&dir).unwrap();
        let (tx, rx) = crossbeam_channel::unbounded();
        let _w = watch(&dir, tx).unwrap();
        let file = dir.join("opennexus.toml");
        let wait = Duration::from_millis(1500);
        for _ in 0..5 {
            std::fs::read_to_string(&file).unwrap();
        }
        assert!(rx.recv_timeout(wait).is_err(), "reads must not look like changes");
        std::thread::sleep(Duration::from_millis(20)); // distinct mtime
        std::fs::write(&file, "brightness = 7\n").unwrap();
        assert!(rx.recv_timeout(wait).is_ok(), "a write is reported");
        std::fs::remove_dir_all(dir).ok();
    }
}
