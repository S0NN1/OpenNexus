use std::collections::VecDeque;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::Duration;

use opennexus_protocol as p;

use crate::{Display, Result, TouchEvent};

#[derive(Debug, Default)]
pub struct MockDisplay {
    out_dir: Option<PathBuf>,
    pub frame: Vec<u8>,
    pub frames: usize,
    pub brightness: Option<u8>,
    pub events: VecDeque<TouchEvent>,
}

impl MockDisplay {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_png_dir(dir: impl Into<PathBuf>) -> Result<Self> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;
        Ok(Self {
            out_dir: Some(dir),
            ..Self::default()
        })
    }
}

impl Display for MockDisplay {
    fn push_frame(&mut self, rgb: &[u8]) -> Result<()> {
        // Run the real encoder too, so length/format errors surface in tests.
        p::frame_packets(&p::rgb_to_device_pixels(rgb)?)?.for_each(drop);
        self.frame = rgb.to_vec();
        if let Some(dir) = &self.out_dir {
            write_png(&dir.join(format!("frame-{:04}.png", self.frames)), rgb)?;
        }
        self.frames += 1;
        Ok(())
    }

    fn set_brightness(&mut self, percent: u8) -> Result<()> {
        p::brightness_packet(percent)?;
        self.brightness = Some(percent);
        Ok(())
    }

    fn fill(&mut self, rgb: [u8; 3]) -> Result<()> {
        self.frame = rgb.repeat(p::WIDTH * p::HEIGHT);
        Ok(())
    }

    /// An empty queue waits for `timeout` like the real device, so callers' loops don't spin.
    fn poll_event(&mut self, timeout: Duration) -> Result<Option<TouchEvent>> {
        let ev = self.events.pop_front();
        if ev.is_none() && !timeout.is_zero() {
            std::thread::sleep(timeout);
        }
        Ok(ev)
    }
}

pub fn write_png(path: &Path, rgb: &[u8]) -> Result<()> {
    let mut enc = png::Encoder::new(
        BufWriter::new(File::create(path)?),
        p::WIDTH as u32,
        p::HEIGHT as u32,
    );
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .and_then(|mut w| w.write_image_data(rgb))
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_records_frames_and_events() {
        let tmp = opennexus_pack::TempDir::new(&std::env::temp_dir(), "mock-test").unwrap();
        let dir = tmp.0.clone();
        let mut m = MockDisplay::with_png_dir(&dir).unwrap();
        m.push_frame(&vec![7u8; p::RGB_BYTES]).unwrap();
        assert!(m.push_frame(&[0u8; 3]).is_err());
        assert_eq!(m.frames, 1);
        assert!(dir.join("frame-0000.png").exists());
        assert!(m.set_brightness(101).is_err());
        m.events.push_back(TouchEvent { pressed: true, x: 5 });
        assert_eq!(
            m.poll_event(Duration::ZERO).unwrap(),
            Some(TouchEvent { pressed: true, x: 5 })
        );
        assert_eq!(m.poll_event(Duration::ZERO).unwrap(), None);
    }
}
