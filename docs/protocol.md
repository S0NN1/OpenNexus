# iCUE Nexus USB protocol

> **Clean-room note:** this document describes behavior observed for interoperability. It covers HID report layouts and the command sequences the stock software sends. It contains no copied vendor source code or assets. Addresses point to where the behavior was observed. OpenNexus is not affiliated with Corsair.

Device under test: `CORSAIR iCUE NEXUS`, made by iDisplay Technology Co., Ltd. It is VID 0x1B1C, PID 0x1B8E, firmware 2.2.6.0, on iCUE 5.
The work was static analysis of the installed iCUE binaries plus read-only HID probing, followed by live writes from this project.
Addresses are RVAs. For `.text` in `iD_BD_x64.dll`, file offset = RVA − 0xC00.

## 1. Call chain inside iCUE

| Step | Evidence |
|---|---|
| Device manifest | `devices\icue_nexus.rcc` (Qt rcc) → `icue_nexus_manifest.cuebmf`: `UsbIds` pid 7054 / vid 6940, `HidProto: "Touchscreen"`, screen 640×48, 6 buttons, `ScreenBrightnessLevels` 0/33/66/100, `BrightnessCalculationMethod: "Pow"` |
| Protocol dispatch | `modules\TouchscreenProtocols.dll`: the HidProto switch at 0x109ea, case 0x1e, goes to `TouchscreenHidDevice`. The lib type is chosen at 0x2de3f as `iDisplaySdkLibWrapper_N9H20` |
| Vendor SDK | `iD_BD_x64.dll` is the iDisplay SDK for a Nuvoton N9H20 SoC (named in its PDB path), built on hidapi. `hid_open` requires `interface_number == 0` (0x1724) |
| Image source | `DeviceCommands.dll` SetFullScreenImage (0x22085) encodes the QImage as `"BMP"` and passes it to the SDK |

## 2. Transport (cross-checked against the live device)

| | Static (iD_BD) | Live HidP caps |
|---|---|---|
| Feature | 32 B, `HidD_SetFeature` | IDs 0x03–0x0E, 32 B |
| Output | 1024 B via WriteFile; any other length is an error (`cmp eax,0x400`) | ID 0x02, 1024 B, EP 0x02 interrupt OUT |
| Input | read 64 B, ID must be 0x01 | ID 0x01, 512 B, EP 0x81 |
| Collection | interface 0 | interface 0, usage page 0x0C (consumer) with vendor usage 0xFF00 fields |

## 3. Commands

### Brightness: `03 01 <0..100>` (iD_BD 0x2500)
```
2527: cmp   al, 0x64          ; reject > 100
2535: mov   r8d, 0x20         ; 32-byte feature report
253b: mov   word ptr [rdx], 0x103   ; 03 01
2540: mov   byte ptr [rdx+2], al    ; value
2543: call  hid_send_feature_report
```
iCUE's "Pow" curve is `int(pow(2.0, level/15))` (TouchscreenProtocols 0x1e09a, constant 2.0 at 0x590a0). Levels 0/33/66/100 give 1/4/21/101. The SDK rejects values over 100, so this project clamps to 100. The curve itself is an inference.

### Handshake (open_device)
`03 0F 01` (0x2399) → poll GET feature 0x0C until byte[1] ≠ 0 → `03 10 01` (0x1d8d) → GET feature 0x05 (firmware) → optional boot animation `03 0D 01 01`. No keepalive exists in the N9H20 path, and the manifest has no `RequiredPingInterval`.

### Other feature commands
- `03 04 R G B`: fill
- `03 06`: logo
- `03 02`: serial
- `03 11`: delete file

Power-off sends a black fill, then `03 01 00`.

### Full-screen image (iD_BD `show_full_screen_image` 0x2560)
- It checks for a `BM` header (`cmp byte [rdx],0x42` / `0x4d`).
- It flips the image to top-down and converts it to 640×48 (`mov r8d,0x280` / `r9d,0x30`), with 4 bytes per pixel, B,G,R,0xFF.
- The resulting frame is 0x1E000 = 122,880 bytes, sent in 1016-byte chunks:
```
26d4: mov  eax, 0x3f8                 ; 1016-byte chunk
26d9: mov  word ptr [rsi], 0x502      ; [0]=02 report id, [1]=05 full image
26e2: mov  byte ptr [rsi+3], 0        ; [3]=last flag
26e6: mov  ebx, 0x1e000               ; bytes remaining
26f4: mov  byte ptr [rsi+3], 1        ;   set when remaining <= 1016
2702: mov  word ptr [rsi+4], r12w     ; [4:6]=chunk index
2718: mov  word ptr [rsi+6], r14w     ; [6:8]=payload length
26fe: lea  rcx, [rsi+8]               ; payload at [8]
2729: mov  r8d, 0x400 ; call hid_write ; cmp eax,0x400
```
That is 121 reports: 120 × 1016 + 1 × 960. Byte [2] is never written by the SDK, so this project sends 0.

