<img src="packaging/icons/icon.svg" width="96" alt="OpenNexus logo: an outlined touch strip with a saffron chip dropping into one slot">

# OpenNexus

OpenNexus is open-source software for the iCUE Nexus, Corsair's 640×48 USB touch strip. It replaces iCUE for this one device: a small background daemon drives the strip, and a desktop studio edits what it shows. Sandboxed WebAssembly plugins can add widgets and animated backgrounds. It is written in Rust for Windows and Linux, with macOS on a best-effort basis.

> **Disclaimer:** OpenNexus is an independent project. It is not affiliated with, endorsed by, or sponsored by Corsair. "Corsair", "iCUE" and "iCUE Nexus" are trademarks of their respective owners and are used only to identify compatible hardware. OpenNexus contains no Corsair code or assets. The protocol is documented in [docs/protocol.md](docs/protocol.md) from static analysis of the installed iCUE binaries and read-only HID probing, for interoperability.

![Four strip screens: a clock and Now Playing over animated Aurora colour waves; icon media keys; app shortcuts with brand outlines; CPU and RAM graphs](docs/screenshots/strip.png)

*The starter profile's four screens, as the strip shows them (2×, with a sample track and readings).*

![The studio editor in dark mode: the starter profile's Home screen with its Aurora background, the screens, the library and the screen's background settings](docs/screenshots/editor-dark.png)

## Install
Quit iCUE first, including its tray icon. It holds the device exclusively.

