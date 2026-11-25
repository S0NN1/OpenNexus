//! `plugins` writes `target/plugins/<id>/`, the layout opennexusd loads, and `target/onx/<id>.onx`,
//! the format the studio installs.

use std::path::{Path, PathBuf};

mod app_icons;
mod demo;
mod vendor_icons;
use std::process::{Command, ExitCode};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("plugins") => match build_plugins() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("xtask: {e}");
                ExitCode::FAILURE
            }
        },
        Some("demo-config") => match std::env::args().nth(2) {
            Some(dir) => match demo::write(Path::new(&dir)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("xtask: {e}");
                    ExitCode::FAILURE
                }
            },
            None => {
                eprintln!("usage: cargo xtask demo-config <dir>");
                ExitCode::from(2)
            }
        },
        Some("app-icons") => report(app_icons::write(&root())),
        Some("vendor-icons") => match std::env::args().nth(2) {
            Some(pkg) => report(vendor_icons::vendor(&root(), Path::new(&pkg))),
            None => {
                eprintln!("usage: cargo xtask vendor-icons <unpacked @tabler/icons package>");
                ExitCode::from(2)
            }
        },
        _ => {
            eprintln!("usage: cargo xtask plugins | demo-config <dir> | app-icons | vendor-icons <package>");
            ExitCode::from(2)
        }
    }
}

fn report(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}

fn build_plugins() -> Result<(), String> {
    build_dir("plugins", "target/plugins", Some("target/onx"))?;
    build_dir("tests/plugins", "target/test-plugins", None)
}

fn build_dir(src: &str, dest: &str, onx: Option<&str>) -> Result<(), String> {
    let root = root();
    let mut plugins: Vec<PathBuf> = std::fs::read_dir(root.join(src))
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("Cargo.toml").is_file() && p.join("plugin.toml").is_file())
        .collect();
    plugins.sort();
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    for dir in plugins {
        let manifest = std::fs::read_to_string(dir.join("plugin.toml")).map_err(|e| e.to_string())?;
        let manifest = manifest.trim_start_matches('\u{feff}').to_string();
        let id = opennexus_pack::Manifest::parse(&manifest)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .id;
        let krate = format!("opennexus-plugin-{}", dir.file_name().unwrap().to_string_lossy());
        let status = Command::new(&cargo)
            .current_dir(&root)
            .args([
                "build",
                "-q",
                "--release",
                "--target",
                "wasm32-unknown-unknown",
                "-p",
                &krate,
            ])
            .status()
            .map_err(|e| e.to_string())?;
        if !status.success() {
            return Err(format!("building {krate} failed"));
        }
        let core = root
            .join("target/wasm32-unknown-unknown/release")
            .join(format!("{}.wasm", krate.replace('-', "_")));
        let bytes = std::fs::read(&core).map_err(|e| format!("{}: {e}", core.display()))?;
        let component = wit_component::ComponentEncoder::default()
            .module(&bytes)
            .and_then(|enc| enc.validate(true).encode())
            .map_err(|e| format!("{krate}: componentize: {e:#}"))?;
        let out = root.join(dest).join(&id);
        // Start clean so removed assets don't linger in the folder or the package.
        let _ = std::fs::remove_dir_all(&out);
        std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        std::fs::write(out.join("plugin.wasm"), &component).map_err(|e| e.to_string())?;
        std::fs::write(out.join("plugin.toml"), &manifest).map_err(|e| e.to_string())?;
        if dir.join("assets").is_dir() {
            opennexus_pack::copy_dir(&dir.join("assets"), &out.join("assets"))?;
        }
        println!("plugin {id}: {} KiB → {}", component.len() / 1024, out.display());
        if let Some(onx) = onx {
            let onx_dir = root.join(onx);
            std::fs::create_dir_all(&onx_dir).map_err(|e| e.to_string())?;
            let path = onx_dir.join(format!("{id}.onx"));
            opennexus_pack::package(&out, &path)?;
            println!("        packed {}", path.display());
        }
    }
    Ok(())
}
