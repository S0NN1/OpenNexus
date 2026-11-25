//! Animations are decoded once, each frame scaled to the strip as it is decoded, so a large source
//! never sits in memory whole. One longer than [`MAX_FRAMES`] shows its first frame only.

use std::io::{BufReader, Seek};
use std::path::Path;
use std::time::Duration;

use image::codecs::gif::GifDecoder;
use image::codecs::png::PngDecoder;
use image::codecs::webp::WebPDecoder;
use image::imageops::FilterType;
use image::{AnimationDecoder, DynamicImage, Frames, RgbaImage};
use tiny_skia::Pixmap;

use crate::{HEIGHT, WIDTH};

/// Budget for all frames of one animation: about 136 frames, 4.5 s at 30 fps.
pub const MAX_BYTES: usize = 16 << 20;
const FRAME_BYTES: usize = (WIDTH * HEIGHT * 4) as usize;
pub const MAX_FRAMES: usize = MAX_BYTES / FRAME_BYTES;
const _: () = assert!(MAX_FRAMES * FRAME_BYTES <= MAX_BYTES && MAX_FRAMES > 100);

#[derive(Debug, Clone)]
pub enum Backdrop {
    Still(Pixmap),
    Animated(Animation),
}

#[derive(Debug, Clone)]
pub struct Animation {
    frames: Vec<(Pixmap, Duration)>,
    total: Duration,
}

