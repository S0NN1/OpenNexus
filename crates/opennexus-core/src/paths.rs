//! Per-user folders, the one place they are defined (daemon and studio both use these).
//!
//! | | Windows | Linux | macOS |
//! |---|---|---|---|
//! | config | `%APPDATA%\OpenNexus\config` | `~/.config/opennexus` | `~/Library/Application Support/OpenNexus` |
//! | compiled plugins | `%LOCALAPPDATA%\OpenNexus\cache\compiled-plugins` | `~/.cache/opennexus/compiled-plugins` | `~/Library/Caches/OpenNexus/compiled-plugins` |
//! | logs | `%LOCALAPPDATA%\OpenNexus\data\logs` | `~/.local/share/opennexus/logs` | `~/Library/Application Support/OpenNexus/logs` |
//! | daemon socket | (named pipe) | `$XDG_RUNTIME_DIR/opennexus` | `~/Library/Caches/OpenNexus/run` |

use std::path::PathBuf;

fn dirs() -> Option<directories::ProjectDirs> {
    directories::ProjectDirs::from("", "", "OpenNexus")
}

pub fn config_dir() -> PathBuf {
    dirs()
        .map(|d| d.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("opennexus-config"))
}

pub fn plugin_cache_dir() -> Option<PathBuf> {
    dirs().map(|d| d.cache_dir().join("compiled-plugins"))
}

/// `<cache>/run` is short because socket paths are limited to about 100 bytes. The daemon
/// makes the folder private to the user.
pub fn runtime_dir() -> Option<PathBuf> {
    dirs().map(|d| match d.runtime_dir() {
        Some(r) => r.to_path_buf(),
        None => d.cache_dir().join("run"),
    })
}

pub fn log_dir() -> Option<PathBuf> {
    dirs().map(|d| d.data_local_dir().join("logs"))
}

const ROTATE_AT: u64 = 1 << 20;

pub fn open_log(name: &str) -> Option<std::fs::File> {
    let dir = log_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("{name}.log"));
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > ROTATE_AT) {
        let _ = std::fs::rename(&path, dir.join(format!("{name}.old.log")));
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()
}
