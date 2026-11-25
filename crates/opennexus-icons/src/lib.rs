//! The built-in icon pack: Tabler outline icons (MIT, `icons/tabler/LICENSE`). Icons install as
//! white PNGs that the strip renderer tints, so the daemon needs no SVG support.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

mod pack;
pub use pack::{GROUPS, ICONS};

pub use resvg::tiny_skia::Pixmap;

/// Larger than any button icon (12–32 px): the renderer downsamples.
pub const PX: u32 = 64;

pub fn rasterize_pixmap(svg: &str, px: u32) -> Result<Pixmap, String> {
    use resvg::{tiny_skia, usvg};
    let svg = svg.replace("currentColor", "#ffffff");
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).map_err(|e| e.to_string())?;
    let mut pm = tiny_skia::Pixmap::new(px, px).ok_or("invalid icon size")?;
    let s = px as f32 / tree.size().width().max(tree.size().height());
    resvg::render(&tree, tiny_skia::Transform::from_scale(s, s), &mut pm.as_mut());
    Ok(pm)
}

pub fn rasterize(svg: &str, px: u32) -> Result<Vec<u8>, String> {
    rasterize_pixmap(svg, px)?.encode_png().map_err(|e| e.to_string())
}

pub fn file_name(id: &str) -> String {
    format!("icon-{id}.png")
}

/// Returns the path relative to `dir`.
pub fn install(id: &str, dir: &Path) -> Result<PathBuf, String> {
    let (_, _, _, svg) = ICONS
        .iter()
        .find(|(i, ..)| *i == id)
        .ok_or_else(|| format!("unknown icon {id}"))?;
    let png = rasterize(svg, PX)?;
    let name = PathBuf::from(file_name(id));
    let path = dir.join(&name);
    if std::fs::read(&path).ok().as_deref() != Some(png.as_slice()) {
        std::fs::write(&path, &png).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(name)
}

pub fn pack_id(path: &Path) -> Option<&'static str> {
    let stem = path.file_stem()?.to_str()?.strip_prefix("icon-")?;
    ICONS.iter().map(|(i, ..)| *i).find(|i| *i == stem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_rasterizes_to_visible_white_strokes() {
        for (id, ..) in ICONS {
            let svg = ICONS.iter().find(|(i, ..)| i == id).unwrap().3;
            let png = rasterize(svg, PX).unwrap_or_else(|e| panic!("{id}: {e}"));
            let pm = resvg::tiny_skia::Pixmap::decode_png(&png).unwrap();
            let ink = pm.pixels().iter().filter(|p| p.alpha() > 128).count();
            assert!(ink > 60, "{id}: only {ink} opaque pixels");
            assert!(
                pm.pixels()
                    .iter()
                    .all(|p| p.red() == p.alpha() && p.blue() == p.alpha()),
                "{id}: white only (premultiplied)"
            );
        }
        assert!(GROUPS.iter().all(|g| ICONS.iter().any(|i| i.2 == *g)));
    }

    #[test]
    fn install_writes_a_png_and_maps_back_to_its_id() {
        let tmp = opennexus_pack::TempDir::new(&std::env::temp_dir(), "icons-test").unwrap();
        let dir = tmp.0.clone();
        let rel = install("brand-steam", &dir).unwrap();
        assert_eq!(rel, Path::new("icon-brand-steam.png"));
        assert!(dir.join(&rel).is_file());
        assert_eq!(pack_id(&rel), Some("brand-steam"));
        assert_eq!(pack_id(Path::new("logo.png")), None);
        assert!(install("no-such-icon", &dir).is_err());
    }
}

#[cfg(test)]
mod default_profile {
    #[test]
    fn starter_icons_are_current() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../opennexus-core/defaults/icons");
        let profile = std::fs::read_to_string(dir.join("../profile.toml")).unwrap();
        let ids: Vec<&str> = profile
            .split("image = \"icon-")
            .skip(1)
            .filter_map(|s| s.split(".png\"").next())
            .collect();
        assert!(!ids.is_empty());
        let tmp = std::env::temp_dir().join(format!("opennexus-starter-icons-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        for id in ids {
            super::install(id, &tmp).unwrap();
            let fresh = std::fs::read(tmp.join(super::file_name(id))).unwrap();
            let shipped = dir.join(super::file_name(id));
            if std::env::var_os("UPDATE_ICONS").is_some() {
                std::fs::write(&shipped, &fresh).unwrap();
            } else {
                assert_eq!(
                    std::fs::read(&shipped).ok(),
                    Some(fresh),
                    "{id}: UPDATE_ICONS=1 cargo test -p opennexus-icons"
                );
            }
        }
        std::fs::remove_dir_all(tmp).ok();
    }
}
