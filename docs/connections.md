# Connections

Connections link the strip to other things on your network or the internet:

| Kind | Talks to | Address |
|---|---|---|
| **HTTP** | any REST API | `https://api.example.com` |
| **MQTT** | a broker (Mosquitto, the Home Assistant add-on, Zigbee2MQTT…) | `mqtt://192.168.1.10:1883` or `mqtts://…:8883` |
| **WebSocket** | any WebSocket server | `ws://192.168.1.10:8080/live` or `wss://…` |
| **OBS Studio** | OBS's built-in WebSocket server (OBS 28 and later) | `ws://localhost:4455` |
| **Home Assistant** | a Home Assistant server | `http://homeassistant.local:8123` |

Once a connection is set up:

- Buttons can send a request, publish a message, switch an OBS scene, call a Home Assistant service and so on.
- Buttons can light up from a live value, for example while a lamp is on or OBS is recording.
- The bundled Value widget shows a live value, with a history graph when it is wide enough.
- Plugins can use the connections you pick for them.

Connections run in the OpenNexus service, so they work whenever the strip does. Live values show only on the strip, not in the studio's preview.

## Add a connection

Open the studio's **Device** page and click **+ Add connection** under *Connections*. Fill in:

- a name (buttons and widgets refer to it by name);
- the kind;
- the address;
- for some kinds, a user name and a password or token.

**Test** tries the connection, and **Save** keeps it. The list shows each connection's state: *Connected*, *Connecting…* or *Not connected* (with the reason). It also says when a connection is missing its password or token.

In `opennexus.toml` a connection looks like this:

```toml
[connections.home]
kind = "mqtt"
url = "mqtt://192.168.1.10:1883"
username = "strip"

[connections.ha]
kind = "home-assistant"
url = "http://homeassistant.local:8123"
```

| Field | For | Meaning |
|---|---|---|
| `kind` | all | `http`, `mqtt`, `websocket`, `obs` or `home-assistant` |
| `url` | all | the address (the schemes in the table above) |
| `username` | MQTT, HTTP | the user name, for MQTT and for HTTP basic auth |
| `auth` | HTTP, WebSocket | `none` (default), `bearer`, `basic` or `header` |
| `auth_header` | HTTP, WebSocket | the header the key goes in, with `auth = "header"` (e.g. `X-API-Key`) |
| `headers` | HTTP, WebSocket | extra headers, e.g. `headers = { Accept = "application/json" }` |
| `insecure` | `https`, `wss`, `mqtts` | `true` accepts a self-signed certificate (local servers). The connection is still encrypted, but the server's identity isn't checked |

### Passwords and tokens

Passwords and tokens are **never written to a file**. The studio passes what you type to the OpenNexus service, which keeps it in your system's keychain:

- Windows: Credential Manager
- macOS: the Keychain
- Linux: the Secret Service (GNOME Keyring, KWallet)

The entry is filed under *OpenNexus*, `connection:<name>`. Plugins never see the password or token, because the service adds it to their requests itself.

What goes there for each kind:

- **Home Assistant:** a *long-lived access token*. In Home Assistant, open your profile → *Security* → *Long-lived access tokens* → *Create token*.
- **OBS Studio:** the password from *Tools → WebSocket Server Settings* (leave it empty if authentication is off there). Turn *Enable WebSocket server* on in the same window.
- **MQTT:** the password for `username`.
- **HTTP and WebSocket:** the token, password or key that `auth` sends.

Renaming a connection forgets its saved password or token, so type it again when you save. Buttons, live states and widgets (in every profile and among your saved buttons) follow the new name. A widget or background whose plugin isn't installed keeps the old one.

## Buttons

In the inspector's **Actions** tab, the action list has a *With a connection* group:

| Action | Does | In the profile |
|---|---|---|
| HTTP request | sends GET, POST, PUT, PATCH or DELETE to a path on an HTTP (or Home Assistant) connection, or to a full address | `{ action = "http", connection = "api", url = "/lights/1", method = "PUT", body = '{"on":true}' }` |
| MQTT message | publishes a message (QoS 0, optionally retained) | `{ action = "mqtt", connection = "home", topic = "home/lamp/set", payload = "TOGGLE" }` |
| WebSocket message | sends a text message | `{ action = "websocket", connection = "deck", message = '{"type":"next"}' }` |
| OBS Studio | switches scene, starts or stops streaming or recording, mutes or unmutes an input, saves the replay buffer | `{ action = "obs", connection = "obs", command = "scene", target = "Live" }` |
| Home Assistant | calls any service, on one entity or none, with optional service data | `{ action = "home_assistant", connection = "ha", service = "light.toggle", entity = "light.desk" }` |

