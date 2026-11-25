//! `docs/protocol.md` has the evidence for every constant here, `docs/device-commands.md` the
//! payloads.

#![forbid(unsafe_code)]

use std::fmt;

pub const VID: u16 = 0x1B1C;
pub const PID: u16 = 0x1B8E;
/// The vendor SDK only opens interface 0.
pub const INTERFACE: i32 = 0;

pub const WIDTH: usize = 640;
pub const HEIGHT: usize = 48;
pub const SLOTS: usize = 6;

/// Includes the report id.
pub const FEATURE_LEN: usize = 0x20;
/// Includes the report id.
pub const OUTPUT_LEN: usize = 0x400;
/// What the Windows HID caps report.
pub const INPUT_LEN: usize = 512;
pub const OUTPUT_HDR: usize = 8;
pub const CHUNK: usize = 0x3F8;
/// 4 bytes per pixel: B, G, R, 0xFF.
pub const FRAME_BYTES: usize = WIDTH * HEIGHT * 4;
pub const FRAME_PACKETS: usize = FRAME_BYTES.div_ceil(CHUNK);
pub const RGB_BYTES: usize = WIDTH * HEIGHT * 3;

pub const FEAT_SET: u8 = 0x03;
pub const FEAT_FIRMWARE: u8 = 0x05;
/// A secondary component's version string.
pub const FEAT_FIRMWARE2: u8 = 0x06;
pub const FEAT_GEOMETRY: u8 = 0x09;
/// Byte 1 becomes non-zero once the boot animation has finished.
pub const FEAT_ANIM_DONE: u8 = 0x0C;

const CMD_BRIGHTNESS: u8 = 0x01;
const CMD_FILL: u8 = 0x04;
const CMD_SHOW_LOGO: u8 = 0x06;
const CMD_HOST_MODE: u8 = 0x0F;
const CMD_CONFIGURED: u8 = 0x10;

pub const OUT_REPORT: u8 = 0x02;
pub const OUT_FULL_IMAGE: u8 = 0x05;

pub const IN_REPORT: u8 = 0x01;
pub const EVENT_TOUCH: u8 = 0x02;

pub type FeatureReport = [u8; FEATURE_LEN];
pub type OutputReport = [u8; OUTPUT_LEN];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    BrightnessOutOfRange(u8),
    BadLength {
        what: &'static str,
        expected: usize,
        got: usize,
    },
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BrightnessOutOfRange(b) => write!(f, "brightness {b} out of range 0..=100"),
            Self::BadLength { what, expected, got } => {
                write!(f, "{what}: expected {expected} bytes, got {got}")
            }
        }
    }
}

impl std::error::Error for ProtocolError {}

fn feature(body: &[u8]) -> FeatureReport {
    let mut pkt = [0u8; FEATURE_LEN];
    pkt[..body.len()].copy_from_slice(body);
    pkt
}

pub fn brightness_packet(percent: u8) -> Result<FeatureReport, ProtocolError> {
    if percent > 100 {
        return Err(ProtocolError::BrightnessOutOfRange(percent));
    }
    Ok(feature(&[FEAT_SET, CMD_BRIGHTNESS, percent]))
}

/// iCUE's "Pow" brightness curve (docs/protocol.md section 3).
pub fn icue_level_to_raw(level: u8) -> u8 {
    let raw = 2f64.powf(f64::from(level) / 15.0) as u32;
    raw.min(100) as u8
}

pub fn fill_packet([r, g, b]: [u8; 3]) -> FeatureReport {
    feature(&[FEAT_SET, CMD_FILL, r, g, b])
}

pub fn host_mode_packet() -> FeatureReport {
    feature(&[FEAT_SET, CMD_HOST_MODE, 0x01])
}

pub fn configured_packet() -> FeatureReport {
    feature(&[FEAT_SET, CMD_CONFIGURED, 0x01])
}

pub fn show_logo_packet() -> FeatureReport {
    feature(&[FEAT_SET, CMD_SHOW_LOGO])
}

pub fn rgb_to_device_pixels_into(rgb: &[u8], out: &mut [u8]) -> Result<(), ProtocolError> {
    check_len("rgb frame", RGB_BYTES, rgb.len())?;
    check_len("device frame", FRAME_BYTES, out.len())?;
    for (src, dst) in rgb.as_chunks::<3>().0.iter().zip(out.as_chunks_mut::<4>().0) {
        dst.copy_from_slice(&[src[2], src[1], src[0], 0xFF]);
    }
    Ok(())
}

