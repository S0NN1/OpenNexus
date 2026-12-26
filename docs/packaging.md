# Packaging and releases

OpenNexus is packaged with [cargo-packager](https://github.com/crabnebula-dev/cargo-packager) 0.11.8. The configuration is [`Packager.toml`](../Packager.toml) at the repository root. On this page, "the daemon" is `opennexusd`, which the studio calls the OpenNexus service.

## Build the packages locally

```bash
cargo install cargo-packager --version 0.11.8 --locked
cargo packager -c Packager.toml --release
packaging/linux/add-deb-postinst.sh target/packages/*.deb   # Linux only
```

`cargo packager` first runs `cargo xtask plugins` and a release build of `opennexusd` and `opennexus-studio`. It then writes the packages to `target/packages/`.

- **Always pass `-c Packager.toml`.** Without it, cargo-packager searches the tree for every `packager.toml`, including any in nested git worktrees.
- **Each OS builds its own formats.** Windows makes the NSIS setup, Linux the `.deb` and AppImage, and macOS the `.app` and `.dmg`. Use `--formats nsis` and similar to build only some of them.
- **The first run downloads tools.** cargo-packager fetches NSIS (Windows) or linuxdeploy (Linux) into its cache.
- **AppImage fails with a permissions error?** cargo-packager 0.11.8 caches `AppRun` with mode 0764, which current appimagetool rejects. Run `chmod 755 ~/.cache/.cargo-packager/AppImage/AppRun-x86_64` and package again. The release workflow puts a correct copy in the cache first.
- **The `.deb` needs a second step.** cargo-packager 0.11.8 cannot add Debian maintainer scripts, so [`packaging/linux/add-deb-postinst.sh`](../packaging/linux/add-deb-postinst.sh) repacks the `.deb` with [`packaging/linux/postinst`](../packaging/linux/postinst). The release workflow runs it too.

## What each package contains

| | Windows setup | Linux `.deb` | AppImage | macOS `.app` |
|---|---|---|---|---|
| Binaries | `%LOCALAPPDATA%\Programs\OpenNexus\` | `/usr/bin/` | `usr/bin/` | `Contents/MacOS/` |
| Bundled plugins | `…\OpenNexus\plugins\` | `/usr/lib/opennexus-studio/plugins/` | `usr/lib/opennexus-studio/plugins/` | `Contents/Resources/plugins/` |
| Shortcut | Start menu "OpenNexus" (the studio) | Desktop entry | Desktop entry | The app |
| udev rule | n/a | `/usr/lib/udev/rules.d/70-opennexus.rules` | `usr/share/opennexus/70-opennexus.rules` (install it by hand) | n/a |

`opennexus_plugin_host::runtime::plugin_dirs` searches all of these plugin locations, plus `target/plugins` for development builds.

### Windows installer
The installer uses a fork of cargo-packager's NSIS template, [`packaging/windows/installer.nsi`](../packaging/windows/installer.nsi). Every change in it is marked `OpenNexus:`.

- **Install:** it installs per user, so it shows no administrator prompt and the daemon never runs elevated. It stops a running `opennexusd` before replacing files.
- **Start at login:** it registers the daemon to start at login (`opennexusd --autostart on`) and starts it.
- **Uninstall:** it removes start-at-login (`--autostart off`), stops the daemon and deletes the whole install folder. It keeps the user's config (`%APPDATA%\OpenNexus\config`) and the logs and cache (`%LOCALAPPDATA%\OpenNexus\`).

Release builds of both binaries use the Windows GUI subsystem, so no console window opens at login. The daemon logs to `%LOCALAPPDATA%\OpenNexus\data\logs\opennexusd.log`, and rotates it to `opennexusd.old.log` once it passes 1 MB. If you start `opennexusd` from a terminal, the log and the `--help` and `--autostart` output show there too.

### Linux
- **`.deb`:** depends on `libudev1`, `libxdo3`, `libgtk-3-0`, `libxkbcommon0` and `libgl1`. It installs the udev rule that gives the logged-in user access to the Nexus. Its `postinst` re-triggers the hidraw devices, so a strip that is already plugged in works without a replug.
- **AppImage:** carries the rule but can't install it. Download [`70-opennexus.rules`](../packaging/udev/70-opennexus.rules), then run this once in the same folder:

  ```bash
  sudo cp 70-opennexus.rules /etc/udev/rules.d/ && sudo udevadm control --reload && sudo udevadm trigger
  ```

- **Upgrades and removal:** the daemon watches its own binary, so an upgrade never leaves the old daemon driving the strip.
  - When a package upgrade replaces the binary, the daemon shuts down cleanly and runs the new one with the same arguments, in the same session. Only a new file triggers this, not a read. A dev build replaced by `cargo build` restarts the same way.
  - When `apt remove` deletes the binary, the daemon exits.
- **Starting the daemon:** neither package starts it after install. Click **Start service** in the studio, or turn on **Start OpenNexus at login** on the Device page (XDG autostart).
- **AppImage and the daemon:** the AppImage's entry point is the studio. `<AppImage> --daemon [args]` hands over to the bundled `opennexusd` and keeps the image mounted while it runs. Start at login and the **Start service** button use that form whenever `$APPIMAGE` is set, because the binaries' own path (`/tmp/.mount_…`) is gone once the AppImage exits.

### macOS
**Signing**
- The `.app` is ad-hoc signed (`signingIdentity = "-"` in `Packager.toml`) with the hardened runtime. It is not notarized.
- macOS says it "could not verify" a downloaded copy, and Privacy & Security offers Open Anyway. Right-click → Open no longer bypasses Gatekeeper on current macOS.
- Keep the bundle signature. Without it, only the binaries carry the linker's ad-hoc signature, and macOS refuses a downloaded (quarantined) copy as "damaged" with no way around it.

**Entitlements** ([`packaging/macos/entitlements.plist`](../packaging/macos/entitlements.plist))
- `com.apple.security.automation.apple-events`: the hardened runtime needs it for Now Playing.
- `com.apple.security.cs.allow-unsigned-executable-memory`: wasmtime maps its code without `MAP_JIT`. Without this entitlement some Macs kill the studio at launch (`CODESIGNING Invalid Page`).

**Permission prompts** ([`packaging/macos/Info.plist`](../packaging/macos/Info.plist), merged into the bundle's `Info.plist`)
- `NSAppleEventsUsageDescription`: macOS asks once for the whole app, the first time the studio preview or the daemon reads Spotify or Music. Without the key, macOS silently denies the Now Playing widget's Apple events.
- `NSLocalNetworkUsageDescription`: macOS asks once, before the daemon first reaches a connection on the local network (Home Assistant, an MQTT broker, OBS on another computer). Without the key, or if the user says no, those connections fail with "No route to host". Privacy & Security → Local Network turns access back on.
- No Input Monitoring prompt appears, because the strip's vendor HID usage is not gated.

**Installing and running**
- The `.dmg` shows `LICENSE` as an agreement before it mounts (cargo-packager uses `licenseFile`).
- The app opens the studio. Its **Start service** button runs `opennexusd` from `Contents/MacOS/`, which shows a menu-bar icon and no Dock icon.
- Start at login writes `~/Library/LaunchAgents/OpenNexus.plist`. Login Items lists it as "opennexusd", because macOS only uses the plist's `AssociatedBundleIdentifiers` for Developer ID signed apps.

## Releasing
1. Set the same version in `Cargo.toml` (`[workspace.package]`) and `Packager.toml`.
2. Tag and push: `git tag v1.0.0 && git push origin v1.0.0`.
3. [`.github/workflows/release.yml`](../.github/workflows/release.yml) builds the packages on Windows, Ubuntu 22.04 and macOS runners. It renames them to `OpenNexus_…` (cargo-packager names them after the main binary) and attaches them to a **draft** GitHub release.
4. Check the draft and publish it by hand.

Running the workflow by hand (`workflow_dispatch`) only builds the packages as artifacts.

## Regenerating assets
- App icons: `cargo xtask app-icons` writes `packaging/icons/icon-{16…1024}.png` and the vector master `icon.svg`. The 16 and 32 px icons have their own pixel-aligned drawings. Two more copies are drawn in code: the tray glyph (`crates/opennexusd/src/tray.rs`) and the studio sidebar mark (`crates/opennexus-studio/src/app.rs`). Keep all three in step.
- Icon pack: `cargo xtask vendor-icons <unpacked @tabler/icons package>` (it formats the generated `pack.rs` itself).
