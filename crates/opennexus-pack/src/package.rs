//! Installs are staged next to the destination and swapped in with a rename, so a failed install
//! never leaves a half-written plugin behind.

use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use crate::Manifest;

pub const MAX_UNPACKED: u64 = 64 << 20;
pub const MAX_ENTRIES: usize = 2000;

#[derive(Debug, Clone)]
pub struct Installed {
    pub manifest: Manifest,
    pub dir: PathBuf,
    /// Version of the copy this replaced; `None` for a first install.
    pub replaced: Option<String>,
}

/// Ids become folder names.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

pub fn extract(zip: &Path, dest: &Path) -> Result<(), String> {
    let file = fs::File::open(zip).map_err(|e| format!("{}: {e}", zip.display()))?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| format!("not a valid zip file: {e}"))?;
    if archive.len() > MAX_ENTRIES {
        return Err(format!(
            "archive has {} entries (limit {MAX_ENTRIES})",
            archive.len()
        ));
    }
    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let mut total = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let rel = entry
            .enclosed_name()
            .filter(|p| p.components().all(|c| matches!(c, Component::Normal(_))))
            .ok_or_else(|| "archive contains an unsafe path".to_string())?;
        let out = dest.join(&rel);
        if entry.is_dir() {
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        // Count what is actually written, not the declared size, which can lie.
        let budget = MAX_UNPACKED.saturating_sub(total);
        let mut f = fs::File::create(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        let n = std::io::copy(&mut (&mut entry).take(budget + 1), &mut f).map_err(|e| e.to_string())?;
        total += n;
        if total > MAX_UNPACKED {
            return Err(format!("archive unpacks to more than {} MB", MAX_UNPACKED >> 20));
        }
    }
    Ok(())
}

/// `files`: archive path → source file.
pub fn create_zip(dest: &Path, files: &[(String, PathBuf)]) -> Result<(), String> {
    let mut bytes = Vec::with_capacity(files.len());
    for (name, src) in files {
        bytes.push((
            name,
            fs::read(src).map_err(|e| format!("{}: {e}", src.display()))?,
        ));
    }
    write_zip(dest, bytes.iter().map(|(n, b)| (n.as_str(), b.as_slice())))
}

/// Goes through a temporary file, so a crash or a full disk never leaves `path` half-written.
pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let result = fs::write(&tmp, data).and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub fn write_zip<'a>(
    dest: &Path,
    entries: impl IntoIterator<Item = (&'a str, &'a [u8])>,
) -> Result<(), String> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in entries {
        w.start_file(name, opts).map_err(|e| e.to_string())?;
        w.write_all(data).map_err(|e| e.to_string())?;
    }
    let bytes = w.finish().map_err(|e| e.to_string())?.into_inner();
    write_atomic(dest, &bytes).map_err(|e| format!("{}: {e}", dest.display()))
}

pub fn inspect(src: &Path) -> Result<Manifest, String> {
    if src.is_dir() {
        let (m, _) = check_dir(src)?;
        return Ok(m);
    }
    let staging = TempDir::new(&std::env::temp_dir(), "inspect")?;
    extract(src, &staging.0)?;
    let root = package_root(&staging.0)?;
    check_dir(&root).map(|(m, _)| m)
}

/// Replaces an older copy. Ids in `reserved` (the bundled plugins) are refused.
pub fn install(src: &Path, plugins_dir: &Path, reserved: &[&str]) -> Result<Installed, String> {
    fs::create_dir_all(plugins_dir).map_err(|e| format!("{}: {e}", plugins_dir.display()))?;
    // Stage inside plugins_dir so the final step is a same-volume rename. The leading dot
    // keeps the host from loading it (no plugin.toml at the top level until the swap).
    let staging = TempDir::new(plugins_dir, "install")?;
    if src.is_dir() {
        copy_dir(src, &staging.0.join("pkg"))?;
    } else {
        extract(src, &staging.0.join("pkg"))?;
    }
    let root = package_root(&staging.0.join("pkg"))?;
    let (manifest, _) = check_dir(&root)?;
    if reserved.contains(&manifest.id.as_str()) {
        return Err(format!(
            "\"{}\" is the id of a built-in plugin; give the plugin its own id",
            manifest.id
        ));
    }
    let dest = plugins_dir.join(&manifest.id);
    let replaced = fs::read_to_string(dest.join("plugin.toml"))
        .ok()
        .and_then(|t| Manifest::parse(&t).ok())
        .map(|m| m.version);
    let old = staging.0.join("old");
    if dest.exists() {
        fs::rename(&dest, &old).map_err(|e| format!("cannot replace {}: {e}", dest.display()))?;
    }
    if let Err(e) = fs::rename(&root, &dest) {
        let failed = format!("cannot install into {}: {e}", dest.display());
        return Err(match restore_previous(&old, &dest, plugins_dir) {
            Ok(()) => failed,
            Err(kept) => {
                if kept.starts_with(&staging.0) {
                    // Dropping it would delete the only copy of the previous version.
                    std::mem::forget(staging);
                }
                format!("{failed}; the previous version is kept at {}", kept.display())
            }
        });
    }
    Ok(Installed {
        manifest,
        dir: dest,
        replaced,
    })
}