### Touch input (TouchscreenProtocols 0x4208, handler sub_26e50)
The SDK reads in a loop with a 100 ms timeout. The report layout is `[0]=01 [1]=type (2 = touch) [2:4]=len [4]=status (0 = ok) [5]=pressed [6:8]=X LE [8:10]=Y LE`. iCUE generates touchStarted/Moved/Ended events from X. The 6 buttons appear to be computed on the host from X (medium confidence).

## 4. Live identity reads (feature GET, read-only)
- 0x04/0x05: `2.2.6.0` (firmware)
- 0x06: `1.00.002`
- 0x07: serial
- 0x09: `01 06 48 00 30 00 80 02 30 00 04 05`. As 16-bit LE values this is 72×48 and 640×48.

## 5. Confirmed by this project on the device
All of these returned their full report lengths with no errors: `info`, handshake, brightness 60, fill FF0000, and a full RGB test frame (121 × 1024-byte writes).

**Frame throughput:** the Rust implementation (`opennexus-device`, `hwcheck` example, release build) uploads a full frame in a median of 16 ms, or about 60 fps. The minimum was 15.5 ms, and the first frame took 74 ms.

## 6. Pages, profiles and gestures are host-side

**Device side**
- The device sends only press/move/release reports with an X coordinate. iD_BD `iD_USB_wait_event` (0x33f0) and TSP sub_2fb60 (0x2fb9d, `cmp [rsp+30],2`) drop every event type except 2.
- iCUE ignores the reported Y and uses screenHeight/2 (TSP 0x26de8).
- Every screen in the manifest has `memoryMode: "Software"`. The N9H20 SDK has no hardware-profile API, and iCUE never opens interface 1 (the boot keyboard).

**How iCUE builds the UI** (QML extracted from `cue_qml_plugins\TouchscreensCueQmlPlugin.dll`)
- iCUE.dll renders an off-screen Qt Quick window (0x11166d0).
- Touches are injected into it as mouse Press/Move/Release (0x1117fb0/fa0/f90).
- `DisplayWindow.qml` shows the pages as a `PathView` (`snapMode: PathView.SnapOneItem`, `pathItemCount: 3`) that wraps around. `onCurrentIndexChanged` sets `activeScreenId`.
- A tap fires zonePressed, then zoneReleased. A swipe cancels the button press, so no action fires.

**Buttons and actions**
- TouchScreensLib constants (0x229e0): 6 slots, button width 100, spacing 8, height 48, up to 256 screens. Button `x = 108*slot`, `width = 100n + 8(n-1)`.
- `ScreenSwitchingAction.dll` switches screens. `ProfileSwitchingAction.dll` switches profiles, either Direct or through a list going Forward/Backward. The trigger hints are OnPress, OnRelease, OnPressLong and so on. Screen sets are stored per iCUE profile.

**Live capture** (firmware 2.2.6.0)
```
01 02 21 00 00 01 6f 00 6f 00 ...   press, x=111   (Y field = X)
01 02 21 00 00 00 00 00 00 00 ...   release
```
- The device repeats the report about every 9 ms while a finger is down.
- Recognised in one session: 9 taps, swipes of +205 and −130 px (screen changed both ways, with wrap-around), and profile switches Default → Gaming → Default. A camera frame shows both profiles rendered.
- In the same session, a 1.65 s press at x=531 fired `hold` at 805 ms, switching to the Gaming profile directly. Releasing afterwards fired no tap. A camera frame taken after the session shows the Gaming profile.

## Confidence
- **Proven by binary plus live evidence:** report IDs and lengths, the brightness, fill and handshake bytes, and the frame header and chunking.
- **Medium:** what `03 0F`/`03 10` mean, byte [2] of the frame header, touch field meanings (touch packets were not seen while idle), and the button mapping.

Raw analysis artifacts (annotated disassembly, resource extraction, HidP capability dumps) are deliberately kept out of this repository, because they contain material derived from the vendor's binaries.