pub fn rgb_to_device_pixels(rgb: &[u8]) -> Result<Vec<u8>, ProtocolError> {
    let mut out = vec![0u8; FRAME_BYTES];
    rgb_to_device_pixels_into(rgb, &mut out)?;
    Ok(out)
}

/// `[0]=02 [1]=05 [2]=0 [3]=last [4..6]=index LE [6..8]=len LE [8..]=payload`
pub fn encode_frame_packet(pixels: &[u8], index: usize, out: &mut OutputReport) -> Result<(), ProtocolError> {
    check_len("device frame", FRAME_BYTES, pixels.len())?;
    assert!(index < FRAME_PACKETS, "packet index {index} out of range");
    let off = index * CHUNK;
    let len = CHUNK.min(FRAME_BYTES - off);
    let last = off + CHUNK >= FRAME_BYTES;
    out.fill(0);
    out[0] = OUT_REPORT;
    out[1] = OUT_FULL_IMAGE;
    out[3] = u8::from(last);
    out[4..6].copy_from_slice(&(index as u16).to_le_bytes());
    out[6..8].copy_from_slice(&(len as u16).to_le_bytes());
    out[OUTPUT_HDR..OUTPUT_HDR + len].copy_from_slice(&pixels[off..off + len]);
    Ok(())
}

pub fn frame_packets(pixels: &[u8]) -> Result<impl Iterator<Item = OutputReport> + '_, ProtocolError> {
    check_len("device frame", FRAME_BYTES, pixels.len())?;
    Ok((0..FRAME_PACKETS).map(move |i| {
        let mut pkt = [0u8; OUTPUT_LEN];
        encode_frame_packet(pixels, i, &mut pkt).expect("length checked above");
        pkt
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TouchEvent {
    pub pressed: bool,
    /// Horizontal position, 0..640; the firmware reports 0 on release.
    pub x: u16,
}

impl TouchEvent {
    /// The firmware echoes X into the Y field, so like iCUE we use the centre.
    pub const Y: u16 = (HEIGHT / 2) as u16;

    pub fn zone(&self) -> usize {
        button_at(self.x)
    }
}

/// Six equal-width zones, unlike the 100 px slots with gaps that elements use.
pub fn button_at(x: u16) -> usize {
    (usize::from(x) * SLOTS / WIDTH).min(SLOTS - 1)
}

/// `[0]=01 [1]=type [2..4]=len [4]=status [5]=pressed [6..8]=x LE`
pub fn parse_input(report: &[u8]) -> Option<TouchEvent> {
    if report.len() < 10 || report[0] != IN_REPORT || report[1] != EVENT_TOUCH || report[4] != 0 {
        return None;
    }
    Some(TouchEvent {
        pressed: report[5] != 0,
        x: u16::from_le_bytes([report[6], report[7]]),
    })
}

/// Firmware strings carry binary prefixes, so this takes the first run of at least 3 printable
/// ASCII characters.
pub fn parse_cstring(data: &[u8]) -> String {
    let mut best = Vec::new();
    for &b in data {
        if (0x20..=0x7e).contains(&b) {
            best.push(b);
        } else if best.len() >= 3 {
            break;
        } else {
            best.clear();
        }
    }
    if best.len() < 3 {
        return String::new();
    }
    String::from_utf8_lossy(&best).trim().to_owned()
}

fn check_len(what: &'static str, expected: usize, got: usize) -> Result<(), ProtocolError> {
    if expected == got {
        Ok(())
    } else {
        Err(ProtocolError::BadLength { what, expected, got })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_geometry() {
        assert_eq!(FRAME_BYTES, 0x1E000);
        assert_eq!(FRAME_PACKETS, 121);
        assert_eq!(FRAME_BYTES - (FRAME_PACKETS - 1) * CHUNK, 960);
    }

    #[test]
    fn brightness_range() {
        assert!(brightness_packet(100).is_ok());
        assert_eq!(
            brightness_packet(101),
            Err(ProtocolError::BrightnessOutOfRange(101))
        );
    }

    #[test]
    fn cstring() {
        assert_eq!(parse_cstring(b"\x05\x80\x812.2.6.0\0\0"), "2.2.6.0");
        assert_eq!(parse_cstring(b"\0\0"), "");
    }
}
