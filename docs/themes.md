# Themes

A theme recolours the studio and can also change the strip's default colours. OpenNexus
ships with two, **Catppuccin Mocha** and **One Dark**, and you can add your own as a small
TOML file.

## Choose a theme

Open the studio's **Device** page and pick one under **Studio → Theme**. The list has
*Follow system*, *Light* and *Dark* (the standard colours), then every custom theme.
The studio changes colour at once, and the strip follows within a moment.

The choice is saved in `opennexus.toml`:

```toml
appearance = "catppuccin-mocha"
```

`appearance` takes `"system"`, `"light"`, `"dark"`, or a theme's id: its file name without
`.toml`.

*Follow system* leaves the strip in its standard look. *Light* and *Dark* also restyle the
strip, except for buttons that have their own accent:

- **Light** keeps the strip dark, because that reads best on the panel. Outlines, the
  pressed fill and the page dot take the studio's saffron
  ([`light-strip.toml`](../crates/opennexus-theme/themes/light-strip.toml)).
- **Dark** is a deeper black with a subtle blue outline
  ([`dark-strip.toml`](../crates/opennexus-theme/themes/dark-strip.toml)).

A custom theme restyles the strip with its `[strip]` colours.

## Make your own

1. On the Device page, click **Open themes folder**. It is `themes/` inside the
   [config folder](../README.md#config-and-logs).
2. Create a file there, for example `forest.toml`. Its id is `forest`.
3. Pick it on the Device page.

A minimal theme sets a base and the colours it wants to change:

```toml
name = "Forest"     # shown in the studio; defaults to the file name
base = "dark"       # "dark" or "light": every colour you leave out comes from here

[studio]
accent = "#5fb37a"
accent-hover = "#79c792"
bg-canvas = "#141a16"

[strip]
strip-bg = "#0b100d"
strip-button = "#1c2620"
```

- `[studio]` takes any colour token that does not start with `strip-`.
- `[strip]` takes the `strip-*` tokens.
- Colours are `"#rrggbb"`, or `"#rrggbbaa"` with alpha.
- The studio uses the theme's `base` appearance, whatever the OS is set to.

For complete examples that set every token, copy one of the bundled themes:
[`catppuccin-mocha.toml`](../crates/opennexus-theme/themes/catppuccin-mocha.toml) and
[`one-dark.toml`](../crates/opennexus-theme/themes/one-dark.toml). A file in your themes
folder with a bundled theme's id (`one-dark.toml`) replaces that bundled theme.

### Editing a theme

Save the file and the strip updates within a second. The studio picks up the change the
next time it redraws, for example when you switch back to it from your editor.

### When something is wrong

If the file has a typo, an unknown token, a token in the wrong table or a bad colour, the
theme is not used at all. The Device page lists every problem, and the studio and the strip
use the standard colours until the file is fixed. The OpenNexus service also writes the
problem to its log.

## What the strip uses

The `[strip]` colours are **defaults**. A screen, button or label with its own colour in the
editor keeps it, whatever the theme says. The [table below](#every-colour-token) says what
each `strip-*` token paints. Two details it leaves out:

- `strip-bg` shows only when the screen sets no colour, image or plugin.
- `strip-button-pressed` must be opaque because the label colour is picked against it.

With *Follow system*, labels stay white and button outlines stay grey.

## Every colour token

Every token a theme can set, with its standard dark and light colours. The table is generated
from `crates/opennexus-theme/tokens.json`, so don't edit it by hand:
[CONTRIBUTING.md](../CONTRIBUTING.md) has the command.

<!-- tokens:begin -->
| Token | Table | Dark default | Light default | What it paints |
|---|---|---|---|---|
| `accent` | `[studio]` | `#5b7cff` | `#3d63f5` | Primary buttons, links, sliders and selection |
| `accent-hover` | `[studio]` | `#7390ff` | `#2f52db` | The accent under the pointer |
| `bg-canvas` | `[studio]` | `#181715` | `#f6f4ef` | Page background |
| `bg-control` | `[studio]` | `#35332f` | `#e7e3db` | Buttons, text fields and drop-downs |
| `bg-control-hover` | `[studio]` | `#3f3d38` | `#dbd6cc` | A control under the pointer |
| `bg-selected` | `[studio]` | `#26335c` | `#dce6ff` | A pressed or selected control |
| `bg-sidebar` | `[studio]` | `#1b1a17` | `#edeae3` | Sidebar |
| `bg-surface` | `[studio]` | `#211f1c` | `#fffdf9` | Cards and panels |
| `bg-surface-raised` | `[studio]` | `#2c2a26` | `#fffdf9` | Windows, menus and pop-ups |
| `danger` | `[studio]` | `#ff453a` | `#d70015` | Delete buttons and errors |
| `edge-highlight` | `[studio]` | `#ffffff14` | `#ffffffb3` | Thin highlight along raised edges |
| `scrim` | `[studio]` | `#00000085` | `#00000052` | Shade behind dialogs, and window shadows |
| `separator` | `[studio]` | `#3a3834` | `#d5d0c6` | Lines and card outlines |
| `strip-accent` | `[strip]` | `#5b7cff` | `#5b7cff` | Strip: outline of a button without its own accent (themes only; the standard look keeps grey) |
| `strip-bg` | `[strip]` | `#0c0c0e` | `#0c0c0e` | Strip: screen background when a screen sets none (and the strip area in the studio) |
| `strip-button` | `[strip]` | `#1f2024` | `#1f2024` | Strip: button fill when a button sets none |
| `strip-button-pressed` | `[strip]` | `#34363d` | `#34363d` | Strip: pressed fill of a button without its own accent (keep it opaque); also its outline when `strip-accent` isn't set |
| `strip-dot` | `[strip]` | `#ffffff59` | `#ffffff59` | Strip: page dots |
| `strip-dot-active` | `[strip]` | `#fffffff2` | `#fffffff2` | Strip: the current page's dot |
| `strip-text` | `[strip]` | `#f2f2f5` | `#f2f2f5` | Strip: labels and icons left white (the default); studio: the selection outline on the strip preview |
| `strip-text-secondary` | `[strip]` | `#9c9ca3` | `#9c9ca3` | Strip: widget placeholders; studio: the keyboard focus ring on the strip |
| `strip-track` | `[strip]` | `#ffffff2e` | `#ffffff2e` | Reserved for widgets (progress tracks) |
| `success` | `[studio]` | `#32d74b` | `#248a3d` | Connected and done states |
| `tape-brick` | `[studio]` | `#b4472f` | `#b4472f` | Label tape: page title |
| `tape-graphite` | `[studio]` | `#6b6860` | `#6b6860` | Label tape: page title |
| `tape-indigo` | `[studio]` | `#4d5bcf` | `#4d5bcf` | Label tape: page title |
| `tape-neutral` | `[studio]` | `#504b44` | `#c2bbae` | Label tape: element and screen names |
| `tape-on-hue` | `[studio]` | `#ffffff` | `#ffffff` | Text on teal, indigo, brick and graphite tape |
| `tape-on-neutral` | `[studio]` | `#f1efe9` | `#1d1d1f` | Text on neutral tape |
| `tape-on-saffron` | `[studio]` | `#1b1306` | `#1b1306` | Text on saffron tape |
| `tape-saffron` | `[studio]` | `#f2a93b` | `#f2a93b` | Label tape: the current screen and active items |
| `tape-teal` | `[studio]` | `#2f7f78` | `#2f7f78` | Label tape: page title |
| `text-on-accent` | `[studio]` | `#ffffff` | `#ffffff` | Text on accent-coloured buttons |
| `text-primary` | `[studio]` | `#f4f1ea` | `#1f1d1a` | Main text |
| `text-secondary` | `[studio]` | `#a8a399` | `#625d56` | Captions and secondary text |
| `text-tertiary` | `[studio]` | `#757069` | `#8c877f` | Hints and placeholder text |
| `warning` | `[studio]` | `#ffb340` | `#b25000` | Warning text and icons |
| `warning-bg` | `[studio]` | `#3a2c12` | `#fff4e0` | Warning notice background |
<!-- tokens:end -->
