#![forbid(unsafe_code)]

mod hid;
mod mock;

use std::time::Duration;

pub use hid::{DeviceInfo, HidNexus, icue_running};
pub use mock::MockDisplay;
pub use opennexus_protocol::{HEIGHT, RGB_BYTES, TouchEvent, WIDTH};

/// For code that acts on a problem: the error's text is for people and may be reworded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProblemKind {
    InUse,
    NotFound,
    CantOpen,
    Other,
}

#[derive(Debug, thiserror::Error)]
pub enum DeviceError {
    #[error("iCUE Nexus not found. {hint}")]
    NotFound { hint: &'static str },
    #[error("could not open the iCUE Nexus: {source}. {hint}")]
    InUse {
        source: hidapi::HidError,
        hint: &'static str,
    },
    /// Refused while iCUE is not running: no permission, or another program holds it.
    #[error("could not open the iCUE Nexus: {source}. {hint}")]
    Open {
        source: hidapi::HidError,
        hint: &'static str,
    },
    #[error("HID error: {0}")]
    Hid(#[from] hidapi::HidError),
    #[error("short write: {written} of {expected} bytes")]
    ShortWrite { written: usize, expected: usize },
    #[error(transparent)]
    Protocol(#[from] opennexus_protocol::ProtocolError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

impl DeviceError {
    pub fn kind(&self) -> ProblemKind {
        match self {
            Self::InUse { .. } => ProblemKind::InUse,
            Self::NotFound { .. } => ProblemKind::NotFound,
            Self::Open { .. } => ProblemKind::CantOpen,
            Self::Hid(_) | Self::ShortWrite { .. } | Self::Protocol(_) | Self::Io(_) => ProblemKind::Other,
        }
    }
}

pub type Result<T> = std::result::Result<T, DeviceError>;

pub trait Display {
    fn size(&self) -> (usize, usize) {
        (WIDTH, HEIGHT)
    }
    /// `rgb` is packed, top-down and exactly [`RGB_BYTES`] bytes.
    fn push_frame(&mut self, rgb: &[u8]) -> Result<()>;
    fn set_brightness(&mut self, percent: u8) -> Result<()>;
    /// Cheap: one feature report.
    fn fill(&mut self, rgb: [u8; 3]) -> Result<()>;
    fn poll_event(&mut self, timeout: Duration) -> Result<Option<TouchEvent>>;
}
