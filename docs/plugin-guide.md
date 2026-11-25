# Writing an OpenNexus plugin

A plugin is a **WebAssembly component** that draws on the 640×48 strip. It can be a **widget** in 1–6 slots, or a screen's **background** (see [Background plugins](#background-plugins)). This guide says "widget" for both where they work the same. The OpenNexus service (`opennexusd`) runs each plugin in a sandbox:
- Each widget instance has its own memory, capped at 16 MiB.
- Every call is metered. A runaway loop is stopped after about 50 M instructions.
- The plugin reaches the OS and the network only through the host functions in the API, and only when it holds the matching capability.
- If a plugin crashes, only its own slot shows an error. The rest of the strip keeps working.

The contract is [`crates/opennexus-plugin-api/wit/plugin.wit`](../crates/opennexus-plugin-api/wit/plugin.wit). In `plugin.toml`, set `api = "0.2"` if you use the [connection calls](#connections-api-02). Otherwise `"0.1"` is enough, and OpenNexus runs both.

## Lifecycle
| Export | When it is called | What it returns |
|---|---|---|
| `init(settings-json)` | Once, with the element's `settings` table from the profile TOML | `ok`, or an error message shown in the slot |
| `update()` | When the widget's previous `update` said it was due (it is called once right after creation) | Milliseconds until the next redraw (e.g. `1000` for a clock, `33` while animating), or `none` to wait for a touch |
| `render(width, height)` | After an update, a touch, or any other redraw | A list of draw ops in widget-local pixels |
| `on-touch(touch)` | When the user taps or holds the widget (`x` is widget-local). The API also defines `press` and `release`, but the host doesn't send them | `true` if it wants a redraw |

Widgets on hidden screens are not updated, so they cost nothing while off-screen.

## Drawing
A widget of *n* slots is `100n + 8(n−1)` px wide. `render` receives its inner size, for example 98×40 for one slot.

The draw ops are `fill-rect`, `stroke-rect`, `circle`, `line`, `text`, `image` (raw RGBA) and `push-clip`/`pop-clip`.
- Everything is clipped to the widget's rect, so a plugin cannot draw over other elements.
- For `text`, `y` is the vertical centre and `x` is the anchor for the `align` value.
- `measure-text` returns a string's width in the strip font, which you need for scrolling and for fitting text to the width.
- A frame may have at most 4096 ops; more disables the widget. An `image` with more than 480 KiB of RGBA data is skipped.

### Reduced motion
`prefers-reduced-motion()` (always available) is true when the user turned on **Reduce motion** in the studio's Device page, or left it on *System* and turned animations off in the OS. When it is true:
- skip decorative movement: no scrolling text, slides or fades;
- change content in place, and shorten text that doesn't fit with "…";
- don't ask for 33 ms updates just to animate.

Information that moves on its own, such as a progress bar or a clock's seconds, still updates. The built-in Now Playing and Clock widgets are the examples. When the setting changes, the host restarts the widgets, so reading it in `update` and `render` is enough.

## Capabilities
Declare what the plugin needs in `plugin.toml`. Until the user grants a capability, its functions return nothing. Connection calls that return a `result` give the error `capability … is not granted`.

| Capability | Gives access to |
|---|---|
| `clock` | `now()`: the local date and time |
| `sensors` | `sensors(prefix)`: CPU, RAM, GPU usage and temperatures (`cpu.usage`, `mem.usage`, `mem.used`, `gpu0.usage`, `gpu0.temp`, `gpu0.mem`, `temp.*`). Pass the narrowest prefix you need: the host loads a backend only for the groups requested (the GPU library alone costs about 20 MB). |
| `media` | `media-now`, `media-art`, `media-control`: now-playing info, album art and play/pause/next/prev. [Platform support](../README.md#platform-support) lists the players each OS covers |
| `http` | `http-send`, `http-result`: web requests to the hosts in `[network] hosts`, or on an HTTP or Home Assistant connection the user picked (API 0.2) |
| `mqtt` | `mqtt-subscribe`, `mqtt-publish`, `mqtt-take` on an MQTT connection the user picked, within `[network] subscribe` and `publish` (API 0.2) |
| `websocket` | `ws-open`, `ws-send`, `ws-take`, `ws-close`: to the hosts in `[network] hosts`, or a WebSocket, OBS or Home Assistant connection the user picked (API 0.2) |
| `actions` | Reserved |

Bundled plugins receive the capabilities they declare. A third-party plugin gets none until the user grants them, with the switches on the studio's Plugins page or in `opennexus.toml`:

```toml
[grants]
my-widget = ["clock", "sensors"]
```

The Plugins page also flags a plugin that is waiting for a grant.

## Rust quick start
Work in a clone of the OpenNexus repository:

1. Install the wasm target once: `rustup target add wasm32-unknown-unknown`.
2. Create `plugins/hello/` with the three files below.
3. Add `"plugins/hello"` to `members` in the root `Cargo.toml`.
4. Run `cargo xtask plugins`. It builds every crate in `plugins/` and wraps each one into a WebAssembly component.

```toml
# plugins/hello/Cargo.toml
[package]
name = "opennexus-plugin-hello"   # must be opennexus-plugin-<folder name>
version.workspace = true
edition.workspace = true
license.workspace = true
publish = false

[lib]
crate-type = ["cdylib", "rlib"]

[lints]
workspace = true

[dependencies]
opennexus-plugin-sdk = { path = "../../crates/opennexus-plugin-sdk" }
```

```rust
// plugins/hello/src/lib.rs
use opennexus_plugin_sdk::{DrawOp, Touch, Widget, color, export_widget, text};

struct Hello;

impl Widget for Hello {
    fn init(_settings: String) -> Result<(), String> { Ok(()) }
    fn update() -> Option<u32> { None }
    fn render(w: u32, h: u32) -> Vec<DrawOp> {
        vec![text("Hello", w as f32 / 2.0, h as f32 / 2.0, 14.0, color(242, 242, 247))]
    }
    fn on_touch(_t: Touch) -> bool { false }
}

export_widget!(Hello with_types_in opennexus_plugin_sdk::bindings);
```

```toml
# plugins/hello/plugin.toml
id = "hello"
name = "Hello"
version = "0.1.0"
api = "0.1"
min_slots = 1
max_slots = 6
capabilities = []
```

The build writes `target/plugins/hello/{plugin.wasm, plugin.toml}`, and a development build of `opennexusd` loads that folder automatically. The built-in [clock](../plugins/clock/src/lib.rs) and [sensors](../plugins/sensors/src/lib.rs) plugins are complete examples.

Then use the widget in a profile:

```toml
[[screen.element]]
kind = "widget"
size = 2
plugin = "hello"
settings = { anything = "you like" }
```

## Background plugins

A plugin can also be a screen's **background**: it draws across the whole 640×48 strip, over
the screen's background colour and image and under its buttons and widgets. Declare it in
`plugin.toml`:

```toml
kinds = ["background"]          # or ["widget", "background"] for both; the default is ["widget"]
```

A background uses the same world and exports as a widget, with these differences:

- `render` is always called at 640×48.
- `on-touch` is never called, because touches go to the elements on top.
- Each redraw covers the whole strip, so keep the op count low. The built-in
  [Aurora](../plugins/aurora/src/lib.rs) draws 80 rectangles.

`update` schedules redraws the same way: return `Some(50)` to animate at 20 fps, or `None`
when still. Hold still when `prefers-reduced-motion` is on.

Pick it for a screen in the studio (select no element, then **Background plugin** in the
inspector), or in the profile:

```toml
[[screen]]
name = "Home"
background = { plugin = "aurora", settings = { speed = "calm" } }
```

The studio lists background-only plugins under the screen's background, not in the widget
library. OpenNexus refuses to place a plugin as something its `kinds` doesn't include.

## Connections (API 0.2)
Plugins can use the user's [connections](connections.md): HTTP APIs, MQTT brokers, WebSockets, OBS Studio and Home Assistant. A plugin can reach only two things:

1. **Connections the user picks.** Declare a setting of type `connection`. The studio shows it as a drop-down of the user's connections of the kinds you accept. Your plugin may use exactly the connections its `connection` settings name:

   ```toml
   [[settings]]
   key = "connection"
   label = "Broker"
   type = "connection"
   connections = ["mqtt"]     # http, mqtt, websocket, obs, home-assistant; empty = any
   ```

2. **Hosts and topics the manifest declares.** Direct URLs must be on a host in `[network] hosts` (`*.example.com` covers its subdomains). MQTT topics must fall within `subscribe` and `publish` (`+` and `#` work as in MQTT). The Plugins page shows these lists when it asks the user for the grant:

   ```toml
   capabilities = ["http", "mqtt"]

   [network]
   hosts = ["api.open-meteo.com"]
   subscribe = ["zigbee2mqtt/+"]
   publish = ["zigbee2mqtt/+/set"]
   ```

The host adds addresses and credentials. A request on a connection takes a path (`/api/states`), not a full URL. A socket on an OBS or Home Assistant connection arrives already logged in, so your first message can be a request. Your plugin never sees a password or token.

These calls never block. Start a request, return from `update`, and pick the result up later. The host calls `update` early when a result or message arrives, so return a long interval (or `none`) instead of polling:

```rust
use opennexus_plugin_sdk::{host, HttpRequest};

// In update():
match state.pending {
    None => {
        state.pending = host::http_send(&HttpRequest {
            method: "GET".into(),
            url: "https://api.open-meteo.com/v1/forecast?latitude=45.46&longitude=9.19&current=temperature_2m".into(),
            connection: String::new(),
            headers: vec![],
            body: vec![],
        })
        .ok();
    }
    Some(id) => {
        if let Some(result) = host::http_result(id) {
            state.pending = None;
            if let Ok(resp) = result {
                // resp.status, resp.headers, resp.body (at most 1 MiB)
            }
        }
    }
}
Some(600_000) // check again in 10 minutes, or earlier when the response lands
```

For a single live value, `watch` is simpler. It reads the same sources as a button's live state. The host keeps the value fresh through a subscription, a poll every `interval-s` seconds, OBS events or Home Assistant state changes.

The capability it needs depends on the connection: `mqtt` for MQTT, `http` for HTTP, and `websocket` for WebSocket, OBS or Home Assistant. An MQTT topic must also fall within `[network] subscribe`. If either is missing, `watch` returns `None`, the same as when no value has arrived yet:

```rust
let temp = host::watch(&WatchSpec {
    connection: settings.connection.clone(),   // from a `connection` setting
    source: "sensor.living_room".into(),        // MQTT topic, entity id, OBS status, HTTP path…
    pointer: "/attributes/temperature".into(),  // JSON pointer, "" for all of it
    interval_s: 0,                              // HTTP polling; 0 = 30 s
});
```

Limits for each plugin instance:

| | Limit |
|---|---|
| HTTP requests | 4 in flight, 10 started per second, 10 s timeout, 64 headers |
| Open sockets | 2 |
| Queued messages | 64 (the oldest are dropped first) |
| Any body, payload or message | 1 MiB |

Connections run in the service, so in the studio's preview these calls fail with an explanation. The bundled [Value widget](../plugins/value/src/lib.rs) is a complete example.

## Settings in the studio
Declare your widget's settings in `plugin.toml`, and the studio shows labelled controls for them in the inspector. Without that section, people edit a raw key/value table. Either way your `init` receives the element's `settings` table as JSON.

```toml
[[settings]]
key = "format"            # the key init() receives
label = "Clock"           # what the studio shows
type = "choice"           # switch | choice | number | text | color | connection
default = "24h"           # what your plugin uses when the key is absent
choices = [{ value = "24h", label = "24-hour" }, { value = "12h", label = "12-hour" }]

[[settings]]
key = "interval_ms"
label = "Refresh every"
type = "number"
default = 1000
min = 500
max = 10000
step = 500
unit = "ms"
```

- `switch` is a boolean; `text` and `choice` are strings; `color` is `#rrggbb`. A `color` setting with `auto = "Match the album art"` also gets a switch that stores the string `"auto"`.
- `number` writes an integer when `default` is an integer, otherwise a float, clamped to `min`..=`max`.
- `help` adds one line of help under the control.
- The studio stores a key only when it differs from `default`, so keep `default` equal to what your code does without it.
- Every key, declared or not, stays editable under **Advanced**.
- The manifest refuses a `choice` without `choices`, the same `key` twice, and an unknown `type`.

## Packaging and installing
A plugin ships as a `.onx` file: a zip with `plugin.toml` and `plugin.wasm` at the root (or inside one top-level folder), plus any files you keep under `assets/`. `cargo xtask plugins` also writes `target/onx/<id>.onx` for each crate in `plugins/`, including that crate's `assets/` folder.

On the studio's **Plugins** page, users can:
- install a `.onx` with **Install plugin…**, or by dropping it on the window;
- install an unpacked folder while developing, with **Install an unpacked plugin folder…**;
- update a plugin by installing the same id again, which replaces the old version;
- remove a plugin with **Uninstall**, which deletes its folder.

The studio copies plugins into `<config>/plugins/<id>/`, and the running service picks them up on its next reload.

The installer checks that:
- `plugin.toml` parses, has no unknown keys, and its `api` is `0.1` or `0.2`.
- the `id` uses only lowercase letters, digits, `-` and `_`, and is not the id of a built-in plugin.
- `min_slots`/`max_slots` are within 1–6.
- `kinds` is not empty and only lists `widget` and `background`.
- `plugin.wasm` is a component, not a core module.
- the archive unpacks to at most 64 MB and 2000 files, with no paths that escape the folder.

## Other languages
The host links only the `opennexus:plugin` interfaces. It does not provide WASI, so components must not import `wasi:*`. Rust built for `wasm32-unknown-unknown` meets this requirement. Toolchains that always emit WASI imports (JS, Python, Go) will need a WASI shim, which the host does not include yet.
