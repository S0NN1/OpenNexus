use std::path::Path;

use tiny_skia::{IntSize, Pixmap};

/// Tolerates anti-aliasing drift: up to 0.5% of pixels may be off by more than 8 levels.
pub fn assert_snapshot(path: &Path, pm: &Pixmap) {
    let update = std::env::var_os("UPDATE_SNAPSHOTS").is_some();
    if update || !path.exists() {
        pm.save_png(path).unwrap();
        assert!(
            update,
            "created missing snapshot {}; review it and re-run",
            path.display()
        );
        return;
    }
    let golden = Pixmap::load_png(path).unwrap();
    assert_eq!(
        (golden.width(), golden.height()),
        (pm.width(), pm.height()),
        "{}",
        path.display()
    );
    let bad = golden
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(pm.data().as_chunks::<4>().0)
        .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 8))
        .count();
    let limit = (pm.width() * pm.height()) as usize / 200;
    if bad > limit {
        let actual = path.with_extension("png.new");
        pm.save_png(&actual).unwrap();
        panic!(
            "{}: {bad} pixels differ (limit {limit}); wrote {}",
            path.display(),
            actual.display()
        );
    }
}

pub fn stack(rows: &[Pixmap]) -> Pixmap {
    let width = rows[0].width();
    assert!(rows.iter().all(|r| r.width() == width), "rows must share a width");
    let data: Vec<u8> = rows.iter().flat_map(|r| r.data().iter().copied()).collect();
    let height = rows.iter().map(Pixmap::height).sum();
    Pixmap::from_vec(data, IntSize::from_wh(width, height).unwrap()).unwrap()
}