/// Put the replaced plugin back after a failed install. `old` lives in the staging folder,
/// which is deleted on return, so when it cannot go back to `dest` it is moved beside the
/// plugins instead (a dot-folder the host doesn't load) and that path is the error.
fn restore_previous(old: &Path, dest: &Path, plugins_dir: &Path) -> Result<(), PathBuf> {
    if !old.exists() || fs::rename(old, dest).is_ok() {
        return Ok(());
    }
    let name = dest
        .file_name()
        .map_or_else(Default::default, |n| n.to_string_lossy().into_owned());
    let kept = plugins_dir.join(format!(".previous-{name}"));
    match fs::rename(old, &kept) {
        Ok(()) => Err(kept),
        Err(_) => Err(old.to_path_buf()),
    }
}

pub fn uninstall(plugins_dir: &Path, id: &str) -> Result<(), String> {
    if !valid_id(id) {
        return Err(format!("invalid plugin id {id:?}"));
    }
    let dir = plugins_dir.join(id);
    fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))
}

pub fn package(dir: &Path, dest: &Path) -> Result<Manifest, String> {
    let (manifest, files) = check_dir(dir)?;
    let entries: Vec<(String, PathBuf)> = files
        .into_iter()
        .map(|rel| {
            let name = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            (name, dir.join(rel))
        })
        .collect();
    create_zip(dest, &entries)?;
    Ok(manifest)
}

fn package_root(dir: &Path) -> Result<PathBuf, String> {
    if dir.join("plugin.toml").is_file() {
        return Ok(dir.into());
    }
    let subdirs: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    match subdirs.as_slice() {
        [one] if one.join("plugin.toml").is_file() => Ok(one.clone()),
        _ => Err("no plugin.toml found in the package".into()),
    }
}

fn check_dir(dir: &Path) -> Result<(Manifest, Vec<PathBuf>), String> {
    let text = fs::read_to_string(dir.join("plugin.toml"))
        .map_err(|_| "no plugin.toml found in the package".to_string())?;
    let manifest = Manifest::parse(&text)?;
    if !valid_id(&manifest.id) {
        return Err(format!(
            "plugin id {:?} must use only lowercase letters, digits, '-' and '_'",
            manifest.id
        ));
    }
    if !(1..=6).contains(&manifest.min_slots) || !(manifest.min_slots..=6).contains(&manifest.max_slots) {
        return Err("min_slots/max_slots must be within 1..=6".into());
    }
    let wasm = dir.join("plugin.wasm");
    let head = fs::File::open(&wasm)
        .and_then(|mut f| {
            let mut b = [0u8; 8];
            f.read_exact(&mut b).map(|_| b)
        })
        .map_err(|_| "the package has no plugin.wasm".to_string())?;
    // "\0asm", then version 0x0d + layer 1: a component, not a core module.
    if &head[..4] != b"\0asm" {
        return Err("plugin.wasm is not a WebAssembly file".into());
    }
    if head[6..8] != [1, 0] {
        return Err("plugin.wasm is a core module; build it as a component (cargo xtask plugins)".into());
    }
    let mut files = Vec::new();
    walk(dir, Path::new(""), &mut files)?;
    Ok((manifest, files))
}

fn walk(base: &Path, rel: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let mut entries: Vec<_> = fs::read_dir(base.join(rel))
        .map_err(|e| e.to_string())?
        .flatten()
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let r = rel.join(e.file_name());
        let ty = e.file_type().map_err(|e| e.to_string())?;
        if ty.is_dir() {
            walk(base, &r, out)?;
        } else if ty.is_file() {
            out.push(r);
        }
        // Symlinks are skipped: a package carries only its own files.
    }
    Ok(())
}

pub fn copy_dir(src: &Path, dest: &Path) -> Result<(), String> {
    let mut files = Vec::new();
    walk(src, Path::new(""), &mut files)?;
    for rel in files {
        let to = dest.join(&rel);
        if let Some(p) = to.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        fs::copy(src.join(&rel), &to).map_err(|e| format!("{}: {e}", rel.display()))?;
    }
    Ok(())
}

