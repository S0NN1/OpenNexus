//! The TOML files are the single source of truth: `opennexus.toml`, and one
//! `profiles/<name>/profile.toml` per profile with its images beside it.

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("{path}: {source}")]
    Parse { path: PathBuf, source: toml::de::Error },
    #[error("{path}: schema_version {found} is newer than supported ({SCHEMA_VERSION})")]
    FutureSchema { path: PathBuf, found: u32 },
    #[error("no profiles found in {0}")]
    NoProfiles(PathBuf),
    #[error("profile {0:?} has no screens")]
    EmptyProfile(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color(pub [u8; 4]);

impl Color {
    pub const BLACK: Self = Self([0, 0, 0, 255]);
    pub const WHITE: Self = Self([255, 255, 255, 255]);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self([r, g, b, 255])
    }
}

impl FromStr for Color {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let h = s
            .strip_prefix('#')
            .ok_or_else(|| format!("colour {s:?} must start with '#'"))?;
        let byte = |i: usize| {
            u8::from_str_radix(h.get(i..i + 2).unwrap_or("x"), 16).map_err(|_| format!("bad colour {s:?}"))
        };
        match h.len() {
            6 => Ok(Self([byte(0)?, byte(2)?, byte(4)?, 255])),
            8 => Ok(Self([byte(0)?, byte(2)?, byte(4)?, byte(6)?])),
            _ => Err(format!("colour {s:?} must be #rrggbb or #rrggbbaa")),
        }
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [r, g, b, a] = self.0;
        if a == 255 {
            write!(f, "#{r:02x}{g:02x}{b:02x}")
        } else {
            write!(f, "#{r:02x}{g:02x}{b:02x}{a:02x}")
        }
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?.parse().map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Next,
    Prev,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKey {
    PlayPause,
    Next,
    Prev,
    VolumeUp,
    VolumeDown,
    Mute,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Screen {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        direction: Option<Direction>,
    },
    Profile {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        direction: Option<Direction>,
    },
    Url {
        url: String,
    },
    Launch {
        command: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        args: Vec<String>,
    },
    Brightness {
        value: u8,
    },
    Keys {
        keys: String,
    },
    Media {
        key: MediaKey,
    },
    Http {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        connection: Option<String>,
        /// A full URL, or a path and query on the connection's URL when `connection` is set.
        url: String,
        #[serde(default, skip_serializing_if = "HttpMethod::is_post")]
        method: HttpMethod,
        #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
        headers: std::collections::BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        body: String,
    },
    Mqtt {
        connection: String,
        topic: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        payload: String,
        #[serde(default, skip_serializing_if = "is_false")]
        retain: bool,
    },
    Websocket {
        connection: String,
        message: String,
    },
    Obs {
        connection: String,
        command: ObsCommand,
        /// The scene (`scene`) or input (`toggle_mute`) it acts on.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        target: String,
    },
    HomeAssistant {
        connection: String,
        service: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        entity: String,
        /// A JSON object, e.g. `{"brightness_pct": 40}`.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        data: String,
    },
}

/// Seconds between polls of an HTTP watch that sets no interval.
pub const DEFAULT_POLL: u32 = 30;

impl Action {
    #[deny(clippy::wildcard_enum_match_arm)]
    pub fn connection(&self) -> Option<&str> {
        match self {
            Action::Http { connection, .. } => connection.as_deref(),
            Action::Mqtt { connection, .. }
            | Action::Websocket { connection, .. }
            | Action::Obs { connection, .. }
            | Action::HomeAssistant { connection, .. } => Some(connection),
            Action::Screen { .. }
            | Action::Profile { .. }
            | Action::Url { .. }
            | Action::Launch { .. }
            | Action::Brightness { .. }
            | Action::Keys { .. }
            | Action::Media { .. } => None,
        }
    }

