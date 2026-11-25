//! Copies images into a profile or library folder. An identical file is reused, and a different
//! one of the same name is never overwritten (`name-2.png` instead).

use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use opennexus_core::{Element, Screen};

/// The same relative path means a different file in each folder, so the caller says which.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImagesIn {
    /// Also for built-in tiles, which have no images.
    Profile,
    Library,
}

pub fn library_dir(root: &Path) -> PathBuf {
    root.join("library")
}

pub fn add(src: &Path, dir: &Path) -> Result<PathBuf, String> {
    let fail = |path: &Path, e: io::Error| format!("{}: {e}", path.display());
    let bytes = fs::read(src).map_err(|e| fail(src, e))?;
    let file = src
        .file_name()
        .map_or("image".into(), |f| f.to_string_lossy().into_owned());
    fs::create_dir_all(dir).map_err(|e| fail(dir, e))?;
    let there: Vec<String> = fs::read_dir(dir)
        .map_err(|e| fail(dir, e))?
        .map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<_>>()
        .map_err(|e| fail(dir, e))?;
    let same = |path: &Path| fs::read(path).is_ok_and(|b| b == bytes);
    let mut error = None;
    let name = unique_name(&file, |n| {
        // Windows and macOS take "Icon.png" for "icon.png", so names that differ only in
        // case clash everywhere: a config folder can move between systems.
        let lower = n.to_lowercase();
        let mut twins = there.iter().filter(|t| t.to_lowercase() == lower).peekable();
        if twins.peek().is_some() {
            return !twins.any(|t| same(&dir.join(t)));
        }
        // `create_new` never overwrites, whatever else the file system considers equal.
        let dest = dir.join(n);
        match fs::File::create_new(&dest) {
            Ok(mut f) => {
                if let Err(e) = f.write_all(&bytes) {
                    drop(f);
                    // Half an image is no use; the write's error is the one to report.
                    let _ = fs::remove_file(&dest);
                    error = Some(fail(&dest, e));
                }
                false
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => !same(&dest),
            Err(e) => {
                error = Some(fail(&dest, e));
                false
            }
        }
    });
    if let Some(e) = error {
        return Err(e);
    }
    // The name as it is on disk, which matters where case does.
    let lower = name.to_lowercase();
    let reused = there
        .iter()
        .find(|t| t.to_lowercase() == lower && same(&dir.join(t)));
    Ok(reused.cloned().unwrap_or(name).into())
}

/// Only files inside `from` are copied: an absolute path or one with `..` is left alone.
pub fn copy_element(el: &mut Element, from: &Path, to: &Path) -> Result<(), String> {
    each_image(el, |p| if inside(p) { bring(p, from, to) } else { Ok(()) })
}

pub fn copy_screens(screens: &mut [Screen], from: &Path, to: &Path) -> Result<(), String> {
    let mut done = Ok(());
    for s in screens {
        s.for_each_image(|p| {
            if done.is_ok() && inside(p) {
                done = bring(p, from, to);
            }
        });
    }
    done
}

/// A `library.toml` from before the library kept its own copies points into the profile each
/// button was saved from. Returns whether any path changed, and the first failure.
pub fn fill_library(
    buttons: &mut [Element],
    library: &Path,
    profiles: &[&Path],
) -> (bool, Result<(), String>) {
    let mut changed = false;
    let mut done = Ok(());
    for b in buttons {
        let filled = each_image(b, |p| {
            if !inside(p) || library.join(&*p).is_file() {
                return Ok(());
            }
            let Some(src) = profiles.iter().map(|d| d.join(&*p)).find(|f| f.is_file()) else {
                return Ok(());
            };
            let folder = p.parent().map(Path::to_path_buf).unwrap_or_default();
            let copy = folder.join(add(&src, &library.join(&folder))?);
            if copy != *p {
                *p = copy;
                changed = true;
            }
            Ok(())
        });
        done = done.and(filled);
    }
    (changed, done)
}

/// Follows `..`, unlike [`copy_element`]: the profile is the person's own. An absolute path
/// already works from anywhere and stays.
pub fn save_element(el: &mut Element, profile: &Path, library: &Path) -> Result<(), String> {
    each_image(el, |p| {
        if p.is_relative() {
            bring(p, profile, library)
        } else {
            Ok(())
        }
    })
}

fn inside(p: &Path) -> bool {
    p.components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// An image that isn't there keeps its path, for the person to see and fix.
fn bring(p: &mut PathBuf, from: &Path, to: &Path) -> Result<(), String> {
    let src = from.join(&*p);
    if src.is_file() {
        *p = add(&src, to)?;
    }
    Ok(())
}

fn each_image(el: &mut Element, mut f: impl FnMut(&mut PathBuf) -> Result<(), String>) -> Result<(), String> {
    let mut done = Ok(());
    el.for_each_image(|p| {
        if done.is_ok() {
            done = f(p);
        }
    });
    done
}

/// A guess from the names, for where reading the files would cost too much.
pub fn may_be_copies(a: &Path, b: &Path) -> bool {
    let name = |p: &Path| {
        p.file_name()
            .map_or_else(String::new, |f| f.to_string_lossy().to_lowercase())
    };
    let (a, b) = (name(a), name(b));
    a == b || original_name(&a).as_ref() == Some(&b) || original_name(&b).as_ref() == Some(&a)
}

/// `stem.ext` for `stem-2.ext`, `stem-3.ext`…; None for a name [`unique_name`] can't have made.
fn original_name(file: &str) -> Option<String> {
    let (stem, ext) = match file.rsplit_once('.') {
        Some((s, e)) => (s, format!(".{e}")),
        None => (file, String::new()),
    };
    let (stem, n) = stem.rsplit_once('-')?;
    (n.parse::<u32>().ok()? >= 2).then(|| format!("{stem}{ext}"))
}

pub fn unique_name(file: &str, mut taken: impl FnMut(&str) -> bool) -> String {
    if !taken(file) {
        return file.to_string();
    }
    let (stem, ext) = match file.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (file, String::new()),
    };
    (2..)
        .map(|n| format!("{stem}-{n}{ext}"))
        .find(|n| !taken(n))
        .expect("an unbounded range always has a free name")
}

#[cfg(test)]
mod tests {
    use super::*;
    use opennexus_pack::TempDir;

    fn temp() -> TempDir {
        TempDir::new(&std::env::temp_dir(), "images-test").unwrap()
    }

    fn file(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let p = dir.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, bytes).unwrap();
        p
    }

    #[test]
    fn a_different_image_of_the_same_name_is_not_overwritten() {
        let t = temp();
        let src = file(&t.0.join("pictures"), "icon.png", b"new");
        let dir = t.0.join("profile");
        file(&dir, "icon.png", b"old");
        assert_eq!(add(&src, &dir).unwrap(), Path::new("icon-2.png"));
        assert_eq!(std::fs::read(dir.join("icon.png")).unwrap(), b"old");
        assert_eq!(std::fs::read(dir.join("icon-2.png")).unwrap(), b"new");
    }

    #[test]
    fn an_identical_image_is_reused() {
        let t = temp();
        let src = file(&t.0.join("pictures"), "icon.png", b"same");
        let dir = t.0.join("profile");
        assert_eq!(add(&src, &dir).unwrap(), Path::new("icon.png"));
        assert_eq!(add(&src, &dir).unwrap(), Path::new("icon.png"));
        assert_eq!(add(&dir.join("icon.png"), &dir).unwrap(), Path::new("icon.png"));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    }

    #[test]
    fn names_that_differ_only_in_case_clash() {
        let t = temp();
        let src = file(&t.0.join("pictures"), "icon.png", b"new");
        let dir = t.0.join("profile");
        file(&dir, "Icon.PNG", b"old");
        assert_eq!(add(&src, &dir).unwrap(), Path::new("icon-2.png"));
        assert_eq!(std::fs::read(dir.join("Icon.PNG")).unwrap(), b"old");
        std::fs::remove_file(dir.join("icon-2.png")).unwrap();
        std::fs::write(dir.join("Icon.PNG"), b"new").unwrap();
        assert_eq!(add(&src, &dir).unwrap(), Path::new("Icon.PNG"));
    }

    #[test]
    fn a_failed_copy_is_reported() {
        let t = temp();
        let src = file(&t.0.join("pictures"), "icon.png", b"new");
        let not_a_folder = file(&t.0, "profile", b"a file");
        assert!(add(&src, &not_a_folder).unwrap_err().contains("profile"));
        assert!(add(&t.0.join("gone.png"), &t.0).unwrap_err().contains("gone.png"));
    }
}