#[derive(Debug)]
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(parent: &Path, tag: &str) -> Result<Self, String> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let dir = parent.join(format!(
            ".opennexus-{tag}-{}-{nanos}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Self(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = "id = \"hello\"\nname = \"Hello\"\nversion = \"1.0.0\"\napi = \"0.1\"\n";
    const COMPONENT: &[u8] = b"\0asm\x0d\0\x01\0";

    fn plugin_dir(parent: &Path, manifest: &str, wasm: &[u8]) -> PathBuf {
        let d = parent.join("src-plugin");
        fs::create_dir_all(d.join("assets")).unwrap();
        fs::write(d.join("plugin.toml"), manifest).unwrap();
        fs::write(d.join("plugin.wasm"), wasm).unwrap();
        fs::write(d.join("assets/logo.png"), b"png").unwrap();
        d
    }

    #[test]
    fn package_then_install_and_upgrade() {
        let t = TempDir::new(&std::env::temp_dir(), "test").unwrap();
        let src = plugin_dir(&t.0, MANIFEST, COMPONENT);
        let onx = t.0.join("hello.onx");
        assert_eq!(package(&src, &onx).unwrap().id, "hello");
        assert_eq!(inspect(&onx).unwrap().name, "Hello");

        let plugins = t.0.join("plugins");
        let got = install(&onx, &plugins, &["clock"]).unwrap();
        assert_eq!(got.replaced, None);
        assert!(plugins.join("hello/plugin.wasm").is_file());
        assert!(plugins.join("hello/assets/logo.png").is_file());

        fs::write(src.join("plugin.toml"), MANIFEST.replace("1.0.0", "1.1.0")).unwrap();
        let got = install(&src, &plugins, &[]).unwrap();
        assert_eq!(got.replaced.as_deref(), Some("1.0.0"));
        assert_eq!(got.manifest.version, "1.1.0");
        let left: Vec<_> = fs::read_dir(&plugins)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(left, vec![std::ffi::OsString::from("hello")]);

        uninstall(&plugins, "hello").unwrap();
        assert!(!plugins.join("hello").exists());
    }

    #[test]
    fn nested_top_level_folder_is_accepted() {
        let t = TempDir::new(&std::env::temp_dir(), "test").unwrap();
        let onx = t.0.join("nested.onx");
        write_zip(
            &onx,
            [
                ("hello/plugin.toml", MANIFEST.as_bytes()),
                ("hello/plugin.wasm", COMPONENT),
            ],
        )
        .unwrap();
        let got = install(&onx, &t.0.join("plugins"), &[]).unwrap();
        assert_eq!(got.manifest.id, "hello");
    }

    #[test]
    fn rejects_bad_packages() {
        let t = TempDir::new(&std::env::temp_dir(), "test").unwrap();
        let plugins = t.0.join("plugins");
        let check = |name: &str, entries: &[(&str, &[u8])], reserved: &[&str]| {
            let onx = t.0.join(name);
            write_zip(&onx, entries.iter().copied()).unwrap();
            install(&onx, &plugins, reserved).unwrap_err()
        };
        let m = MANIFEST.as_bytes();
        assert!(check("a.onx", &[("plugin.wasm", COMPONENT)], &[]).contains("plugin.toml"));
        assert!(check("b.onx", &[("plugin.toml", m)], &[]).contains("plugin.wasm"));
        assert!(
            check(
                "c.onx",
                &[("plugin.toml", m), ("plugin.wasm", b"\0asm\x01\0\0\0")],
                &[]
            )
            .contains("core module")
        );
        assert!(
            check(
                "d.onx",
                &[("plugin.toml", m), ("plugin.wasm", COMPONENT)],
                &["hello"]
            )
            .contains("built-in")
        );
        let bad_id = MANIFEST.replace("hello", "../evil");
        assert!(
            check(
                "e.onx",
                &[("plugin.toml", bad_id.as_bytes()), ("plugin.wasm", COMPONENT)],
                &[]
            )
            .contains("id")
        );
        let future = MANIFEST.replace("0.1", "9.0");
        assert!(
            check(
                "f.onx",
                &[("plugin.toml", future.as_bytes()), ("plugin.wasm", COMPONENT)],
                &[]
            )
            .contains("API")
        );
        assert!(check("g.onx", &[("../escape.txt", b"x")], &[]).contains("unsafe path"));
        assert!(!plugins.join("hello").exists(), "nothing was installed");
        let left = fs::read_dir(&plugins).map(|d| d.count()).unwrap_or(0);
        assert_eq!(left, 0, "failed installs leave no staging folders");
    }

    #[test]
    fn a_failed_rollback_keeps_the_previous_version() {
        let t = TempDir::new(&std::env::temp_dir(), "test").unwrap();
        let old = t.0.join("staging/old");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("plugin.toml"), MANIFEST).unwrap();
        let dest = t.0.join("hello");
        fs::create_dir_all(&dest).unwrap();
        fs::write(dest.join("half-written"), b"x").unwrap();
        let kept = restore_previous(&old, &dest, &t.0).unwrap_err();
        assert_eq!(kept, t.0.join(".previous-hello"));
        assert_eq!(fs::read_to_string(kept.join("plugin.toml")).unwrap(), MANIFEST);
    }

    #[test]
    fn extraction_is_size_capped() {
        let t = TempDir::new(&std::env::temp_dir(), "test").unwrap();
        let zip = t.0.join("bomb.zip");
        let big = vec![0u8; (MAX_UNPACKED + 1) as usize];
        write_zip(&zip, [("big.bin", big.as_slice())]).unwrap();
        assert!(extract(&zip, &t.0.join("out")).unwrap_err().contains("more than"));
    }
}
