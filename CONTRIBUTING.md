# Contributing to OpenNexus

Thanks for helping. This page covers the setup, the checks CI runs, and the few rules the project relies on.

## Setup
- **Rust stable** (edition 2024) with the wasm target: `rustup target add wasm32-unknown-unknown`.
- **Linux** build dependencies: `sudo apt-get install build-essential libudev-dev pkg-config libxdo-dev libgtk-3-dev libxkbcommon-dev libwayland-dev`, plus the [udev rule](packaging/udev/70-opennexus.rules) to reach the device.
- **Hardware** is optional for most work. `opennexusd --mock <dir>` writes every frame as a PNG instead of sending it to a Nexus. Quit iCUE before using a real strip.
- A demo config to play with: `cargo xtask demo-config demo`, then `--config demo` for the daemon or the studio.
- `internal/` is a private submodule with the maintainers' handoff notes and window-driving scripts. Nothing builds from it, so skip it if you can't clone it (plain `git clone` without `--recursive` does).

## Build and run
```bash
cargo xtask plugins                              # bundled plugins → target/plugins/ (+ target/onx/*.onx)
cargo run -p opennexusd --release -- --config demo --mock frames
cargo run -p opennexus-studio -- --config demo   # add --theme light|dark to override the OS
```

## Checks (CI runs these on Windows, Ubuntu and macOS)
```bash
cargo fmt --all --check
cargo xtask plugins
cargo clippy --workspace --all-targets -- -D warnings
CI=1 cargo test --workspace
```
- With `CI` set, the plugin sandbox tests fail instead of skipping when `cargo xtask plugins` hasn't run.
- On Windows, part of the Linux build can be checked with `cargo clippy --target x86_64-unknown-linux-gnu -p opennexus-core -p opennexus-render -p opennexus-providers -p opennexus-theme -p opennexus-ipc`. Crates with C build scripts (wasmtime, hidapi) need CI.
- Strip rendering is covered by golden PNGs: `crates/opennexus-render/tests/snapshots/` for the renderer, and `crates/opennexus-plugin-host/tests/snapshots/` for each built-in widget at 1–6 slots (one row per width; needs `cargo xtask plugins` first). After an intended visual change, run `UPDATE_SNAPSHOTS=1 cargo test -p opennexus-render -p opennexus-plugin-host`, look at the new images, and commit them with the change.
- Generated files with a check: the token table in [docs/themes.md](docs/themes.md) (`UPDATE_DOCS=1 cargo test -p opennexus-theme`) and the starter profile's icons in `crates/opennexus-core/defaults/icons/` (`UPDATE_ICONS=1 cargo test -p opennexus-icons`).
- `crates/opennexus-protocol/tests/parity.rs` pins the protocol bytes to frozen fixtures and a live touch capture. Protocol changes must keep it green; update [docs/device-commands.md](docs/device-commands.md) with them.

## Rules of the road
- **Clean room.** No Corsair code, assets or binaries, and no code from other Nexus projects. Protocol knowledge comes from static analysis of the installed iCUE binaries and read-only HID probing, and goes into [docs/protocol.md](docs/protocol.md) and [docs/device-commands.md](docs/device-commands.md).
- **`unsafe` lives in `opennexus-platform`**, in small, commented OS shims. The workspace denies it everywhere else. The one audited exception is `load_precompiled` in `opennexus-plugin-host`, which loads compiled plugin code from our own cache. Don't add more without a review.
- **Windows-only code is `cfg(windows)`**, dependencies included. Unused code fails clippy on Linux and macOS.
- **The TOML files are the source of truth.** The studio writes them and the daemon hot-reloads them; IPC carries only status, previews and commands such as "test action". Keep config changes backward compatible (`#[serde(default)]`, skip defaults when serializing) and bump `schema_version` only for breaking changes.
- **The plugin API (`crates/opennexus-plugin-api/wit/plugin.wit`) is versioned.** Within 0.1, only add functions; never change or remove one. A new capability-gated function returns nothing until the user grants it.
- **The daemon stays small.** It has a budget of under 20 MB and about 0% CPU when idle (an animated background adds its decoded frames, capped at 16 MB). Avoid polling and heavy dependencies in `opennexusd`, and put studio-only dependencies in the studio. Check it in mock mode (`opennexusd --mock <dir>`) with Task Manager or `ps`.
- **Design** follows [DESIGN.md](DESIGN.md) (the Label Tape identity) and the tokens in `crates/opennexus-theme/tokens.json`. Discuss bigger visual changes first. Theme files live in `crates/opennexus-theme/themes/`; their docs table is generated (see below).
- **Text files** are UTF-8 without a BOM. On Windows, don't round-trip files through PowerShell `Get-Content`/`Set-Content`, which re-encodes them.

## Pull requests
- Keep each PR to one change, with tests where the code is testable: protocol, layout, config, bundles, placement and plugins all have unit or sandbox tests.
- For UI changes, add a before/after screenshot. For strip changes, attach the changed snapshot or a mock frame.
- Say what you checked on real hardware, and on which OS.

## License
By contributing, you agree that your contributions are licensed under the [MIT License](LICENSE), like the rest of the project, without additional terms.
