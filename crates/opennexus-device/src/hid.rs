use std::time::{Duration, Instant};

use hidapi::{HidApi, HidDevice};
use opennexus_protocol as p;

use crate::{DeviceError, Display, Result, TouchEvent};

#[cfg(target_os = "linux")]
const ACCESS_HINT: &str = "Is it plugged in, and is packaging/udev/70-opennexus.rules installed?";
#[cfg(not(target_os = "linux"))]
const ACCESS_HINT: &str = "Is it plugged in?";
const BUSY_HINT: &str = "If iCUE is running, quit it first: only one program can drive the Nexus.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub product: String,
    pub manufacturer: String,
    pub firmware: String,
    pub firmware2: String,
}

pub struct HidNexus {
    dev: HidDevice,
    pixels: Vec<u8>,
    packet: p::OutputReport,
    input: Vec<u8>,
    /// Queued output reports: 3x faster than hidapi's synchronous write.
    #[cfg(target_os = "macos")]
    fast: Option<(opennexus_platform::HidOutput, Vec<u8>)>,
}

impl std::fmt::Debug for HidNexus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HidNexus").finish_non_exhaustive()
    }
}

impl HidNexus {
    /// Opens the first Nexus and waits up to `boot_timeout` for its boot animation.
    pub fn open(boot_timeout: Duration) -> Result<Self> {
        // hidapi keeps one global device manager, which can miss a strip plugged in later.
        #[cfg(target_os = "macos")]
        opennexus_platform::reset_hid_manager();
        let api = HidApi::new()?;
        // The reset above makes hidapi's hid_init turn exclusive opens back on, and HidOutput needs to
        // open the interface too.
        #[cfg(target_os = "macos")]
        api.set_open_exclusive(false);
        let info = api
            .device_list()
            .find(|d| {
                d.vendor_id() == p::VID && d.product_id() == p::PID && d.interface_number() == p::INTERFACE
            })
            .ok_or(DeviceError::NotFound { hint: ACCESS_HINT })?;
        let dev = api
            .open_path(info.path())
            .map_err(|source| open_error(source, icue_running()))?;
        let mut nexus = Self {
            dev,
            pixels: vec![0; p::FRAME_BYTES],
            packet: [0; p::OUTPUT_LEN],
            input: vec![0; p::INPUT_LEN],
            #[cfg(target_os = "macos")]
            fast: info
                .path()
                .to_str()
                .ok()
                .and_then(|s| s.strip_prefix("DevSrvsID:")?.parse().ok())
                .and_then(opennexus_platform::HidOutput::open)
                .map(|out| (out, vec![0; p::FRAME_PACKETS * p::OUTPUT_LEN])),
        };
        nexus.handshake(boot_timeout)?;
        Ok(nexus)
    }

    /// The stock host sequence (docs/protocol.md section 3). Carries on after `timeout` even if the
    /// boot animation never reports that it finished.
    fn handshake(&mut self, timeout: Duration) -> Result<()> {
        self.send_feature(&p::host_mode_packet())?;
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if self
                .get_feature(p::FEAT_ANIM_DONE)?
                .get(1)
                .is_some_and(|&b| b != 0)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        self.send_feature(&p::configured_packet())
    }

    pub fn info(&mut self) -> Result<DeviceInfo> {
        Ok(DeviceInfo {
            product: self.dev.get_product_string()?.unwrap_or_default(),
            manufacturer: self.dev.get_manufacturer_string()?.unwrap_or_default(),
            firmware: p::parse_cstring(&self.get_feature(p::FEAT_FIRMWARE)?[1..]),
            firmware2: p::parse_cstring(&self.get_feature(p::FEAT_FIRMWARE2)?[1..]),
        })
    }

    pub fn show_logo(&mut self) -> Result<()> {
        self.send_feature(&p::show_logo_packet())
    }

    fn send_feature(&self, pkt: &p::FeatureReport) -> Result<()> {
        self.dev.send_feature_report(pkt)?;
        Ok(())
    }