- `method` defaults to POST. A JSON body gets `Content-Type: application/json` added in the studio.
- OBS's `command` is `scene`, `toggle_stream`, `toggle_record`, `toggle_mute` or `save_replay`. `target` is the scene for `scene` and the input for `toggle_mute`.
- Home Assistant's `data` is a JSON object: `data = '{"brightness_pct": 40}'`. To toggle anything, use `homeassistant.toggle`.
- The list button next to a field fetches OBS scenes and inputs, or Home Assistant services and entities, from the live server. The list has a search box, and you can still type a value by hand.

After a tap, the button's outline **flashes green** when the action worked and **red** when it failed. For HTTP, "worked" means the server answered 2xx. The reason for a failure goes to the service's [log](../README.md#config-and-logs).

## Live state: buttons that light up

Under **Live state** in the inspector's *Look* tab, switch on **Light up from a live value**. The button then looks pressed (filled with its accent colour) while the value is *on*:

```toml
[[screen.element]]
kind = "button"
label = { text = "Desk" }
accent = "#f2a93b"
state = { connection = "ha", source = "light.desk" }
on_tap = { action = "home_assistant", connection = "ha", service = "light.toggle", entity = "light.desk" }
```

| Field | Meaning |
|---|---|
| `source` | MQTT: a topic. Home Assistant: an entity id. OBS: `recording`, `streaming`, `scene` or `muted:<input>`. HTTP: a path, polled. WebSocket: a message sent once connected, such as a subscription request (often empty) |
| `pointer` | a [JSON pointer](https://datatracker.ietf.org/doc/html/rfc6901) into the value, such as `/state/on`. Empty: all of it, or the entity's state for Home Assistant (`/attributes/brightness` reads an attribute) |
| `on` | the value that means on, in any case. Empty: `on`, `true`, `1`, `yes` or `open`. For OBS's `scene`, the scene name |
| `interval` | HTTP: seconds between polls (default 30, at least 1) |

While the connection is down, the button isn't drawn lit.

Live states work without a tap, and so do widgets and screen backgrounds that use a connection. Importing a screens file that has any lists them all and asks you to trust them first.

## The Value widget

Drag **Value** from the widget library, pick a connection and type the source. The widget shows the value with a label and unit. From 3 slots wide it also shows a graph of numeric values. It reads the same sources as live states, plus:

- `label` (default: the last part of the source);
- `unit` (`°C`, `W`, `%`…);
- `decimals` (-1 keeps numbers as they come);
- the graph colour, and whether to show the graph;
- `interval` for HTTP polling.

`true` and `on` read *On*, and `false` and `off` read *Off*. While the connection is down, the widget shows *—*.

## Plugins

A plugin can use a connection only when you pick it in that widget's settings (a setting of type `connection`). It can also reach the hosts and MQTT topics its manifest lists under `[network]`, which the Plugins page shows next to its capabilities. See [Connections in the plugin guide](plugin-guide.md#connections-api-02).

## When something doesn't work

- **Not connected: connection refused.** Nothing is listening at that address and port. Check the address, and that the server (OBS, the broker) is running.
- **No route to host.** The machine is off or on another network. On macOS this also appears at once when OpenNexus may not use the local network. macOS asks the first time, and you can change the answer in *System Settings → Privacy & Security → Local Network*.
- **The broker refused the user name or password** / **OBS refused the password** / **Home Assistant refused the access token.** Retype the secret in the connection's editor.
- **TLS errors** with a local server's own certificate: switch on *Accept self-signed certificates*.
- **A connection drops.** The service retries after 1 second, then after twice as long each time, up to once a minute. An action tapped while the connection is down fails at once (red flash) instead of waiting.
- **Anything else.** The service's [log](../README.md#config-and-logs) records connects, drops and every failed action with its reason. Passwords and tokens never appear in it.
