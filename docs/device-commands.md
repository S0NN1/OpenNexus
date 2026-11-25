# Device commands: byte-level reference

This page lists every message OpenNexus exchanges with the iCUE Nexus, byte for byte, so you can drive the strip from your own code in any language with any HID library. It only says what to send. [protocol.md](protocol.md) explains how each message was found and how sure we are of it.

The Rust implementation is [`crates/opennexus-protocol/src/lib.rs`](../crates/opennexus-protocol/src/lib.rs) (pure packet builders, no I/O) and [`crates/opennexus-device/src/hid.rs`](../crates/opennexus-device/src/hid.rs) (the hidapi calls). The bytes below are pinned by [`tests/parity.rs`](../crates/opennexus-protocol/tests/parity.rs).

> OpenNexus is not affiliated with Corsair. Quit iCUE (tray icon included) before opening the device, because iCUE holds it exclusively.

## Conventions
- Bytes are hex. Multi-byte integers are **little-endian**.
- Every report starts with its **report id** at byte 0, as hidapi expects for numbered reports. If your HID API takes the id separately, drop byte 0 and shorten the buffer by one.
- Unused bytes are `00`. Always send the full report length, padded with zeros.

## Finding the device

| | Value |
|---|---|
| USB vendor id | `0x1B1C` |
| USB product id | `0x1B8E` |
| Interface | **0** (interface 1 is a boot keyboard; ignore it) |
| Product string | `CORSAIR iCUE NEXUS` |
| Screen | 640 × 48 px |

On Linux the hidraw node needs a udev rule for non-root access: see [`packaging/udev/70-opennexus.rules`](../packaging/udev/70-opennexus.rules).

## Report types

| Direction | Report id | Length (with id) | Used for |
|---|---|---|---|
| Feature SET (`HidD_SetFeature`, `hid_send_feature_report`) | `03` | 32 bytes | all commands |
| Feature GET (`hid_get_feature_report`) | `04`–`0E` | 32 bytes | identity and status reads |
| Output (interrupt OUT, `hid_write`) | `02` | 1024 bytes exactly | screen images |
| Input (interrupt IN, `hid_read`) | `01` | read with a 512-byte buffer | touch events |

The firmware rejects an output report of any other length than 1024 bytes.

## Commands (feature reports, id `03`)

Every command is a 32-byte feature report: `03`, a command byte, its arguments, then zeros.

