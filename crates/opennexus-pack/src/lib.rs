//! Kept free of wasmtime so the studio, the plugin host and `cargo xtask` check plugins with the
//! same rules.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use serde::Deserialize;

mod package;
pub use package::*;

pub const API_VERSION: &str = "0.2";
/// 0.2 only added host calls, so 0.1 plugins run unchanged.
pub const API_VERSIONS: &[&str] = &["0.1", "0.2"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Capability {
    Clock,
    Sensors,
    Media,
    Http,
    Actions,
    Mqtt,
    Websocket,
}

impl Capability {
    pub const ALL: [Capability; 7] = [
        Capability::Clock,
        Capability::Sensors,
        Capability::Media,
        Capability::Http,
        Capability::Actions,
        Capability::Mqtt,
        Capability::Websocket,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Capability::Clock => "clock",
            Capability::Sensors => "sensors",
            Capability::Media => "media",
            Capability::Http => "http",
            Capability::Actions => "actions",
            Capability::Mqtt => "mqtt",
            Capability::Websocket => "websocket",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Widget,
    /// Drawn across the whole 640×48 strip under the elements; never gets touches.
    Background,
}

fn widget_kind() -> BTreeSet<Kind> {
    BTreeSet::from([Kind::Widget])
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub api: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "one")]
    pub min_slots: u8,
    #[serde(default = "six")]
    pub max_slots: u8,
    #[serde(default)]
    pub capabilities: BTreeSet<Capability>,
    #[serde(default = "widget_kind")]
    pub kinds: BTreeSet<Kind>,
    /// Empty: the studio shows a raw key/value editor instead of typed controls.
    #[serde(default)]
    pub settings: Vec<Setting>,
    #[serde(default)]
    pub network: Network,
}

/// What a plugin may reach besides the connections the user picks for it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Network {
    /// `api.example.com`, or `*.example.com` for it and its subdomains.
    #[serde(default)]
    pub hosts: Vec<String>,
    /// MQTT topic filters; they limit `watch` on MQTT connections too.
    #[serde(default)]
    pub subscribe: Vec<String>,
    #[serde(default)]
    pub publish: Vec<String>,
}

impl Network {
    pub fn allows_host(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.hosts.iter().any(|h| {
            let h = h.trim().to_ascii_lowercase();
            match h.strip_prefix("*.") {
                Some(base) => host == base || host.ends_with(&format!(".{base}")),
                None => host == h,
            }
        })
    }

    pub fn allows_subscribe(&self, filter: &str) -> bool {
        self.subscribe.iter().any(|a| covers(a, filter))
    }

    pub fn allows_publish(&self, topic: &str) -> bool {
        self.publish.iter().any(|a| covers(a, topic))
    }
}

