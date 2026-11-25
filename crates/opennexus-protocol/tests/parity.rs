//! Parity with frozen fixtures from the original Python implementation, and with touch packets
//! captured from a real device.

use opennexus_protocol::*;
use serde_json::Value;
use sha2::{Digest, Sha256};

fn oracle() -> Value {
    serde_json::from_str(include_str!("fixtures/python_oracle.json")).unwrap()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn test_rgb() -> Vec<u8> {
    let mut out = Vec::with_capacity(RGB_BYTES);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            out.extend_from_slice(&[(x & 0xFF) as u8, ((y * 5) & 0xFF) as u8, ((x * y) & 0xFF) as u8]);
        }
    }
    out
}

#[test]
fn feature_packets_match_python() {
    let o = oracle();
    for (k, v) in o["brightness"].as_object().unwrap() {
        assert_eq!(
            hex(&brightness_packet(k.parse().unwrap()).unwrap()),
            v.as_str().unwrap(),
            "brightness {k}"
        );
    }
    assert_eq!(hex(&fill_packet([0xff, 0, 0])), o["fill"]["ff0000"]);
    assert_eq!(hex(&fill_packet([0x10, 0x20, 0x30])), o["fill"]["102030"]);
    assert_eq!(hex(&host_mode_packet()), o["host_mode"]);
    assert_eq!(hex(&configured_packet()), o["configured"]);
    assert_eq!(hex(&show_logo_packet()), o["show_logo"]);
}

#[test]
fn brightness_curve_matches_python() {
    for (k, v) in oracle()["icue_level_to_raw"].as_object().unwrap() {
        assert_eq!(
            u64::from(icue_level_to_raw(k.parse().unwrap())),
            v.as_u64().unwrap(),
            "level {k}"
        );
    }
}

#[test]
fn frame_encoding_matches_python() {
    let o = oracle();
    let pixels = rgb_to_device_pixels(&test_rgb()).unwrap();
    assert_eq!(hex(&Sha256::digest(&pixels)), o["pixels_sha256"]);

    let packets: Vec<OutputReport> = frame_packets(&pixels).unwrap().collect();
    assert_eq!(packets.len() as u64, o["frame_packet_count"].as_u64().unwrap());
    assert_eq!(hex(&packets[0][..8]), o["frame_first_header"]);
    assert_eq!(hex(&packets[FRAME_PACKETS - 1][..8]), o["frame_last_header"]);
    let mut h = Sha256::new();
    packets.iter().for_each(|p| h.update(p));
    assert_eq!(hex(&h.finalize()), o["frame_packets_sha256"]);
}

#[test]
fn zones_match_python() {
    for (k, v) in oracle()["button_at"].as_object().unwrap() {
        assert_eq!(button_at(k.parse().unwrap()) as u64, v.as_u64().unwrap(), "x {k}");
    }
}

#[test]
fn bad_lengths_rejected() {
    assert!(rgb_to_device_pixels(&[0; 10]).is_err());
    assert!(frame_packets(&[0; 10]).is_err());
}

/// Packets captured from a real Nexus (firmware 2.2.6.0).
#[test]
fn replay_live_touch_capture() {
    let mut press = vec![0u8; INPUT_LEN];
    press[..12].copy_from_slice(&[
        0x01, 0x02, 0x21, 0x00, 0x00, 0x01, 0x6f, 0x00, 0x6f, 0x00, 0x00, 0x00,
    ]);
    let ev = parse_input(&press).unwrap();
    assert_eq!(
        ev,
        TouchEvent {
            pressed: true,
            x: 111
        }
    );
    assert_eq!(ev.zone(), 1);

    let mut far = press.clone();
    far[6..10].copy_from_slice(&[0x13, 0x02, 0x13, 0x02]);
    assert_eq!(
        parse_input(&far),
        Some(TouchEvent {
            pressed: true,
            x: 531
        })
    );

    let mut release = vec![0u8; INPUT_LEN];
    release[..3].copy_from_slice(&[0x01, 0x02, 0x21]);
    assert_eq!(parse_input(&release), Some(TouchEvent { pressed: false, x: 0 }));

    let mut other = press.clone();
    other[1] = 0x03;
    assert_eq!(parse_input(&other), None);
    let mut bad_status = press;
    bad_status[4] = 1;
    assert_eq!(parse_input(&bad_status), None);
}