| Action | Payload (first bytes; the rest of the 32 are `00`) | Notes |
|---|---|---|
| Enter host mode | `03 0F 01` | First thing to send after opening. Starts or ends the boot animation |
| Host configured | `03 10 01` | Send after the boot animation finished (see [Opening sequence](#opening-sequence)) |
| Set brightness | `03 01 VV` | `VV` = `00`–`64` (0–100). Values above 100 are rejected by the firmware |
| Fill with a colour | `03 04 RR GG BB` | Whole screen one colour, no image upload needed |
| Show the stored logo | `03 06` | The logo kept in the device's flash |
| Serial request | `03 02` | Seen in the vendor SDK; not used by OpenNexus. Feature `07` returns the serial directly |
| Delete stored file | `03 11` | Seen in the vendor SDK; not used by OpenNexus |
| Boot animation | `03 0D 01 01` | Optional, part of the stock opening sequence; not used by OpenNexus |

Full examples (32 bytes each):

```
brightness 100   03 01 64 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
fill red         03 04 ff 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
host mode        03 0f 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
```

### Brightness levels
The brightness byte is linear but the backlight is not, so iCUE maps its slider through a power curve: `raw = floor(2 ^ (level / 15))`, clamped to 100. Its four presets 0 / 33 / 66 / 100 send `01` / `04` / `15` / `64`. OpenNexus exposes the raw 0–100 value. If you want iCUE's feel, `opennexus_protocol::icue_level_to_raw` gives the curve.

### Power off
There is no power command. Do what iCUE does on shutdown: fill black (`03 04 00 00 00`), then brightness 0 (`03 01 00`).

## Status and identity (feature GET)

Put the feature id in byte 0 of a 32-byte buffer and call get-feature. The reply has the id at byte 0.

| Feature id | Contents |
|---|---|
| `0C` | Byte 1 becomes non-zero once the boot animation finished |
| `04`, `05` | Firmware version as an ASCII string after a few binary bytes, e.g. `2.2.6.0` |
| `06` | Secondary version string, e.g. `1.00.002` |
| `07` | Serial number |
| `09` | Geometry: `01 06 48 00 30 00 80 02 30 00 04 05`, i.e. 6 buttons, a 72×48 tile and the 640×48 screen as 16-bit values |

The strings carry binary prefixes: take the first run of three or more printable ASCII characters.

## Opening sequence

1. Open interface 0 of `1B1C:1B8E`.
2. Send `03 0F 01` (host mode).
3. Poll feature `0C` every ~50 ms until byte 1 ≠ 0 (OpenNexus gives up waiting after 5 s and carries on).
4. Send `03 10 01` (configured).
5. Optionally read the firmware (`05`), set the brightness, and upload a first frame.

No keepalive is needed: the strip keeps the last image and brightness until told otherwise.

## Screen image (output reports, id `02`)

A full frame is 640 × 48 pixels, **top row first**, left to right, with **4 bytes per pixel in the order B, G, R, FF**: 640 × 48 × 4 = 122 880 bytes (`0x1E000`).

It is sent as 121 output reports of 1024 bytes each, with an 8-byte header and up to 1016 bytes (`0x3F8`) of pixel data:

| Byte | Value |
|---|---|
| 0 | `02` (report id) |
| 1 | `05` (full-screen image) |
| 2 | `00` |
| 3 | `01` on the last packet, else `00` |
| 4–5 | packet index, 0–120, LE |
| 6–7 | payload length, LE: `F8 03` (1016) for packets 0–119, `C0 03` (960) for packet 120 |
| 8… | pixel bytes `index × 1016 ..` of the frame; zero padding after the payload in the last packet |

```
first packet header   02 05 00 00 00 00 f8 03
last packet header    02 05 00 01 78 00 c0 03
```

Send all 121 packets in order. The strip shows the frame once the last one arrives. A full upload takes about 16 ms over USB, so 60 fps is possible. OpenNexus sends a frame only when something changed, at up to 30 fps by default (60 if set on the Device page).

## Touch events (input report, id `01`)

Read input reports in a loop (OpenNexus uses a 20 ms timeout). A touch report looks like:

| Byte | Meaning |
|---|---|
| 0 | `01` (report id) |
| 1 | event type: `02` = touch. Ignore every other type |
| 2–3 | length, LE (observed `21 00`) |
| 4 | status: `00` = OK. Ignore the report otherwise |
| 5 | `01` = finger down, `00` = released |
| 6–7 | X, 0–639, LE |
| 8–9 | "Y": the firmware repeats X here. Ignore it and treat touches as vertically centred |

```
01 02 21 00 00 01 6f 00 6f 00 …   finger down at x = 111
01 02 21 00 00 00 00 00 00 00 …   released
```

While a finger is down the strip repeats the report about every 9 ms, with the current X. The release report carries X = 0, so remember the last X you saw.

## Buttons, swipes and screens are host-side

The strip only reports raw touches. The host software builds all pages, buttons and gestures. To match iCUE (and OpenNexus):

- **Slots.** Six 100 px slots with 8 px gaps: slot `s` starts at `x = 108·s`, and an element `n` slots wide is `100n + 8(n−1)` px. A touch in a gap belongs to the slot on its left (`slot = min(x / 108, 5)`).
- **Tap.** Finger down and up without moving more than 40 px: fires on release.
- **Hold.** Finger down for 800 ms without moving more than 40 px: fires while still pressed. The release afterwards fires nothing.
- **Swipe.** Horizontal travel past 40 px cancels the button press. On release, the screen changes (finger moving left = next screen), wrapping around at both ends.

Everything a button *does* (keystrokes, media keys, launching apps, switching profiles) runs on the host. The only button action that talks to the strip is brightness, which sends `03 01 VV`.