Packages go on the [releases page](https://github.com/S0NN1/OpenNexus/releases). You can also [build them yourself](docs/packaging.md#build-the-packages-locally) or [run from source](#run-from-source).

### Windows
Run `OpenNexus_<version>_x64-setup.exe`. It installs for your user only, with no admin prompt, then starts the daemon and sets it to start at login. Open the studio from the Start menu.

### Linux
1. Install the `.deb`, which also gives your user access to the strip. If you use the AppImage instead, [add the udev rule yourself](docs/packaging.md#linux).
2. Open the studio and click **Start service** to run the daemon. You can turn on start at login on the Device page.

### macOS
1. Open the `.dmg`, agree to the license and drag OpenNexus to Applications.
2. Open the app. It is not notarized, so macOS says it "could not verify" OpenNexus. Click Done, then go to System Settings → Privacy & Security → Open Anyway.
3. Click **Start service** in the studio to run the daemon.

Now Playing asks once for permission to control Spotify or Music.

### Run from source
On Linux, first install the build packages and udev rule listed in [CONTRIBUTING.md](CONTRIBUTING.md#setup).

```bash
rustup target add wasm32-unknown-unknown
cargo xtask plugins                       # build the bundled plugins
cargo run -p opennexusd --release         # the daemon (with a tray / menu-bar icon)
cargo run -p opennexus-studio --release   # the editor
```

To try the studio without touching your own setup, add `-- --config try` to the last command. It creates a `try` folder with the starter profile shown above.

## Platform support
Tested on hardware on Windows, Ubuntu 26.04 (GNOME Wayland) and macOS 27 (Apple silicon).

|                                  | Windows                         | Linux                                                                     | macOS                  |
| -------------------------------- | ------------------------------- | ------------------------------------------------------------------------- | ---------------------- |
| Strip, touch, buttons, widgets   | Yes                             | Yes                                                                       | Yes                    |
| Now Playing                      | Any player with a media session | Any MPRIS player                                                          | Spotify and Music only |
| Media keys                       | Yes                             | Yes, volume needs PipeWire (`wpctl`)                                      | Yes                    |
| Keystrokes                       | Yes                             | Yes; on Wayland, GNOME asks once to allow *Remote Interaction*            | Yes                    |
| Tray icon                        | Yes                             | Needs a StatusNotifierItem host, such as the GNOME AppIndicator extension | Menu bar               |
| Profile switch by foreground app | Yes                             | X11 and XWayland apps only                                                | Yes                    |
| Start at login                   | Yes                             | Yes                                                                       | Yes                    |
| Packages                         | Installer                       | `.deb`, AppImage                                                          | `.dmg`, not notarized  |

On Linux and macOS, Now Playing has been tested with Spotify.

## Features

### On the strip
- Each screen has up to six slots. Swipe to change screen, and switch profiles by hand or automatically from the foreground app.
- Buttons are 1 to 6 slots wide, with text, an icon and a colour or image background. Tap and hold can each switch screen or profile, open a URL, launch an app, set brightness, or send a keystroke or media key.
- There are 107 built-in outline icons, or you can use your own PNG.
- Widgets show a clock, a live value from a connection, or CPU, RAM and GPU usage and temperatures with a history graph.
- Now Playing shows the current track with album art and progress. Tap to play or pause, hold to skip. It needs no Spotify account or API key.
- Backgrounds can be a colour, a PNG, an animated GIF, APNG or WebP, or a plugin such as the built-in Aurora. Animation pauses while the strip is off.

### In the studio
- The live preview is drawn by the strip's own renderer. "Live on device" mirrors the screen you are editing, and "Run tap action" tries a button's action on your computer.
- Editing has drag and drop, undo/redo, autosave and a library of saved buttons.
- Light, Dark, Catppuccin Mocha and One Dark themes recolour both the studio and the strip. You can also [write your own](docs/themes.md).
- *Reduce motion* stops scrolling titles, transitions and animated backgrounds, and can follow the OS setting.
- Screens export to a `.zip` with their images, so you can move them between machines.

![The studio's Libraries page in light mode, with saved buttons rendered in the Light strip look's saffron outlines](docs/screenshots/libraries-light.png)

### Connections and plugins
- Connect the strip to a REST API, an MQTT broker, a WebSocket, OBS Studio or Home Assistant. Buttons can send commands and light up from a live value, such as a lamp being on. Passwords and tokens stay in your system's keychain. See the [connections guide](docs/connections.md).
- Plugins are `.onx` files you install from the studio. They run in a sandbox with only the capabilities you grant, and a crash affects only the plugin's own slot. See the [plugin guide](docs/plugin-guide.md).

### Resource use
With Now Playing and a clock on screen, the daemon measured about 11 MB of working set on Windows and 19 MB RSS on Linux. It renders only when something changes, so it idles near 0% CPU. An animated image background adds up to 16 MB while its screen is shown.

## Config and logs
All settings are plain TOML. The studio edits them, and the daemon reloads them on change.

|         | Config                                    | Logs                                           |
| ------- | ----------------------------------------- | ---------------------------------------------- |
| Windows | `%APPDATA%\OpenNexus\config`              | `%LOCALAPPDATA%\OpenNexus\data\logs`           |
| Linux   | `~/.config/opennexus`                     | `~/.local/share/opennexus/logs`                |
| macOS   | `~/Library/Application Support/OpenNexus` | `~/Library/Application Support/OpenNexus/logs` |

## Reporting a problem
On the studio's Device page, click **Create report…** under Help. If the studio won't start, pick **Report a problem…** in the tray menu. OpenNexus saves a zip and opens a prefilled GitHub issue. Describe what happened and drag the zip into the issue.

The zip holds the logs, versions, your OS, the strip and the installed plugins, with your home folder and account name taken out. Your profiles are included only if you tick the box. The zip is not uploaded unless you attach it.

## Documentation
- [Connections](docs/connections.md): HTTP, MQTT, WebSocket, OBS and Home Assistant
- [Themes](docs/themes.md): choosing a theme and writing your own
- [Plugin guide](docs/plugin-guide.md): writing, packaging and installing plugins
- [Device commands](docs/device-commands.md): byte-level payloads, for writing your own driver
- [USB protocol](docs/protocol.md): how the protocol was worked out, with confidence levels
- [Packaging](docs/packaging.md): installers and releases
- [Contributing](CONTRIBUTING.md): development setup, checks and conventions

## Credits
Other community work on this device: [mantonx/nexus-open](https://github.com/mantonx/nexus-open) and [willneedit/nexustool](https://github.com/willneedit/nexustool). OpenNexus is an independent implementation and uses no code from either.

## License
Licensed under the [MIT License](LICENSE).

The embedded [Inter](https://github.com/rsms/inter) font files in `crates/opennexus-theme/fonts/` are © The Inter Project Authors, under the [SIL Open Font License 1.1](crates/opennexus-theme/fonts/OFL.txt). The label-tape lettering, [Barlow Condensed](https://github.com/jpt/barlow) Bold, is © The Barlow Project Authors, under the [SIL Open Font License 1.1](crates/opennexus-theme/fonts/OFL-Barlow.txt).

The studio's built-in icon pack is a curated subset of [Tabler Icons](https://tabler.io/icons) (outline style), © Paweł Kuna, [MIT](crates/opennexus-icons/icons/tabler/LICENSE). Brand logos in the pack (Steam, Discord, Spotify and others) are trademarks of their owners and are included only so users can label their own buttons; OpenNexus is not affiliated with or endorsed by them.
