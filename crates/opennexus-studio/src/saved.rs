//! `library.toml` isn't watched for outside changes: only the studio writes it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use opennexus_core::{Element, Library, Profile, Screen};

const AUTOSAVE: Duration = Duration::from_millis(400);
const RETRY: Duration = Duration::from_secs(2);
const DISK_CHECK: Duration = Duration::from_secs(1);

/// Image paths are relative to `<config>/library/`, so they work in every profile.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct SavedButtons {
    #[serde(default, rename = "button")]
    buttons: Vec<Element>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum File {
    App,
    Buttons,
    /// By folder: a profile keeps it through renames and reordering.
    Profile(PathBuf),
}

type Times = BTreeMap<PathBuf, Option<SystemTime>>;

#[derive(Debug)]
pub struct SavedLibrary {
    root: PathBuf,
    /// When each is due to be written.
    unsaved: BTreeMap<File, Instant>,
    on_disk: Times,
    next_check: Instant,
}

impl SavedLibrary {
    pub fn load(root: &Path) -> Result<(Self, Library, Vec<Element>), String> {
        // Times first: a change made while loading is then noticed, not missed.
        let on_disk = times(root);
        let lib = Library::load(root).map_err(|e| e.to_string())?;
        let buttons = std::fs::read_to_string(root.join("library.toml"))
            .ok()
            .and_then(|t| toml::from_str::<SavedButtons>(&t).ok())
            .map(|s| s.buttons)
            .unwrap_or_default();
        let saved = Self {
            root: root.into(),
            unsaved: BTreeMap::new(),
            on_disk,
            next_check: Instant::now() + DISK_CHECK,
        };
        Ok((saved, lib, buttons))
    }

    pub fn profile_changed(&mut self, p: &Profile) {
        self.unsaved
            .insert(File::Profile(p.dir.clone()), Instant::now() + AUTOSAVE);
    }

    pub fn app_changed(&mut self) {
        self.unsaved.insert(File::App, Instant::now());
    }

    pub fn buttons_changed(&mut self) {
        self.unsaved.insert(File::Buttons, Instant::now());
    }

    pub fn has_unsaved(&self) -> bool {
        !self.unsaved.is_empty()
    }

    pub fn due(&self) -> bool {
        let now = Instant::now();
        self.unsaved.values().any(|due| *due <= now)
    }

    /// A file that can't be written stays unsaved, to be tried again; the others are still written.
    pub fn save(&mut self, lib: &Library, buttons: &[Element]) -> Result<(), String> {
        let mut error = None;
        for file in self.unsaved.keys().cloned().collect::<Vec<_>>() {
            let text = match &file {
                File::App => toml::to_string_pretty(&lib.app).map_err(|e| e.to_string()),
                File::Buttons => toml::to_string_pretty(&SavedButtons {
                    buttons: buttons.to_vec(),
                })
                .map_err(|e| e.to_string()),
                File::Profile(dir) => match lib.profiles.iter().find(|p| &p.dir == dir) {
                    Some(p) => Ok(p.to_toml()),
                    None => {
                        self.unsaved.remove(&file);
                        continue;
                    }
                },
            };
            match text.and_then(|t| self.write(&file, &t)) {
                Ok(()) => {
                    self.unsaved.remove(&file);
                }
                Err(e) => {
                    self.unsaved.insert(file, Instant::now() + RETRY);
                    error.get_or_insert(format!("could not save: {e}"));
                }
            }
        }
        error.map_or(Ok(()), Err)
    }

    fn write(&mut self, file: &File, text: &str) -> Result<(), String> {
        let path = match file {
            File::App => self.root.join("opennexus.toml"),
            File::Buttons => self.root.join("library.toml"),
            File::Profile(dir) => dir.join("profile.toml"),
        };
        opennexus_pack::write_atomic(&path, text.as_bytes()).map_err(|e| e.to_string())?;
        // Only this file's time: another one changed outside the studio must still be noticed.
        if *file != File::Buttons {
            let time = modified(&path);
            self.on_disk.insert(path, time);
        }
        Ok(())
    }

    /// An error means a file is broken or half-written; it is tried again when it next changes.
    pub fn changed_outside(&mut self) -> Option<Result<Library, String>> {
        let now = Instant::now();
        if now < self.next_check {
            return None;
        }
        self.next_check = now + DISK_CHECK;
        let times = times(&self.root);
        if times == self.on_disk {
            return None;
        }
        self.on_disk = times;
        Some(Library::load(&self.root).map_err(|e| e.to_string()))
    }

    pub fn create_profile(&mut self, name: &str) -> Result<Profile, String> {
        let dir = self.free_folder(name)?;
        let profile = Profile {
            schema_version: opennexus_core::config::SCHEMA_VERSION,
            name: name.into(),
            screens: vec![Screen::new("Home")],
            dir: dir.clone(),
        };
        self.write(&File::Profile(dir), &profile.to_toml())?;
        Ok(profile)
    }

    /// Folders keep their first name through renames, so the obvious one may belong to another profile:
    /// then it is `name-2`, `name-3`…
    fn free_folder(&self, name: &str) -> Result<PathBuf, String> {
        let base: String = name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let profiles = self.root.join("profiles");
        std::fs::create_dir_all(&profiles).map_err(|e| e.to_string())?;
        let mut n = 1;
        loop {
            let dir = profiles.join(if n == 1 {
                base.clone()
            } else {
                format!("{base}-{n}")
            });
            // Creating it is the check, so a folder that exists is never reused.
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok(dir),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
                Err(e) => return Err(e.to_string()),
            }
        }
    }

    /// Moved to `<config>/trash/`, so it can be restored by hand.
    pub fn trash_profile(&mut self, p: &Profile) -> Result<(), String> {
        let trash = self.root.join("trash");
        std::fs::create_dir_all(&trash).map_err(|e| e.to_string())?;
        let stamp = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let folder = p
            .dir
            .file_name()
            .map_or_else(|| p.name.clone(), |f| f.to_string_lossy().into_owned());
        std::fs::rename(&p.dir, trash.join(format!("{folder}-{stamp}"))).map_err(|e| e.to_string())?;
        self.unsaved.remove(&File::Profile(p.dir.clone()));
        self.on_disk.remove(&p.dir.join("profile.toml"));
        Ok(())
    }

    #[cfg(test)]
    pub fn check_now(&mut self) {
        self.next_check = Instant::now();
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn times(root: &Path) -> Times {
    let mut files = vec![root.join("opennexus.toml")];
    if let Ok(dirs) = std::fs::read_dir(root.join("profiles")) {
        files.extend(
            dirs.flatten()
                .map(|d| d.path().join("profile.toml"))
                .filter(|p| p.exists()),
        );
    }
    files
        .into_iter()
        .map(|p| {
            let t = modified(&p);
            (p, t)
        })
        .collect()
}