/// Whether MQTT filter `allowed` covers every topic `wanted` (a topic or a filter) can match.
fn covers(allowed: &str, wanted: &str) -> bool {
    let mut a = allowed.split('/');
    let mut w = wanted.split('/');
    loop {
        match (a.next(), w.next()) {
            (Some("#"), _) => return true,
            (Some("+"), Some(x)) if x != "#" => {}
            (Some(x), Some(y)) if x == y && x != "+" && x != "#" => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: SettingKind,
    /// What the plugin uses when the key is absent; the studio doesn't store a value equal to it.
    #[serde(default)]
    pub default: Option<toml::Value>,
    #[serde(default)]
    pub choices: Vec<Choice>,
    /// `min`, `max`, `step` and `unit` (e.g. "px/s") apply to `number` only.
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub step: Option<f64>,
    #[serde(default)]
    pub unit: String,
    /// `color`: the label of a switch that stores the string "auto" instead of a colour,
    /// e.g. "Match the album art".
    #[serde(default)]
    pub auto: Option<String>,
    /// `connection`: the kinds of connection it accepts (`http`, `mqtt`, `websocket`, `obs`,
    /// `home-assistant`); empty accepts any.
    #[serde(default)]
    pub connections: Vec<String>,
    #[serde(default)]
    pub help: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SettingKind {
    Switch,
    Choice,
    Number,
    Text,
    /// `#rrggbb`.
    Color,
    /// The name of one of the user's connections. The plugin may use exactly the connections its
    /// settings of this type name.
    Connection,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self, String> {
        let m: Manifest = toml::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("invalid plugin.toml: {e}"))?;
        if !API_VERSIONS.contains(&m.api.as_str()) {
            return Err(format!(
                "plugin {} requires API {}, this version of OpenNexus provides {API_VERSION}",
                m.id, m.api
            ));
        }
        if m.kinds.is_empty() {
            return Err("invalid plugin.toml: kinds is empty".into());
        }
        let mut keys = BTreeSet::new();
        for s in &m.settings {
            if !keys.insert(s.key.as_str()) {
                return Err(format!(
                    "invalid plugin.toml: setting \"{}\" is listed twice",
                    s.key
                ));
            }
            if s.kind == SettingKind::Choice && s.choices.is_empty() {
                return Err(format!(
                    "invalid plugin.toml: setting \"{}\" needs choices",
                    s.key
                ));
            }
        }
        Ok(m)
    }
}

impl Manifest {
    pub fn is_widget(&self) -> bool {
        self.kinds.contains(&Kind::Widget)
    }
    pub fn is_background(&self) -> bool {
        self.kinds.contains(&Kind::Background)
    }
}

fn one() -> u8 {
    1
}
fn six() -> u8 {
    6
}

#[cfg(test)]
mod manifest_tests {
    use super::*;

    #[test]
    fn network_allowlists() {
        let n = Network {
            hosts: vec!["api.weather.gov".into(), "*.example.com".into()],
            subscribe: vec!["home/+/temp".into(), "zigbee/#".into()],
            publish: vec!["home/lamp/set".into()],
        };
        assert!(n.allows_host("api.weather.gov") && n.allows_host("API.Weather.gov."));
        assert!(n.allows_host("example.com") && n.allows_host("a.b.example.com"));
        assert!(!n.allows_host("weather.gov") && !n.allows_host("badexample.com"));
        assert!(n.allows_subscribe("home/kitchen/temp") && n.allows_subscribe("home/+/temp"));
        assert!(n.allows_subscribe("zigbee/#") && n.allows_subscribe("zigbee/a/+"));
        assert!(
            !n.allows_subscribe("home/#")
                && !n.allows_subscribe("#")
                && !n.allows_subscribe("home/kitchen/hum")
        );
        assert!(n.allows_publish("home/lamp/set") && !n.allows_publish("home/lamp/get"));
        let m = Manifest::parse(
            "id = \"x\"\nname = \"X\"\nversion = \"1\"\napi = \"0.2\"\ncapabilities = [\"mqtt\"]\n[network]\nsubscribe = [\"a/#\"]\n",
        )
        .unwrap();
        assert!(m.network.allows_subscribe("a/b"));
        assert!(Manifest::parse("id = \"x\"\nname = \"X\"\nversion = \"1\"\napi = \"0.1\"\n").is_ok());
    }

    #[test]
    fn kinds_default_to_widget() {
        let base = "id = \"x\"\nname = \"X\"\nversion = \"1\"\napi = \"0.1\"\n";
        let m = Manifest::parse(base).unwrap();
        assert!(m.is_widget() && !m.is_background());
        let m = Manifest::parse(&format!("{base}kinds = [\"background\"]")).unwrap();
        assert!(!m.is_widget() && m.is_background());
        assert!(Manifest::parse(&format!("{base}kinds = []")).is_err());
        assert!(Manifest::parse(&format!("{base}kinds = [\"wallpaper\"]")).is_err());
    }

    #[test]
    fn capability_names_round_trip() {
        for c in Capability::ALL {
            assert_eq!(Capability::from_name(c.name()), Some(c));
            let parsed: Capability = toml::Value::String(c.name().into()).try_into().unwrap();
            assert_eq!(parsed, c, "serde and name() agree");
        }
        assert_eq!(Capability::from_name("camera"), None);
    }

    #[test]
    fn manifest_defaults_and_api_check() {
        let m = Manifest::parse("id = \"x\"\nname = \"X\"\nversion = \"1\"\napi = \"0.1\"\n").unwrap();
        assert_eq!((m.min_slots, m.max_slots), (1, 6));
        assert!(Manifest::parse("id = \"x\"\nname = \"X\"\nversion = \"1\"\napi = \"9\"\n").is_err());
        assert!(m.settings.is_empty());
    }

    #[test]
    fn settings_schema() {
        let base = "id = \"x\"\nname = \"X\"\nversion = \"1\"\napi = \"0.1\"\n";
        let m = Manifest::parse(&format!(
            "{base}[[settings]]\nkey = \"seconds\"\nlabel = \"Show seconds\"\ntype = \"switch\"\ndefault = false\n\
             [[settings]]\nkey = \"format\"\nlabel = \"Clock\"\ntype = \"choice\"\n\
             choices = [{{ value = \"24h\", label = \"24-hour\" }}]\n"
        ))
        .unwrap();
        assert_eq!(m.settings.len(), 2);
        assert_eq!(m.settings[0].kind, SettingKind::Switch);
        assert_eq!(m.settings[0].default, Some(toml::Value::Boolean(false)));
        assert_eq!(m.settings[1].choices[0].label, "24-hour");
        let bad = |extra: &str| Manifest::parse(&format!("{base}{extra}")).is_err();
        assert!(bad(
            "[[settings]]\nkey = \"a\"\nlabel = \"A\"\ntype = \"choice\"\n"
        ));
        assert!(bad(
            "[[settings]]\nkey = \"a\"\nlabel = \"A\"\ntype = \"text\"\n[[settings]]\nkey = \"a\"\nlabel = \"B\"\ntype = \"text\"\n"
        ));
        assert!(bad(
            "[[settings]]\nkey = \"a\"\nlabel = \"A\"\ntype = \"slider\"\n"
        ));
    }
}
