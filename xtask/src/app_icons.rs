//! 16 and 32 px have their own drawings on whole pixels (24 px scales the 32 px one); larger sizes
//! come from the 1024 master, on the macOS icon grid. The tray glyph (`opennexusd/src/tray.rs`) and
//! the studio's sidebar mark (`opennexus-studio/src/app.rs`) draw the same mark in code.

use std::path::Path;

const SIZES: [u32; 9] = [16, 24, 32, 48, 64, 128, 256, 512, 1024];

type Rgb = [u8; 3];
const TILE: Rgb = [0x22, 0x22, 0x26];
const EDGE: Rgb = [0x3A, 0x3A, 0x40];
const INK: Rgb = [0xF2, 0xF2, 0xF7];
const TICK: Rgb = [0x5A, 0x5A, 0x60];
const CHIP: Rgb = [0xF2, 0xA9, 0x3B];

type RRect = (f64, f64, f64, f64, f64);

/// Colour, outer outline, and inner outline for a ring (`None` = solid).
struct Layer(Rgb, RRect, Option<RRect>);

/// Grid units across, then layers back to front.
struct Master(f64, &'static [Layer]);

const MASTER_1024: Master = Master(
    1024.0,
    &[
        Layer(EDGE, (96.0, 96.0, 928.0, 928.0, 189.0), None),
        Layer(TILE, (104.0, 104.0, 920.0, 920.0, 181.0), None),
        Layer(
            INK,
            (158.0, 454.0, 866.0, 650.0, 58.0),
            Some((186.0, 482.0, 838.0, 622.0, 30.0)),
        ),
        Layer(TICK, (281.0, 524.0, 289.0, 580.0, 4.0), None),
        Layer(TICK, (395.0, 524.0, 403.0, 580.0, 4.0), None),
        Layer(TICK, (735.0, 524.0, 743.0, 580.0, 4.0), None),
        Layer(TILE, (500.0, 352.0, 638.0, 572.0, 44.0), None),
        Layer(CHIP, (520.0, 372.0, 618.0, 552.0, 28.0), None),
    ],
);
const MASTER_32: Master = Master(
    32.0,
    &[
        Layer(EDGE, (2.0, 2.0, 30.0, 30.0, 6.5), None),
        Layer(TILE, (3.0, 3.0, 29.0, 29.0, 5.5), None),
        Layer(
            INK,
            (4.0, 15.0, 28.0, 23.0, 3.0),
            Some((6.0, 17.0, 26.0, 21.0, 1.0)),
        ),
        Layer(TILE, (14.0, 8.0, 22.0, 21.0, 2.0), None),
        Layer(CHIP, (15.0, 9.0, 21.0, 20.0, 1.5), None),
    ],
);
const MASTER_16: Master = Master(
    16.0,
    &[
        Layer(TILE, (0.0, 0.0, 16.0, 16.0, 3.5), None),
        Layer(
            INK,
            (1.0, 8.0, 15.0, 13.0, 2.0),
            Some((2.0, 9.0, 14.0, 12.0, 1.0)),
        ),
        Layer(TILE, (7.0, 3.0, 12.0, 10.5, 0.0), None),
        Layer(CHIP, (8.0, 4.0, 11.0, 10.0, 0.75), None),
    ],
);

fn master_for(size: u32) -> &'static Master {
    if size <= 16 {
        &MASTER_16
    } else if size <= 32 {
        &MASTER_32
    } else {
        &MASTER_1024
    }
}

fn inside(x: f64, y: f64, (x0, y0, x1, y1, r): RRect) -> bool {
    if !(x0 <= x && x <= x1 && y0 <= y && y <= y1) {
        return false;
    }
    let cx = x.max(x0 + r).min(x1 - r);
    let cy = y.max(y0 + r).min(y1 - r);
    (x - cx) * (x - cx) + (y - cy) * (y - cy) <= r * r
}

fn sample(layers: &[Layer], x: f64, y: f64) -> Option<Rgb> {
    layers
        .iter()
        .rev()
        .find(|Layer(_, outer, inner)| inside(x, y, *outer) && !inner.is_some_and(|i| inside(x, y, i)))
        .map(|l| l.0)
}

fn render(size: u32) -> Vec<u8> {
    let Master(units, layers) = master_for(size);
    let ss: u32 = if size <= 256 { 4 } else { 2 };
    let n = ss * ss;
    let k = units / f64::from(size);
    let mut out = vec![0u8; (size * size * 4) as usize];
    for py in 0..size {
        for px in 0..size {
            let mut acc = [0u32; 4];
            for sy in 0..ss {
                for sx in 0..ss {
                    let x = (f64::from(px) + (f64::from(sx) + 0.5) / f64::from(ss)) * k;
                    let y = (f64::from(py) + (f64::from(sy) + 0.5) / f64::from(ss)) * k;
                    if let Some(c) = sample(layers, x, y) {
                        acc[0] += u32::from(c[0]);
                        acc[1] += u32::from(c[1]);
                        acc[2] += u32::from(c[2]);
                        acc[3] += 1;
                    }
                }
            }
            // Straight alpha: average the covered samples only.
            if let Some(hits) = std::num::NonZeroU32::new(acc[3]) {
                let i = ((py * size + px) * 4) as usize;
                out[i..i + 4].copy_from_slice(&[
                    (acc[0] / hits) as u8,
                    (acc[1] / hits) as u8,
                    (acc[2] / hits) as u8,
                    (255 * acc[3] / n) as u8,
                ]);
            }
        }
    }
    out
}

fn write_png(path: &Path, size: u32, rgba: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), size, size);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::High);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())
}

fn num(v: f64) -> String {
    format!("{v}")
}

fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn svg() -> String {
    let mut s = String::from(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="1024" height="1024">"#,
    );
    for Layer(colour, (x0, y0, x1, y1, r), inner) in MASTER_1024.1 {
        match inner {
            Some((ix0, ..)) => {
                let sw = ix0 - x0;
                s += &format!(
                    r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" fill="none" stroke="{}" stroke-width="{}"/>"#,
                    num(x0 + sw / 2.0),
                    num(y0 + sw / 2.0),
                    num(x1 - x0 - sw),
                    num(y1 - y0 - sw),
                    num(r - sw / 2.0),
                    hex(*colour),
                    num(sw)
                );
            }
            None => {
                s += &format!(
                    r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" fill="{}"/>"#,
                    num(*x0),
                    num(*y0),
                    num(x1 - x0),
                    num(y1 - y0),
                    num(*r),
                    hex(*colour)
                );
            }
        }
    }
    s + "</svg>\n"
}

pub fn write(root: &Path) -> Result<(), String> {
    let dir = root.join("packaging/icons");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for size in SIZES {
        write_png(&dir.join(format!("icon-{size}.png")), size, &render(size))?;
    }
    std::fs::write(dir.join("icon.svg"), svg()).map_err(|e| e.to_string())?;
    println!(
        "wrote icon-{{{}}}.png and icon.svg to {}",
        SIZES.map(|s| s.to_string()).join(","),
        dir.display()
    );
    Ok(())
}