impl Animation {
    /// Loops. The duration is how long until the next frame.
    pub fn at(&self, t: Duration) -> (&Pixmap, Duration) {
        let mut left = Duration::from_nanos((t.as_nanos() % self.total.as_nanos().max(1)) as u64);
        for (pm, d) in &self.frames {
            if left < *d {
                return (pm, *d - left);
            }
            left -= *d;
        }
        let (pm, d) = &self.frames[0];
        (pm, *d)
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    pub fn duration(&self) -> Duration {
        self.total
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Info {
    /// 1 for a still image, or an animation over the limit.
    pub frames: usize,
    /// One loop; zero for a still image.
    pub duration: Duration,
    pub over_limit: bool,
}

fn is_ext(path: &Path, exts: &[&str]) -> bool {
    path.extension()
        .and_then(|x| x.to_str())
        .is_some_and(|x| exts.iter().any(|e| x.eq_ignore_ascii_case(e)))
}

pub const EXTENSIONS: &[&str] = &["png", "apng", "gif", "webp"];

/// The bool is true when an animation was cut to its first frame for being over the limit.
pub fn load(path: &Path) -> Result<(Backdrop, bool), String> {
    let open = || {
        std::fs::File::open(path)
            .map(BufReader::new)
            .map_err(|e| e.to_string())
    };
    let err = |e: image::ImageError| e.to_string();
    if is_ext(path, &["gif"]) {
        let d = GifDecoder::new(open()?).map_err(err)?;
        frames(d.into_frames())
    } else if is_ext(path, &["webp"]) {
        let d = WebPDecoder::new(open()?).map_err(err)?;
        if d.has_animation() {
            frames(d.into_frames())
        } else {
            still(DynamicImage::from_decoder(d).map_err(err)?.to_rgba8())
        }
    } else {
        // A plain PNG loads exactly as button images do.
        let mut r = open()?;
        let apng = PngDecoder::new(&mut r).and_then(|d| d.is_apng()).unwrap_or(false);
        if apng {
            r.rewind().map_err(|e| e.to_string())?;
            let d = PngDecoder::new(r).map_err(err)?;
            frames(d.apng().map_err(err)?.into_frames())
        } else {
            Pixmap::load_png(path)
                .map(|p| (Backdrop::Still(p), false))
                .map_err(|e| e.to_string())
        }
    }
}

pub fn info(path: &Path) -> Result<Info, String> {
    let (b, over_limit) = load(path)?;
    Ok(match b {
        Backdrop::Still(_) => Info {
            frames: 1,
            duration: Duration::ZERO,
            over_limit,
        },
        Backdrop::Animated(a) => Info {
            frames: a.frame_count(),
            duration: a.duration(),
            over_limit,
        },
    })
}

fn still(img: RgbaImage) -> Result<(Backdrop, bool), String> {
    crate::rgba_pixmap(img.width(), img.height(), img.as_raw())
        .map(|p| (Backdrop::Still(p), false))
        .ok_or_else(|| "empty image".to_string())
}

/// A frame delay as browsers treat it: 0–10 ms means 100 ms.
fn delay(d: image::Delay) -> Duration {
    let (n, den) = d.numer_denom_ms();
    let ms = f64::from(n) / f64::from(den.max(1));
    if ms <= 10.0 {
        Duration::from_millis(100)
    } else {
        Duration::from_secs_f64(ms / 1000.0)
    }
}

fn strip_sized(img: &RgbaImage) -> Option<Pixmap> {
    let (w, h) = (img.width().max(1), img.height().max(1));
    let s = (WIDTH as f32 / w as f32).max(HEIGHT as f32 / h as f32);
    let (cw, ch) = (
        ((WIDTH as f32 / s).round() as u32).clamp(1, w),
        ((HEIGHT as f32 / s).round() as u32).clamp(1, h),
    );
    let crop = image::imageops::crop_imm(img, (w - cw) / 2, (h - ch) / 2, cw, ch).to_image();
    let out = image::imageops::resize(&crop, WIDTH, HEIGHT, FilterType::Triangle);
    crate::rgba_pixmap(WIDTH, HEIGHT, out.as_raw())
}

fn frames(it: Frames<'_>) -> Result<(Backdrop, bool), String> {
    let mut out = Vec::new();
    let mut over = false;
    for f in it {
        let f = f.map_err(|e| e.to_string())?;
        if out.len() == MAX_FRAMES {
            over = true;
            break;
        }
        let d = delay(f.delay());
        let pm = strip_sized(f.buffer()).ok_or("empty frame")?;
        out.push((pm, d));
    }
    if over {
        out.truncate(1);
    }
    match out.len() {
        0 => Err("no frames".into()),
        1 => {
            let (pm, _) = out.pop().expect("one frame");
            Ok((Backdrop::Still(pm), over))
        }
        _ => {
            let total = out.iter().map(|(_, d)| *d).sum();
            Ok((Backdrop::Animated(Animation { frames: out, total }), false))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::{Delay, Frame, Rgba};

    pub(crate) fn gif(path: &Path, n: usize, ms: u32, w: u32, h: u32) {
        let colours = [[255, 0, 0], [0, 255, 0], [0, 0, 255]];
        let f = std::fs::File::create(path).unwrap();
        let mut enc = GifEncoder::new_with_speed(f, 30);
        enc.set_repeat(Repeat::Infinite).unwrap();
        for i in 0..n {
            let [r, g, b] = colours[i % 3];
            let img = RgbaImage::from_pixel(w, h, Rgba([r, g, b, 255]));
            enc.encode_frame(Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(ms, 1)))
                .unwrap();
        }
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("opennexus-backdrop-{}-{name}", std::process::id()))
    }

    #[test]
    fn gif_frames_are_strip_sized_and_timed() {
        let p = tmp("three.gif");
        gif(&p, 3, 50, 64, 16);
        let (b, over) = load(&p).unwrap();
        assert!(!over);
        let Backdrop::Animated(a) = b else {
            panic!("three frames animate")
        };
        assert_eq!(a.frame_count(), 3);
        assert_eq!(a.duration(), Duration::from_millis(150));
        let red = |pm: &Pixmap| pm.pixel(320, 24).unwrap().red();
        let (f0, left) = a.at(Duration::from_millis(20));
        assert_eq!((f0.width(), f0.height()), (WIDTH, HEIGHT));
        assert_eq!(left, Duration::from_millis(30));
        assert!(red(f0) > 200);
        let (f1, _) = a.at(Duration::from_millis(60));
        assert!(red(f1) < 50 && f1.pixel(320, 24).unwrap().green() > 200);
        let (again, _) = a.at(Duration::from_millis(170));
        assert_eq!(again.data(), f0.data());
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn too_long_animations_show_their_first_frame() {
        let p = tmp("long.gif");
        gif(&p, MAX_FRAMES + 1, 40, 8, 8);
        let i = info(&p).unwrap();
        assert_eq!((i.frames, i.over_limit), (1, true));
        let p2 = tmp("fits.gif");
        gif(&p2, MAX_FRAMES, 40, 8, 8);
        let i = info(&p2).unwrap();
        assert_eq!((i.frames, i.over_limit), (MAX_FRAMES, false));
        std::fs::remove_file(p).ok();
        std::fs::remove_file(p2).ok();
    }

    #[test]
    fn zero_delays_play_at_ten_fps() {
        assert_eq!(
            delay(Delay::from_numer_denom_ms(0, 1)),
            Duration::from_millis(100)
        );
        assert_eq!(
            delay(Delay::from_numer_denom_ms(40, 1)),
            Duration::from_millis(40)
        );
    }
}