    pub fn is_connector(&self) -> bool {
        matches!(
            self,
            Action::Http { .. }
                | Action::Mqtt { .. }
                | Action::Websocket { .. }
                | Action::Obs { .. }
                | Action::HomeAssistant { .. }
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum HttpMethod {
    Get,
    #[default]
    Post,
    Put,
    Patch,
    Delete,
}

impl HttpMethod {
    pub const ALL: [HttpMethod; 5] = [Self::Get, Self::Post, Self::Put, Self::Patch, Self::Delete];

    fn is_post(&self) -> bool {
        *self == Self::Post
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObsCommand {
    Scene,
    ToggleStream,
    ToggleRecord,
    ToggleMute,
    SaveReplay,
}

impl ObsCommand {
    pub const ALL: [ObsCommand; 5] = [
        Self::Scene,
        Self::ToggleStream,
        Self::ToggleRecord,
        Self::ToggleMute,
        Self::SaveReplay,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConnectionKind {
    Http,
    Mqtt,
    Websocket,
    /// OBS Studio's WebSocket server, v5.
    Obs,
    HomeAssistant,
}

impl ConnectionKind {
    pub const ALL: [ConnectionKind; 5] = [
        Self::Http,
        Self::Mqtt,
        Self::Websocket,
        Self::Obs,
        Self::HomeAssistant,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Mqtt => "mqtt",
            Self::Websocket => "websocket",
            Self::Obs => "obs",
            Self::HomeAssistant => "home-assistant",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Http => "HTTP (REST API)",
            Self::Mqtt => "MQTT broker",
            Self::Websocket => "WebSocket",
            Self::Obs => "OBS Studio",
            Self::HomeAssistant => "Home Assistant",
        }
    }

    /// The first is the usual one.
    pub fn schemes(self) -> &'static [&'static str] {
        match self {
            Self::Http | Self::HomeAssistant => &["http", "https"],
            Self::Mqtt => &["mqtt", "mqtts"],
            Self::Websocket | Self::Obs => &["ws", "wss"],
        }
    }

    pub fn example(self) -> &'static str {
        match self {
            Self::Http => "https://api.example.com",
            Self::Mqtt => "mqtt://192.168.1.10:1883",
            Self::Websocket => "ws://192.168.1.10:8080/live",
            Self::Obs => "ws://localhost:4455",
            Self::HomeAssistant => "http://homeassistant.local:8123",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Auth {
    #[default]
    None,
    Bearer,
    Basic,
    Header,
}

impl Auth {
    fn is_none(&self) -> bool {
        *self == Self::None
    }
}

/// Its secret (password or token) is never in a file: the daemon keeps it in the OS keychain
/// under the connection's name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connection {
    pub kind: ConnectionKind,
    pub url: String,
    /// MQTT and HTTP basic auth; the password is the keychain secret.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub username: String,
    /// HTTP and WebSocket only: MQTT, OBS and Home Assistant always use the secret their own way.
    #[serde(default, skip_serializing_if = "Auth::is_none")]
    pub auth: Auth,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub auth_header: String,
    /// Accept a self-signed or otherwise untrusted certificate (local servers).
    #[serde(default, skip_serializing_if = "is_false")]
    pub insecure: bool,
    /// HTTP and WebSocket only; not for secrets.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub headers: std::collections::BTreeMap<String, String>,
}

impl Connection {
    pub fn new(kind: ConnectionKind, url: impl Into<String>) -> Self {
        Self {
            kind,
            url: url.into(),
            username: String::new(),
            auth: Auth::None,
            auth_header: String::new(),
            insecure: false,
            headers: Default::default(),
        }
    }

    pub fn problem(&self) -> Option<String> {
        let schemes = self.kind.schemes();
        let Some((scheme, rest)) = self.url.split_once("://") else {
            return Some(format!("The address must start with {}://", schemes[0]));
        };
        if !schemes.iter().any(|s| s.eq_ignore_ascii_case(scheme)) {
            return Some(format!(
                "{} addresses start with {}",
                self.kind.label(),
                schemes
                    .iter()
                    .map(|s| format!("{s}://"))
                    .collect::<Vec<_>>()
                    .join(" or ")
            ));
        }
        let host = rest.split(['/', '?', '#']).next().unwrap_or("");
        let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
        if host.is_empty() || host.starts_with(':') {
            return Some("The address needs a host name, such as 192.168.1.10".into());
        }
        if self.auth == Auth::Header && self.auth_header.trim().is_empty() {
            return Some("Name the header the key goes in, such as X-API-Key".into());
        }
        None
    }

    pub fn uses_secret(&self) -> bool {
        match self.kind {
            ConnectionKind::Http | ConnectionKind::Websocket => self.auth != Auth::None,
            ConnectionKind::Mqtt => !self.username.is_empty(),
            ConnectionKind::Obs | ConnectionKind::HomeAssistant => true,
        }
    }
}

/// `source` is an MQTT topic, a Home Assistant entity id, an OBS status (`streaming`, `recording`,
/// `scene`, `muted:<input>`), a polled HTTP path, or a message sent after connecting to a
/// WebSocket (often empty).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Watch {
    pub connection: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// A JSON pointer into the value, e.g. `/attributes/temperature`. Empty: all of it, or for Home
    /// Assistant the entity's state.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pointer: String,
    /// HTTP only: seconds between polls (default [`DEFAULT_POLL`], at least 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<u32>,
}

/// Draws the button pressed while a live value is on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveState {
    pub connection: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pointer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<u32>,
    /// The value that means on, in any case. Empty: `on`, `true`, `1`, `yes` or `open`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub on: String,
}

impl LiveState {
    pub fn watch(&self) -> Watch {
        Watch {
            connection: self.connection.clone(),
            source: self.source.clone(),
            pointer: self.pointer.clone(),
            interval: self.interval,
        }
    }

    pub fn is_on(&self, value: &str) -> bool {
        let v = value.trim();
        if self.on.is_empty() {
            ["on", "true", "1", "yes", "open"]
                .iter()
                .any(|t| v.eq_ignore_ascii_case(t))
        } else {
            v.eq_ignore_ascii_case(self.on.trim())
        }
    }
}

/// iCUE's text and icon size presets, XS to XL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextSize {
    Xs,
    S,
    #[default]
    M,
    L,
    Xl,
}

impl TextSize {
    pub fn text_px(self) -> f32 {
        [8.0, 10.0, 12.0, 14.0, 16.0][self as usize]
    }
    pub fn icon_px(self) -> f32 {
        [12.0, 16.0, 24.0, 28.0, 32.0][self as usize]
    }
}

fn white() -> Color {
    Color::WHITE
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextSpec {
    pub text: String,
    #[serde(default = "white")]
    pub color: Color,
    #[serde(default)]
    pub size: TextSize,
}

/// `image` is a file in the profile folder, tinted with `color` when set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IconSpec {
    pub image: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    #[serde(default)]
    pub size: TextSize,
}

/// `image` is relative to the profile folder: on a screen it may be an animated GIF, APNG or
/// WebP, on a button it is a still PNG. `plugin` draws over both, under the elements.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Background {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<PathBuf>,
    /// Buttons only, 0.0..=1.0; overrides the screen's `button_opacity`. Only the fill and image
    /// fade, never the outline, label, icon or pressed fill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    /// Screens only: id of a plugin with `kinds = ["background"]` in its `plugin.toml`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    #[serde(default, skip_serializing_if = "toml::Table::is_empty")]
    pub settings: toml::Table,
}

pub fn opacity(v: Option<f32>) -> f32 {
    v.filter(|o| o.is_finite()).map_or(1.0, |o| o.clamp(0.0, 1.0))
}

// A screen holds a handful of elements; boxing the button's fields would only add noise.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ElementKind {
    Button {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<TextSpec>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<IconSpec>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        background: Option<Background>,
        /// Outline colour, also used as the pressed fill.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        accent: Option<Color>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<LiveState>,
    },
    Widget {
        plugin: String,
        #[serde(default, skip_serializing_if = "toml::Table::is_empty")]
        settings: toml::Table,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Element {
    /// Start slot (0..6). None: right after the previous element.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<u8>,
    /// In slots, 1..=6.
    #[serde(default = "one")]
    pub size: u8,
    #[serde(flatten)]
    pub kind: ElementKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_tap: Option<Action>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_hold: Option<Action>,
}

fn one() -> u8 {
    1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Screen {
    pub name: String,
    #[serde(default)]
    pub background: Background,
    /// 0.0..=1.0, for every button's fill and image and every widget's box (not what it draws).
    /// A button's own `background.opacity` wins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button_opacity: Option<f32>,
    #[serde(default, rename = "element")]
    pub elements: Vec<Element>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    #[serde(default = "schema")]
    pub schema_version: u32,
    pub name: String,
    #[serde(rename = "screen")]
    pub screens: Vec<Screen>,
    /// Folder the profile was loaded from, for resolving its images.
    #[serde(skip)]
    pub dir: PathBuf,
}

fn schema() -> u32 {
    SCHEMA_VERSION
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutoSwitchRule {
    /// Executable name, case-insensitive (e.g. `game.exe`).
    pub app: String,
    pub profile: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReduceMotion {
    #[default]
    System,
    On,
    Off,
}

impl ReduceMotion {
    pub fn resolve(self, system: impl FnOnce() -> bool) -> bool {
        match self {
            Self::System => system(),
            Self::On => true,
            Self::Off => false,
        }
    }

    fn is_default(&self) -> bool {
        *self == Self::System
    }
}

fn is_true(b: &bool) -> bool {
    *b
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppConfig {
    #[serde(default = "schema")]
    pub schema_version: u32,
    /// Profile shown at start. None: the first alphabetically.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_profile: Option<String>,
    /// Backlight 0..=100.
    #[serde(default = "default_brightness")]
    pub brightness: u8,
    /// Animation frame cap; the daemon clamps it to 1..=60.
    #[serde(default = "default_fps")]
    pub max_fps: u8,
    /// First match wins.
    #[serde(default, rename = "auto_switch", skip_serializing_if = "Vec::is_empty")]
    pub auto_switch: Vec<AutoSwitchRule>,
    /// Capabilities granted to third-party plugins, by plugin id. Bundled plugins need no grant.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub grants: std::collections::BTreeMap<String, Vec<String>>,
    /// Capabilities the user refused, by plugin id. Only the studio reads this, to stop asking; the
    /// daemon grants exactly `grants`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub denied: std::collections::BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "ReduceMotion::is_default")]
    pub reduce_motion: ReduceMotion,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub tray_icon: bool,
    #[serde(default, skip_serializing_if = "Appearance::is_default")]
    pub appearance: Appearance,
    /// Nothing reads this. Removing it would make `deny_unknown_fields` reject files that set it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub tip_dismissed: bool,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub connections: std::collections::BTreeMap<String, Connection>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// `Theme` is a bundled theme's id or that of `<config dir>/themes/<id>.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
    Theme(String),
}

impl Appearance {
    fn is_default(&self) -> bool {
        *self == Self::System
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Theme(id) => id,
        }
    }
}

impl From<&str> for Appearance {
    fn from(s: &str) -> Self {
        match s {
            "system" | "" => Self::System,
            "light" => Self::Light,
            "dark" => Self::Dark,
            id => Self::Theme(id.to_string()),
        }
    }
}

impl Serialize for Appearance {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Appearance {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self::from(String::deserialize(d)?.as_str()))
    }
}

fn default_brightness() -> u8 {
    70
}
fn default_fps() -> u8 {
    30
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            active_profile: None,
            brightness: default_brightness(),
            max_fps: default_fps(),
            auto_switch: Vec::new(),
            grants: Default::default(),
            denied: Default::default(),
            reduce_motion: ReduceMotion::System,
            tray_icon: true,
            appearance: Appearance::System,
            tip_dismissed: false,
            connections: Default::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Library {
    pub root: PathBuf,
    pub app: AppConfig,
    pub profiles: Vec<Profile>,
}

fn read(path: &Path) -> Result<String, ConfigError> {
    std::fs::read_to_string(path).map_err(|source| ConfigError::Io {
        path: path.into(),
        source,
    })
}

fn check_schema(path: &Path, found: u32) -> Result<(), ConfigError> {
    if found > SCHEMA_VERSION {
        Err(ConfigError::FutureSchema {
            path: path.into(),
            found,
        })
    } else {
        Ok(())
    }
}

impl Screen {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            background: Background::default(),
            button_opacity: None,
            elements: Vec::new(),
        }
    }

    pub fn button_opacity(&self, bg: Option<&Background>) -> f32 {
        opacity(bg.and_then(|b| b.opacity).or(self.button_opacity))
    }

    pub fn placements(&self) -> Vec<crate::layout::Placement> {
        crate::layout::place_at(self.elements.iter().map(|e| (e.slot, e.size)))
    }

    pub fn images(&self) -> impl Iterator<Item = &Path> {
        self.background
            .image
            .as_deref()
            .into_iter()
            .chain(self.elements.iter().flat_map(Element::images))
    }

    pub fn for_each_image(&mut self, mut f: impl FnMut(&mut PathBuf)) {
        if let Some(p) = &mut self.background.image {
            f(p);
        }
        for e in &mut self.elements {
            e.for_each_image(&mut f);
        }
    }

    pub fn strip_background_images(&mut self) {
        self.background.image = None;
        for e in &mut self.elements {
            if let ElementKind::Button {
                background: Some(b), ..
            } = &mut e.kind
            {
                b.image = None;
            }
        }
    }
}

impl Element {
    pub fn images(&self) -> impl Iterator<Item = &Path> {
        let (bg, icon) = match &self.kind {
            ElementKind::Button { icon, background, .. } => (
                background.as_ref().and_then(|b| b.image.as_deref()),
                icon.as_ref().map(|i| i.image.as_path()),
            ),
            ElementKind::Widget { .. } => (None, None),
        };
        bg.into_iter().chain(icon)
    }

    pub fn for_each_image(&mut self, mut f: impl FnMut(&mut PathBuf)) {
        if let ElementKind::Button { icon, background, .. } = &mut self.kind {
            if let Some(bg) = background.as_mut().and_then(|b| b.image.as_mut()) {
                f(bg);
            }
            if let Some(i) = icon {
                f(&mut i.image);
            }
        }
    }
}

impl Profile {
    pub fn from_toml(text: &str, path: &Path) -> Result<Self, ConfigError> {
        let mut p: Profile = toml::from_str(text).map_err(|source| ConfigError::Parse {
            path: path.into(),
            source,
        })?;
        check_schema(path, p.schema_version)?;
        if p.screens.is_empty() {
            return Err(ConfigError::EmptyProfile(p.name));
        }
        p.dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        Ok(p)
    }

    pub fn load(dir: &Path) -> Result<Self, ConfigError> {
        let path = dir.join("profile.toml");
        Self::from_toml(&read(&path)?, &path)
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).expect("profile is always serializable")
    }
}

const DEFAULT_APP: &str = include_str!("../defaults/opennexus.toml");
const DEFAULT_PROFILE: &str = include_str!("../defaults/profile.toml");
pub const DEFAULT_ICONS: &[(&str, &[u8])] = &[
    ("icon-moon.png", include_bytes!("../defaults/icons/icon-moon.png")),
    (
        "icon-player-track-prev.png",
        include_bytes!("../defaults/icons/icon-player-track-prev.png"),
    ),
    (
        "icon-player-play.png",
        include_bytes!("../defaults/icons/icon-player-play.png"),
    ),
    (
        "icon-player-track-next.png",
        include_bytes!("../defaults/icons/icon-player-track-next.png"),
    ),
    (
        "icon-volume-2.png",
        include_bytes!("../defaults/icons/icon-volume-2.png"),
    ),
    (
        "icon-volume.png",
        include_bytes!("../defaults/icons/icon-volume.png"),
    ),
    (
        "icon-volume-off.png",
        include_bytes!("../defaults/icons/icon-volume-off.png"),
    ),
    (
        "icon-brand-spotify.png",
        include_bytes!("../defaults/icons/icon-brand-spotify.png"),
    ),
    (
        "icon-brand-discord.png",
        include_bytes!("../defaults/icons/icon-brand-discord.png"),
    ),
    (
        "icon-brand-steam.png",
        include_bytes!("../defaults/icons/icon-brand-steam.png"),
    ),
    (
        "icon-brand-youtube.png",
        include_bytes!("../defaults/icons/icon-brand-youtube.png"),
    ),
    (
        "icon-brand-twitch.png",
        include_bytes!("../defaults/icons/icon-brand-twitch.png"),
    ),
    (
        "icon-brand-github.png",
        include_bytes!("../defaults/icons/icon-brand-github.png"),
    ),
];

/// Never touches existing files. Both the daemon and the studio call it, since either can start
/// first (the macOS app opens the studio before any daemon has run).
pub fn ensure_seeded(root: &Path) -> std::io::Result<()> {
    let app = root.join("opennexus.toml");
    if !app.exists() {
        std::fs::create_dir_all(root)?;
        std::fs::write(&app, DEFAULT_APP)?;
    }
    let profiles = root.join("profiles");
    let has_profile = std::fs::read_dir(&profiles)
        .map(|mut it| it.any(|e| e.is_ok_and(|e| e.path().join("profile.toml").is_file())))
        .unwrap_or(false);
    if !has_profile {
        let dir = profiles.join("Default");
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("profile.toml"), DEFAULT_PROFILE)?;
        for (name, png) in DEFAULT_ICONS {
            std::fs::write(dir.join(name), png)?;
        }
    }
    Ok(())
}

impl Library {
    pub fn load(root: &Path) -> Result<Self, ConfigError> {
        let app_path = root.join("opennexus.toml");
        let app = if app_path.exists() {
            let a: AppConfig = toml::from_str(&read(&app_path)?).map_err(|source| ConfigError::Parse {
                path: app_path.clone(),
                source,
            })?;
            check_schema(&app_path, a.schema_version)?;
            a
        } else {
            AppConfig::default()
        };
        let pdir = root.join("profiles");
        let mut profiles = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&pdir) {
            for e in entries.flatten() {
                if e.path().join("profile.toml").is_file() {
                    profiles.push(Profile::load(&e.path())?);
                }
            }
        }
        if profiles.is_empty() {
            return Err(ConfigError::NoProfiles(pdir));
        }
        profiles.sort_by_key(|p| p.name.to_lowercase());
        Ok(Self {
            root: root.into(),
            app,
            profiles,
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn seeded_config_loads() {
        let dir = std::env::temp_dir().join(format!("opennexus-seed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        ensure_seeded(&dir).unwrap();
        let lib = Library::load(&dir).unwrap();
        assert_eq!(lib.profiles[0].name, "Default");
        assert!(lib.profiles[0].screens.len() >= 2);
        let p = &lib.profiles[0];
        let mut used: Vec<_> = p.screens.iter().flat_map(Screen::images).collect();
        used.sort();
        used.dedup();
        let mut shipped: Vec<_> = DEFAULT_ICONS.iter().map(|(n, _)| Path::new(*n)).collect();
        shipped.sort();
        assert_eq!(used, shipped);
        assert!(used.iter().all(|i| p.dir.join(i).is_file()));
        std::fs::write(dir.join("opennexus.toml"), "brightness = 5\n").unwrap();
        ensure_seeded(&dir).unwrap();
        assert_eq!(Library::load(&dir).unwrap().app.brightness, 5);
        std::fs::remove_dir_all(dir).ok();
    }

    use super::*;

    const SAMPLE: &str = r##"
schema_version = 1
name = "Default"

[[screen]]
name = "Home"
background = { color = "#101010" }

[[screen.element]]
kind = "button"
label = { text = "Media >", color = "#ffffff", size = "l" }
accent = "#1e88e5"
on_tap = { action = "screen", target = "Media" }

[[screen.element]]
kind = "widget"
size = 2
plugin = "clock"
settings = { format = "%H:%M" }

[[screen.element]]
kind = "button"
size = 3
label = { text = "Next profile" }
on_tap = { action = "profile", direction = "next" }
on_hold = { action = "media", key = "play_pause" }

[[screen]]
name = "Media"
"##;

    #[test]
    fn parse_and_roundtrip() {
        let p = Profile::from_toml(SAMPLE, Path::new("x/profile.toml")).unwrap();
        assert_eq!(p.screens.len(), 2);
        let e = &p.screens[0].elements;
        assert_eq!(e.len(), 3);
        assert_eq!(e[0].size, 1);
        assert_eq!(
            e[0].on_tap,
            Some(Action::Screen {
                target: Some("Media".into()),
                direction: None
            })
        );
        assert!(matches!(&e[1].kind, ElementKind::Widget { plugin, .. } if plugin == "clock"));
        assert_eq!(
            e[2].on_hold,
            Some(Action::Media {
                key: MediaKey::PlayPause
            })
        );
        assert_eq!(p.dir, Path::new("x"));

        let again = Profile::from_toml(&p.to_toml(), Path::new("x/profile.toml")).unwrap();
        assert_eq!(again, p);
    }

    #[test]
    fn colours() {
        assert_eq!("#1e88e5".parse::<Color>().unwrap(), Color::rgb(0x1e, 0x88, 0xe5));
        assert_eq!("#00000080".parse::<Color>().unwrap().0[3], 0x80);
        assert!("1e88e5".parse::<Color>().is_err());
        assert!("#12".parse::<Color>().is_err());
        assert_eq!(Color([1, 2, 3, 4]).to_string(), "#01020304");
    }

    #[test]
    fn rejects_bad_files() {
        let future = SAMPLE.replace("schema_version = 1", "schema_version = 99");
        assert!(matches!(
            Profile::from_toml(&future, Path::new("p.toml")),
            Err(ConfigError::FutureSchema { found: 99, .. })
        ));
        let typo = SAMPLE.replace("on_tap = { action = \"screen\"", "on_tap = { action = \"scren\"");
        assert!(matches!(
            Profile::from_toml(&typo, Path::new("p.toml")),
            Err(ConfigError::Parse { .. })
        ));
        assert!(matches!(
            Profile::from_toml("name = \"x\"\nscreen = []", Path::new("p.toml")),
            Err(ConfigError::EmptyProfile(_))
        ));
    }

    #[test]
    fn appearance_names_a_custom_theme() {
        let a: AppConfig = toml::from_str("appearance = \"catppuccin-mocha\"").unwrap();
        assert_eq!(a.appearance, Appearance::Theme("catppuccin-mocha".into()));
        assert!(
            toml::to_string(&a)
                .unwrap()
                .contains("appearance = \"catppuccin-mocha\"")
        );
        let a: AppConfig = toml::from_str("appearance = \"dark\"").unwrap();
        assert_eq!(a.appearance, Appearance::Dark);
        assert!(
            !toml::to_string(&AppConfig::default())
                .unwrap()
                .contains("appearance")
        );
    }

    #[test]
    fn app_defaults() {
        let a: AppConfig = toml::from_str("").unwrap();
        assert_eq!((a.brightness, a.max_fps), (70, 30));
        let a: AppConfig =
            toml::from_str("[[auto_switch]]\napp = \"game.exe\"\nprofile = \"Gaming\"").unwrap();
        assert_eq!(a.auto_switch[0].profile, "Gaming");
    }

    #[test]
    fn button_opacity_falls_back_to_the_screen() {
        let text = r##"
name = "P"
[[screen]]
name = "S"
button_opacity = 0.4
[[screen.element]]
kind = "button"
[[screen.element]]
kind = "button"
background = { opacity = 0.9 }
[[screen.element]]
kind = "button"
background = { opacity = 7.0 }
"##;
        let p = Profile::from_toml(text, Path::new("profile.toml")).unwrap();
        let s = &p.screens[0];
        let bg = |i: usize| match &s.elements[i].kind {
            ElementKind::Button { background, .. } => background.clone(),
            _ => None,
        };
        assert_eq!(s.button_opacity(bg(0).as_ref()), 0.4);
        assert_eq!(s.button_opacity(bg(1).as_ref()), 0.9);
        assert_eq!(s.button_opacity(bg(2).as_ref()), 1.0, "clamped");
        assert_eq!(Screen::new("x").button_opacity(None), 1.0, "opaque by default");
        let again = Profile::from_toml(&p.to_toml(), Path::new("profile.toml")).unwrap();
        assert_eq!(again, p);
    }

    #[test]
    fn images_and_for_each_image_agree() {
        let text = r##"
name = "P"
[[screen]]
name = "S"
background = { image = "bg.png" }
[[screen.element]]
kind = "button"
icon = { image = "i.png" }
background = { image = "b.png" }
[[screen.element]]
kind = "widget"
plugin = "clock"
"##;
        let p = Profile::from_toml(text, Path::new("profile.toml")).unwrap();
        let mut s = p.screens[0].clone();
        let read: Vec<PathBuf> = s.images().map(Path::to_path_buf).collect();
        let mut visited = Vec::new();
        s.for_each_image(|p| visited.push(p.clone()));
        assert_eq!(read, visited);
        assert_eq!(read.len(), 3);
    }

    #[test]
    fn connections_and_connector_actions_round_trip() {
        let toml_text = r#"
[connections.home]
kind = "mqtt"
url = "mqtt://192.168.1.10"
username = "strip"

[connections.ha]
kind = "home-assistant"
url = "http://homeassistant.local:8123"
insecure = true
"#;
        let app: AppConfig = toml::from_str(toml_text).unwrap();
        assert_eq!(app.connections["home"].kind, ConnectionKind::Mqtt);
        assert!(app.connections["home"].uses_secret());
        assert!(app.connections["ha"].insecure && app.connections["ha"].problem().is_none());
        let back: AppConfig = toml::from_str(&toml::to_string(&app).unwrap()).unwrap();
        assert_eq!(back, app);
        assert!(
            Connection::new(ConnectionKind::Obs, "http://x")
                .problem()
                .is_some()
        );
        assert!(
            Connection::new(ConnectionKind::Mqtt, "mqtt://")
                .problem()
                .is_some()
        );

        let p = Profile::from_toml(
            r#"
name = "P"
[[screen]]
name = "S"
[[screen.element]]
kind = "button"
state = { connection = "home", source = "home/lamp/state", on = "ON" }
on_tap = { action = "mqtt", connection = "home", topic = "home/lamp/set", payload = "TOGGLE" }
on_hold = { action = "obs", connection = "obs", command = "scene", target = "Live" }
[[screen.element]]
kind = "button"
on_tap = { action = "home_assistant", connection = "ha", service = "light.toggle", entity = "light.desk" }
on_hold = { action = "http", url = "https://example.com/hook" }
"#,
            Path::new("p/profile.toml"),
        )
        .unwrap();
        let e = &p.screens[0].elements;
        let ElementKind::Button { state: Some(st), .. } = &e[0].kind else {
            panic!("live state")
        };
        assert!(st.is_on("on") && !st.is_on("OFF"));
        assert_eq!(e[0].on_tap.as_ref().unwrap().connection(), Some("home"));
        assert!(e[1].on_tap.as_ref().unwrap().is_connector());
        assert!(matches!(
            e[1].on_hold,
            Some(Action::Http {
                method: HttpMethod::Post,
                connection: None,
                ..
            })
        ));
        let again = Profile::from_toml(&toml::to_string(&p).unwrap(), Path::new("p/profile.toml")).unwrap();
        assert_eq!(again.screens, p.screens);
        let default = LiveState {
            connection: "x".into(),
            source: String::new(),
            pointer: String::new(),
            interval: None,
            on: String::new(),
        };
        assert!(default.is_on("True") && default.is_on("1") && !default.is_on("off"));
    }
}