    fn get_feature(&self, id: u8) -> Result<Vec<u8>> {
        let mut buf = vec![0u8; p::FEATURE_LEN];
        buf[0] = id;
        let n = self.dev.get_feature_report(&mut buf)?;
        buf.truncate(n);
        Ok(buf)
    }
}

impl Display for HidNexus {
    fn push_frame(&mut self, rgb: &[u8]) -> Result<()> {
        p::rgb_to_device_pixels_into(rgb, &mut self.pixels)?;
        #[cfg(target_os = "macos")]
        if let Some((out, frame)) = &mut self.fast {
            for (i, packet) in frame
                .as_chunks_mut::<{ p::OUTPUT_LEN }>()
                .0
                .iter_mut()
                .enumerate()
            {
                p::encode_frame_packet(&self.pixels, i, packet)?;
            }
            return out.write_reports(frame, p::OUTPUT_LEN).map_err(|code| {
                DeviceError::Hid(hidapi::HidError::HidApiError {
                    message: format!("frame upload failed: IOKit error {code:#x}"),
                })
            });
        }
        for i in 0..p::FRAME_PACKETS {
            p::encode_frame_packet(&self.pixels, i, &mut self.packet)?;
            let written = self.dev.write(&self.packet)?;
            if written != p::OUTPUT_LEN {
                return Err(DeviceError::ShortWrite {
                    written,
                    expected: p::OUTPUT_LEN,
                });
            }
        }
        Ok(())
    }

    fn set_brightness(&mut self, percent: u8) -> Result<()> {
        self.send_feature(&p::brightness_packet(percent)?)
    }

    fn fill(&mut self, rgb: [u8; 3]) -> Result<()> {
        self.send_feature(&p::fill_packet(rgb))
    }

    fn poll_event(&mut self, timeout: Duration) -> Result<Option<TouchEvent>> {
        let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        let n = self.dev.read_timeout(&mut self.input, ms)?;
        Ok(if n == 0 {
            None
        } else {
            p::parse_input(&self.input[..n])
        })
    }
}

fn open_error(source: hidapi::HidError, icue: bool) -> DeviceError {
    if icue {
        DeviceError::InUse {
            source,
            hint: BUSY_HINT,
        }
    } else {
        DeviceError::Open {
            source,
            hint: ACCESS_HINT,
        }
    }
}

pub fn icue_running() -> bool {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
    let Ok(mut sys) = System::new() else { return false };
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    sys.processes().values().any(|proc| {
        let name = proc.name().to_string_lossy().to_ascii_lowercase();
        name == "icue.exe" || name == "icue"
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProblemKind;

    fn refused() -> hidapi::HidError {
        hidapi::HidError::HidApiError {
            message: "denied".into(),
        }
    }

    #[test]
    fn a_refused_open_says_whether_icue_is_why() {
        let busy = open_error(refused(), true);
        assert_eq!(busy.kind(), ProblemKind::InUse);
        assert_eq!(
            busy.to_string(),
            "could not open the iCUE Nexus: hidapi error: denied. \
             If iCUE is running, quit it first: only one program can drive the Nexus."
        );
        let other = open_error(refused(), false);
        assert_eq!(other.kind(), ProblemKind::CantOpen);
        assert!(
            other
                .to_string()
                .starts_with("could not open the iCUE Nexus: hidapi error: denied. Is it plugged in")
        );
    }

    #[test]
    fn other_failures_have_their_kind() {
        assert_eq!(
            DeviceError::NotFound { hint: ACCESS_HINT }.kind(),
            ProblemKind::NotFound
        );
        assert_eq!(DeviceError::Hid(refused()).kind(), ProblemKind::Other);
        let short = DeviceError::ShortWrite {
            written: 1,
            expected: 2,
        };
        assert_eq!(short.kind(), ProblemKind::Other);
    }
}
