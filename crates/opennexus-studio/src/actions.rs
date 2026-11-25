//! The matches over [`Action`] and [`Kind`] have no catch-all, so a new action doesn't compile until
//! it has been given each of them.

use std::collections::BTreeMap;

use opennexus_core::{
    Action, Connection, ConnectionKind, Direction, HttpMethod, Key, LiveState, MediaKey, ObsCommand,
    key_names, parse_key,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Screen,
    Profile,
    Brightness,
    Media,
    Keys,
    Url,
    Launch,
    Http,
    Mqtt,
    Websocket,
    Obs,
    HomeAssistant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Strip,
    Computer,
    Connection,
}

impl Group {
    pub const ALL: [Group; 3] = [Group::Strip, Group::Computer, Group::Connection];

    pub fn title(self) -> &'static str {
        match self {
            Group::Strip => "On the strip",
            Group::Computer => "On the computer",
            Group::Connection => "With a connection",
        }
    }
}

impl Kind {
    pub fn of(a: &Action) -> Kind {
        match a {
            Action::Screen { .. } => Kind::Screen,
            Action::Profile { .. } => Kind::Profile,
            Action::Brightness { .. } => Kind::Brightness,
            Action::Media { .. } => Kind::Media,
            Action::Keys { .. } => Kind::Keys,
            Action::Url { .. } => Kind::Url,
            Action::Launch { .. } => Kind::Launch,
            Action::Http { .. } => Kind::Http,
            Action::Mqtt { .. } => Kind::Mqtt,
            Action::Websocket { .. } => Kind::Websocket,
            Action::Obs { .. } => Kind::Obs,
            Action::HomeAssistant { .. } => Kind::HomeAssistant,
        }
    }

    /// In the order the action list shows them. A chain rather than an array, so that a new kind has to
    /// be given its place.
    pub fn all() -> impl Iterator<Item = Kind> {
        std::iter::successors(Some(Kind::Screen), |k| match k {
            Kind::Screen => Some(Kind::Profile),
            Kind::Profile => Some(Kind::Brightness),
            Kind::Brightness => Some(Kind::Media),
            Kind::Media => Some(Kind::Keys),
            Kind::Keys => Some(Kind::Url),
            Kind::Url => Some(Kind::Launch),
            Kind::Launch => Some(Kind::Http),
            Kind::Http => Some(Kind::Mqtt),
            Kind::Mqtt => Some(Kind::Websocket),
            Kind::Websocket => Some(Kind::Obs),
            Kind::Obs => Some(Kind::HomeAssistant),
            Kind::HomeAssistant => None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Screen => "Switch screen",
            Kind::Profile => "Switch profile",
            Kind::Brightness => "Brightness",
            Kind::Media => "Media key",
            Kind::Keys => "Keystroke",
            Kind::Url => "Open URL",
            Kind::Launch => "Launch app",
            Kind::Http => "HTTP request",
            Kind::Mqtt => "MQTT message",
            Kind::Websocket => "WebSocket message",
            Kind::Obs => "OBS Studio",
            Kind::HomeAssistant => "Home Assistant",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Kind::Screen => "Switches screens",
            Kind::Profile => "Switches profiles",
            Kind::Brightness => "Strip brightness",
            Kind::Media => "Media key",
            Kind::Keys => "Keyboard shortcut",
            Kind::Url => "Opens a link",
            Kind::Launch => "Opens an app",
            Kind::Http => "HTTP request",
            Kind::Mqtt => "MQTT message",
            Kind::Websocket => "WebSocket message",
            Kind::Obs => "OBS Studio",
            Kind::HomeAssistant => "Home Assistant",
        }
    }

    pub fn group(self) -> Group {
        match self {
            Kind::Screen | Kind::Profile | Kind::Brightness => Group::Strip,
            Kind::Media | Kind::Keys | Kind::Url | Kind::Launch => Group::Computer,
            Kind::Http | Kind::Mqtt | Kind::Websocket | Kind::Obs | Kind::HomeAssistant => Group::Connection,
        }
    }

    /// What has to be typed before it can work, as a noun; None if nothing.
    pub fn typed(self) -> Option<&'static str> {
        match self {
            Kind::Keys => Some("keystroke"),
            Kind::Url => Some("link"),
            Kind::Launch => Some("program"),
            Kind::Screen
            | Kind::Profile
            | Kind::Brightness
            | Kind::Media
            | Kind::Http
            | Kind::Mqtt
            | Kind::Websocket
            | Kind::Obs
            | Kind::HomeAssistant => None,
        }
    }

    /// None if the text can't work, or if this kind isn't typed.
    pub fn with_text(self, text: &str, saved: &Option<Action>) -> Option<Action> {
        match self {
            Kind::Keys => chord_problem(text).is_none().then(|| Action::Keys {
                keys: text.to_string(),
            }),
            Kind::Url => url_problem(text).is_none().then(|| Action::Url {
                url: text.trim().to_string(),
            }),
            Kind::Launch => (!text.trim().is_empty()).then(|| Action::Launch {
                command: text.trim().to_string(),
                args: match saved {
                    Some(Action::Launch { args, .. }) => args.clone(),
                    _ => Vec::new(),
                },
            }),
            Kind::Screen
            | Kind::Profile
            | Kind::Brightness
            | Kind::Media
            | Kind::Http
            | Kind::Mqtt
            | Kind::Websocket
            | Kind::Obs
            | Kind::HomeAssistant => None,
        }
    }

    pub fn start(self, conns: &BTreeMap<String, Connection>) -> Action {
        let first = |kinds: &[ConnectionKind]| {
            conns
                .iter()
                .find(|(_, c)| kinds.contains(&c.kind))
                .map(|(n, _)| n.clone())
                .unwrap_or_default()
        };
        match self {
            Kind::Screen => Action::Screen {
                target: None,
                direction: Some(Direction::Next),
            },
            Kind::Profile => Action::Profile {
                target: None,
                direction: Some(Direction::Next),
            },
            Kind::Brightness => Action::Brightness { value: 50 },
            Kind::Media => Action::Media {
                key: MediaKey::PlayPause,
            },
            Kind::Keys => Action::Keys { keys: String::new() },
            Kind::Url => Action::Url {
                url: "https://".into(),
            },
            Kind::Launch => Action::Launch {
                command: String::new(),
                args: Vec::new(),
            },
            Kind::Http => {
                let c = first(&[ConnectionKind::Http, ConnectionKind::HomeAssistant]);
                Action::Http {
                    connection: (!c.is_empty()).then_some(c.clone()),
                    url: if c.is_empty() {
                        "https://".into()
                    } else {
                        "/".into()
                    },
                    method: HttpMethod::Post,
                    headers: Default::default(),
                    body: String::new(),
                }
            }
            Kind::Mqtt => Action::Mqtt {
                connection: first(&[ConnectionKind::Mqtt]),
                topic: String::new(),
                payload: String::new(),
                retain: false,
            },
            Kind::Websocket => Action::Websocket {
                connection: first(&[ConnectionKind::Websocket]),
                message: String::new(),
            },
            Kind::Obs => Action::Obs {
                connection: first(&[ConnectionKind::Obs]),
                command: ObsCommand::ToggleRecord,
                target: String::new(),
            },
            Kind::HomeAssistant => Action::HomeAssistant {
                connection: first(&[ConnectionKind::HomeAssistant]),
                service: "homeassistant.toggle".into(),
                entity: String::new(),
                data: String::new(),
            },
        }
    }
}

pub fn summary(a: &Action) -> String {
    match a {
        Action::Screen { target: Some(t), .. } => format!("Switch screen · {t}"),
        Action::Screen { direction, .. } => format!("Switch screen · {}", dir_name(*direction)),
        Action::Profile { target: Some(t), .. } => format!("Switch profile · {t}"),
        Action::Profile { direction, .. } => format!("Switch profile · {}", dir_name(*direction)),
        Action::Url { url } => format!("Open URL · {url}"),
        Action::Launch { command, .. } => format!("Launch app · {}", app_name(command)),
        Action::Brightness { value } => format!("Brightness · {value} %"),
        Action::Keys { keys } => format!("Keystroke · {}", key_combo(keys)),
        Action::Media { key } => format!("Media key · {}", media_name(*key)),
        Action::Http {
            connection,
            url,
            method,
            ..
        } => match connection {
            Some(c) => format!("{} · {c}{url}", method.as_str()),
            None => format!("{} · {url}", method.as_str()),
        },
        Action::Mqtt {
            connection, topic, ..
        } => format!("MQTT · {connection} · {topic}"),
        Action::Websocket { connection, .. } => format!("WebSocket · {connection}"),
        Action::Obs { command, target, .. } => match command {
            ObsCommand::Scene | ObsCommand::ToggleMute if !target.is_empty() => {
                format!("OBS · {} · {target}", obs_name(*command))
            }
            c => format!("OBS · {}", obs_name(*c)),
        },
        Action::HomeAssistant { service, entity, .. } if entity.is_empty() => {
            format!("Home Assistant · {service}")
        }
        Action::HomeAssistant { service, entity, .. } => format!("Home Assistant · {service} · {entity}"),
    }
}

pub fn tile_summary(a: &Action) -> String {
    match a {
        Action::Media { key } => media_name(*key).to_string(),
        Action::Keys { keys } => format!("Presses {}", key_combo(keys)),
        Action::Launch { command, .. } => format!("Opens {}", app_name(command)),
        Action::Url { url } => format!(
            "Opens {}",
            url.split("://")
                .nth(1)
                .unwrap_or(url)
                .split('/')
                .next()
                .unwrap_or(url)
        ),
        Action::Screen { target: Some(t), .. } => format!("Goes to {t}"),
        Action::Screen { direction, .. } => format!("{} screen", dir_name(*direction)),
        Action::Profile { target: Some(t), .. } => format!("Profile {t}"),
        Action::Profile { direction, .. } => format!("{} profile", dir_name(*direction)),
        Action::Brightness { value } => format!("Sets brightness to {value} %"),
        Action::Http { method, .. } => format!("Sends an HTTP {}", method.as_str()),
        Action::Mqtt { topic, .. } => format!("Publishes to {topic}"),
        Action::Websocket { .. } => "Sends a WebSocket message".into(),
        Action::Obs { command, .. } => obs_name(*command).to_string(),
        Action::HomeAssistant { service, .. } => format!("Calls {service}"),
    }
}

pub fn unfinished(a: &Action) -> Option<&'static str> {
    match a {
        Action::Screen { .. } | Action::Profile { .. } | Action::Brightness { .. } | Action::Media { .. } => {
            None
        }
        Action::Keys { keys } => chord_problem(keys).map(|_| "the key combination isn't valid"),
        Action::Url { url } => url_problem(url).map(|_| "the link has no address"),
        Action::Launch { command, .. } => command.trim().is_empty().then_some("no program chosen"),
        Action::Http { connection, url, .. } => (connection.is_none()
            && (!url.starts_with("http") || url.len() < 10))
            .then_some("the request has no address"),
        Action::Mqtt { connection, .. }
        | Action::Websocket { connection, .. }
        | Action::Obs { connection, .. }
        | Action::HomeAssistant { connection, .. }
            if connection.is_empty() =>
        {
            Some("no connection chosen")
        }
        Action::Mqtt { topic, .. } => (topic.trim().is_empty() || topic.contains(['+', '#']))
            .then_some("the topic is empty or has wildcards"),
        Action::Websocket { .. } => None,
        Action::Obs { command, target, .. } => {
            (matches!(command, ObsCommand::Scene | ObsCommand::ToggleMute) && target.is_empty())
                .then_some("no scene or input chosen")
        }
        Action::HomeAssistant { service, .. } => (!service.contains('.')).then_some("no service chosen"),
    }
}

/// What an imported button would do past the strip; None if it only changes the strip or the music.
/// On one line, so typed text can't pose as another entry of the list.
pub fn risk(a: &Action) -> Option<String> {
    beyond_the_strip(a).map(|words| one_line(&words))
}

/// What the source means is up to the importer's connection of that name: a WebSocket one sends it,
/// the others ask for it.
pub fn live_state(s: &LiveState) -> String {
    let what = if s.source.is_empty() {
        "reads what arrives".to_string()
    } else {
        format!("asks for or sends “{}”", s.source.trim())
    };
    let often = s.interval.map_or_else(String::new, |n| format!(", every {n} s"));
    format!("{what} {}{often}", through(&s.connection))
}

/// None if no connection is picked. The other settings are listed too, since what it sends is up to
/// them. `picks` gets a key and its value.
pub fn plugin_use(settings: &toml::Table, picks: impl Fn(&str, &str) -> bool) -> Option<String> {
    let mut connections = Vec::new();
    let mut others = Vec::new();
    for (key, value) in settings {
        match value.as_str() {
            Some("") => {}
            Some(name) if picks(key, name) => connections.push(format!("“{name}”")),
            Some(text) => others.push(format!("{key} = “{text}”")),
            None => others.push(format!("{key} = {value}")),
        }
    }
    let noun = match connections.len() {
        0 => return None,
        1 => "connection",
        _ => "connections",
    };
    let with = if others.is_empty() {
        String::new()
    } else {
        format!(", with {}", others.join(", "))
    };
    Some(format!("uses the {noun} {}{with}", connections.join(" and ")))
}

/// So that a line break in typed text can't pose as another entry of a list.
pub fn one_line(words: &str) -> String {
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn beyond_the_strip(a: &Action) -> Option<String> {
    match a {
        Action::Screen { .. } | Action::Profile { .. } | Action::Brightness { .. } | Action::Media { .. } => {
            None
        }
        Action::Launch { command, args } => {
            let line: Vec<&str> = std::iter::once(command).chain(args).map(String::as_str).collect();
            Some(format!("runs {}", line.join(" ")))
        }
        Action::Url { url } => Some(format!("opens {url}")),
        Action::Keys { keys } => Some(format!("presses {keys}")),
        Action::Http {
            connection: None,
            url,
            ..
        } => Some(format!("sends a web request to {url}")),
        // What goes through a connection reaches whatever the importer's connection of that
        // name reaches, so each says what it sends, and where.
        Action::Http {
            connection: Some(c),
            url,
            method,
            body,
            ..
        } => {
            let body = if body.is_empty() {
                String::new()
            } else {
                format!(", with {}", body.trim())
            };
            Some(format!(
                "sends a web request to {url} {} ({}{body})",
                through(c),
                method.as_str()
            ))
        }
        Action::Mqtt {
            connection,
            topic,
            payload,
            retain,
        } => {
            let what = if payload.is_empty() {
                format!("publishes to {topic}")
            } else {
                format!("publishes “{}” to {topic}", payload.trim())
            };
            let kept = if *retain { " (retained)" } else { "" };
            Some(format!("{what} {}{kept}", through(connection)))
        }
        Action::Websocket { connection, message } => {
            Some(format!("sends “{}” {}", message.trim(), through(connection)))
        }
        Action::Obs {
            connection,
            command,
            target,
        } => {
            let what = match command {
                ObsCommand::Scene => format!("switches OBS to the scene “{target}”"),
                ObsCommand::ToggleStream => "starts or stops streaming in OBS".into(),
                ObsCommand::ToggleRecord => "starts or stops recording in OBS".into(),
                ObsCommand::ToggleMute => format!("mutes or unmutes “{target}” in OBS"),
                ObsCommand::SaveReplay => "saves the OBS replay buffer".into(),
            };
            Some(format!("{what} {}", through(connection)))
        }
        Action::HomeAssistant {
            connection,
            service,
            entity,
            data,
        } => {
            let on = if entity.is_empty() {
                String::new()
            } else {
                format!(" on {entity}")
            };
            let with = if data.is_empty() {
                String::new()
            } else {
                format!(" (with {})", data.trim())
            };
            Some(format!(
                "calls Home Assistant’s {service}{on} {}{with}",
                through(connection)
            ))
        }
    }
}

fn through(connection: &str) -> String {
    format!("through the connection “{connection}”")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shelf {
    Blank,
    Media,
    Of(Group),
}

impl Shelf {
    pub const ALL: [Shelf; 5] = [
        Shelf::Blank,
        Shelf::Media,
        Shelf::Of(Group::Strip),
        Shelf::Of(Group::Computer),
        Shelf::Of(Group::Connection),
    ];

    pub fn of(on_tap: Option<&Action>) -> Shelf {
        match on_tap.map(Kind::of) {
            None => Shelf::Blank,
            Some(Kind::Media) => Shelf::Media,
            Some(k) => Shelf::Of(k.group()),
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Shelf::Blank => "Start from",
            Shelf::Media => "Media",
            Shelf::Of(group) => group.title(),
        }
    }
}

pub fn key_combo(keys: &str) -> String {
    let mac = cfg!(target_os = "macos");
    let parts: Vec<String> = key_names(keys)
        .map(|name| {
            let (symbol, word) = match parse_key(name) {
                Ok(Key::Control) => ("⌃", "Ctrl"),
                Ok(Key::Alt) => ("⌥", "Alt"),
                Ok(Key::Shift) => ("⇧", "Shift"),
                Ok(Key::Meta) => ("⌘", "Win"),
                _ => {
                    let mut c = name.chars().flat_map(char::to_lowercase);
                    return c
                        .next()
                        .map(|f| f.to_uppercase().chain(c).collect())
                        .unwrap_or_default();
                }
            };
            if mac { symbol } else { word }.to_string()
        })
        .collect();
    if mac { parts.concat() } else { parts.join(" + ") }
}

fn app_name(command: &str) -> String {
    let base = std::path::Path::new(command)
        .file_stem()
        .map_or_else(|| command.to_string(), |s| s.to_string_lossy().into_owned());
    let base = base.trim_end_matches(".app").to_string();
    let mut c = base.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or(base)
}

pub fn media_name(k: MediaKey) -> &'static str {
    match k {
        MediaKey::PlayPause => "Play/pause",
        MediaKey::Next => "Next track",
        MediaKey::Prev => "Previous track",
        MediaKey::VolumeUp => "Volume up",
        MediaKey::VolumeDown => "Volume down",
        MediaKey::Mute => "Mute",
    }
}

pub fn obs_name(c: ObsCommand) -> &'static str {
    match c {
        ObsCommand::Scene => "Switch scene",
        ObsCommand::ToggleStream => "Start or stop streaming",
        ObsCommand::ToggleRecord => "Start or stop recording",
        ObsCommand::ToggleMute => "Mute or unmute an input",
        ObsCommand::SaveReplay => "Save the replay buffer",
    }
}

fn dir_name(d: Option<Direction>) -> &'static str {
    match d {
        Some(Direction::Prev) => "Previous",
        Some(Direction::Next) | None => "Next",
    }
}

pub const URL_PROMPT: &str = "Type the address, such as https://example.com";

pub fn url_problem(url: &str) -> Option<&'static str> {
    let url = url.trim();
    if url.chars().any(char::is_whitespace) {
        return Some("Links can't contain spaces");
    }
    match url.split_once("://") {
        None => Some("Start with https:// (or an app link such as steam://)"),
        Some((scheme, rest)) if scheme.is_empty() || rest.is_empty() => Some("Type the address after ://"),
        Some((scheme, rest))
            if matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https")
                && rest.split(['/', '?', '#']).next().is_none_or(str::is_empty) =>
        {
            Some("Type the site's address after ://")
        }
        _ => None,
    }
}

pub fn chord_problem(keys: &str) -> Option<String> {
    if key_names(keys).next().is_none() {
        return Some("Record a key combination, or type one such as ctrl+shift+m".into());
    }
    let bad = key_names(keys).find(|name| parse_key(name).is_err())?;
    Some(format!(
        "“{bad}” isn't a key. Try Record, or names like ctrl, shift, alt, cmd, f9, space, up"
    ))
}
#[cfg(test)]
mod tests {
    use super::*;

    fn act(toml: &str) -> Action {
        toml::from_str(toml).unwrap()
    }

    const FACTS: &[(&str, &str, &str, &str, Option<&str>)] = &[
        (
            r#"action = "screen"
target = "Media""#,
            "Switch screen · Media",
            "Goes to Media",
            "Switches screens",
            None,
        ),
        (
            r#"action = "screen"
direction = "prev""#,
            "Switch screen · Previous",
            "Previous screen",
            "Switches screens",
            None,
        ),
        (
            r#"action = "screen""#,
            "Switch screen · Next",
            "Next screen",
            "Switches screens",
            None,
        ),
        (
            r#"action = "profile"
target = "Games""#,
            "Switch profile · Games",
            "Profile Games",
            "Switches profiles",
            None,
        ),
        (
            r#"action = "profile"
direction = "next""#,
            "Switch profile · Next",
            "Next profile",
            "Switches profiles",
            None,
        ),
        (
            r#"action = "url"
url = "https://example.com/a/b""#,
            "Open URL · https://example.com/a/b",
            "Opens example.com",
            "Opens a link",
            None,
        ),
        (
            r#"action = "url"
url = "example.com""#,
            "Open URL · example.com",
            "Opens example.com",
            "Opens a link",
            Some("the link has no address"),
        ),
        (
            r#"action = "launch"
command = "/Applications/spotify.app""#,
            "Launch app · Spotify",
            "Opens Spotify",
            "Opens an app",
            None,
        ),
        (
            r#"action = "launch"
command = " ""#,
            "Launch app ·  ",
            "Opens  ",
            "Opens an app",
            Some("no program chosen"),
        ),
        (
            r#"action = "brightness"
value = 40"#,
            "Brightness · 40 %",
            "Sets brightness to 40 %",
            "Strip brightness",
            None,
        ),
        (
            r#"action = "keys"
keys = "f9""#,
            "Keystroke · F9",
            "Presses F9",
            "Keyboard shortcut",
            None,
        ),
        (
            r#"action = "keys"
keys = """#,
            "Keystroke · ",
            "Presses ",
            "Keyboard shortcut",
            Some("the key combination isn't valid"),
        ),
        (
            r#"action = "media"
key = "play_pause""#,
            "Media key · Play/pause",
            "Play/pause",
            "Media key",
            None,
        ),
        (
            r#"action = "media"
key = "prev""#,
            "Media key · Previous track",
            "Previous track",
            "Media key",
            None,
        ),
        (
            r#"action = "http"
url = "https://example.com/api""#,
            "POST · https://example.com/api",
            "Sends an HTTP POST",
            "HTTP request",
            None,
        ),
        (
            r#"action = "http"
url = "https://"
method = "GET""#,
            "GET · https://",
            "Sends an HTTP GET",
            "HTTP request",
            Some("the request has no address"),
        ),
        (
            r#"action = "http"
connection = "home"
url = "/api"
method = "PUT""#,
            "PUT · home/api",
            "Sends an HTTP PUT",
            "HTTP request",
            None,
        ),
        (
            r#"action = "mqtt"
connection = "broker"
topic = "lamp/set""#,
            "MQTT · broker · lamp/set",
            "Publishes to lamp/set",
            "MQTT message",
            None,
        ),
        (
            r#"action = "mqtt"
connection = "broker"
topic = "lamp/#""#,
            "MQTT · broker · lamp/#",
            "Publishes to lamp/#",
            "MQTT message",
            Some("the topic is empty or has wildcards"),
        ),
        (
            r#"action = "mqtt"
connection = ''
topic = ''"#,
            "MQTT ·  · ",
            "Publishes to ",
            "MQTT message",
            Some("no connection chosen"),
        ),
        (
            r#"action = "websocket"
connection = "deck"
message = "hi""#,
            "WebSocket · deck",
            "Sends a WebSocket message",
            "WebSocket message",
            None,
        ),
        (
            r#"action = "obs"
connection = "obs"
command = "scene"
target = "Live""#,
            "OBS · Switch scene · Live",
            "Switch scene",
            "OBS Studio",
            None,
        ),
        (
            r#"action = "obs"
connection = "obs"
command = "toggle_mute""#,
            "OBS · Mute or unmute an input",
            "Mute or unmute an input",
            "OBS Studio",
            Some("no scene or input chosen"),
        ),
        (
            r#"action = "obs"
connection = "obs"
command = "toggle_stream"
target = "x""#,
            "OBS · Start or stop streaming",
            "Start or stop streaming",
            "OBS Studio",
            None,
        ),
        (
            r#"action = "obs"
connection = "obs"
command = "toggle_record""#,
            "OBS · Start or stop recording",
            "Start or stop recording",
            "OBS Studio",
            None,
        ),
        (
            r#"action = "obs"
connection = "obs"
command = "save_replay""#,
            "OBS · Save the replay buffer",
            "Save the replay buffer",
            "OBS Studio",
            None,
        ),
        (
            r#"action = "home_assistant"
connection = "ha"
service = "light.toggle"
entity = "light.desk""#,
            "Home Assistant · light.toggle · light.desk",
            "Calls light.toggle",
            "Home Assistant",
            None,
        ),
        (
            r#"action = "home_assistant"
connection = "ha"
service = "toggle""#,
            "Home Assistant · toggle",
            "Calls toggle",
            "Home Assistant",
            Some("no service chosen"),
        ),
    ];

    #[test]
    fn each_action_in_words() {
        for (toml, line, tile, kind, why) in FACTS {
            let a = act(toml);
            assert_eq!(summary(&a), *line, "{toml}");
            assert_eq!(tile_summary(&a), *tile, "{toml}");
            assert_eq!(Kind::of(&a).about(), *kind, "{toml}");
            assert_eq!(unfinished(&a), *why, "{toml}");
        }
    }

    #[test]
    fn a_new_action_of_each_kind() {
        let conns: std::collections::BTreeMap<String, opennexus_core::Connection> =
            toml::from_str(
                "a = { kind = \"obs\", url = \"ws://o\" }\nb = { kind = \"home-assistant\", url = \"http://h\" }\n\
                 c = { kind = \"mqtt\", url = \"mqtt://m\" }\nd = { kind = \"websocket\", url = \"ws://w\" }\n",
            )
            .unwrap();
        let screen = "action = \"screen\"\ndirection = \"next\"";
        for (kind, toml) in [
            (Kind::Screen, screen),
            (Kind::Profile, "action = \"profile\"\ndirection = \"next\""),
            (Kind::Media, "action = \"media\"\nkey = \"play_pause\""),
            (Kind::Keys, "action = \"keys\"\nkeys = \"\""),
            (Kind::Url, "action = \"url\"\nurl = \"https://\""),
            (Kind::Launch, "action = \"launch\"\ncommand = \"\""),
            (Kind::Brightness, "action = \"brightness\"\nvalue = 50"),
        ] {
            assert_eq!(kind.start(&conns), act(toml), "{kind:?}");
        }
        for (kind, toml) in [
            (Kind::Http, "action = \"http\"\nconnection = \"b\"\nurl = \"/\""),
            (Kind::Mqtt, "action = \"mqtt\"\nconnection = \"c\"\ntopic = \"\""),
            (
                Kind::Websocket,
                "action = \"websocket\"\nconnection = \"d\"\nmessage = \"\"",
            ),
            (
                Kind::Obs,
                "action = \"obs\"\nconnection = \"a\"\ncommand = \"toggle_record\"",
            ),
            (
                Kind::HomeAssistant,
                "action = \"home_assistant\"\nconnection = \"b\"\nservice = \"homeassistant.toggle\"",
            ),
        ] {
            assert_eq!(kind.start(&conns), act(toml), "{kind:?}");
        }
        assert_eq!(
            Kind::Http.start(&Default::default()),
            act("action = \"http\"\nurl = \"https://\"")
        );
    }

    #[test]
    fn the_action_list_is_grouped_and_ordered() {
        let list: Vec<(&str, Vec<&str>)> = Group::ALL
            .map(|g| {
                let labels = Kind::all().filter(|k| k.group() == g).map(Kind::label).collect();
                (g.title(), labels)
            })
            .to_vec();
        assert_eq!(
            list,
            [
                (
                    "On the strip",
                    vec!["Switch screen", "Switch profile", "Brightness"]
                ),
                (
                    "On the computer",
                    vec!["Media key", "Keystroke", "Open URL", "Launch app"]
                ),
                (
                    "With a connection",
                    vec![
                        "HTTP request",
                        "MQTT message",
                        "WebSocket message",
                        "OBS Studio",
                        "Home Assistant"
                    ]
                ),
            ]
        );
    }

    #[test]
    fn keystroke_and_link_problems() {
        for ok in [
            "ctrl+shift+m",
            "Alt + F4",
            "cmd+l",
            "ctrl+shift+f9",
            "space",
            "ctrl+-",
        ] {
            assert_eq!(chord_problem(ok), None, "{ok}");
        }
        for bad in ["", "ctrl+shift+f9zz", "ctrl+banana", "f13"] {
            assert!(chord_problem(bad).is_some(), "{bad}");
        }
        assert!(url_problem("https://").is_some());
        assert!(url_problem("example.com").is_some());
        assert_eq!(url_problem("steam://open/games"), None);
        assert!(url_problem("https://not a url").is_some());
        assert!(url_problem("https:///path").is_some());
        assert_eq!(url_problem("https://dashboard.twitch.tv/u"), None);
    }

    #[test]
    fn a_combination_is_written_the_way_the_os_writes_it() {
        let mac = cfg!(target_os = "macos");
        let cases = [
            ("ctrl+shift+f9", "⌃⇧F9", "Ctrl + Shift + F9"),
            ("control+option+del", "⌃⌥Del", "Ctrl + Alt + Del"),
            (" Alt + PageUp ", "⌥Pageup", "Alt + Pageup"),
            ("cmd+l", "⌘L", "Win + L"),
            ("meta+super+win", "⌘⌘⌘", "Win + Win + Win"),
            ("escape", "Escape", "Escape"),
            ("é", "É", "É"),
            // Not names the service knows, so not shown as if they were.
            ("command+l", "CommandL", "Command + L"),
            ("windows+l", "WindowsL", "Windows + L"),
            ("ctrl ++ m", "⌃M", "Ctrl + M"),
        ];
        for (keys, on_mac, elsewhere) in cases {
            assert_eq!(key_combo(keys), if mac { on_mac } else { elsewhere }, "{keys}");
        }
    }

    #[test]
    fn a_problem_names_the_first_part_that_is_no_key() {
        assert_eq!(
            chord_problem(" + ").as_deref(),
            Some("Record a key combination, or type one such as ctrl+shift+m")
        );
        assert_eq!(
            chord_problem("ctrl+Banana+f13").as_deref(),
            Some("“Banana” isn't a key. Try Record, or names like ctrl, shift, alt, cmd, f9, space, up")
        );
        assert!(chord_problem("command+l").is_some());
    }

    #[test]
    fn nothing_typed_into_an_imported_action_can_add_a_line() {
        for toml in [
            r#"action = "launch"
command = "a\nb"
args = ["c\nd"]"#,
            r#"action = "url"
url = "x://a\nb""#,
            r#"action = "keys"
keys = "a\nb""#,
            r#"action = "http"
url = "https://a\nb""#,
            r#"action = "http"
connection = "a\nb"
url = "/a\nb""#,
            r#"action = "mqtt"
connection = "a\nb"
topic = "a\nb"
payload = "a\nb""#,
            r#"action = "obs"
connection = "a\nb"
command = "scene"
target = "a\nb""#,
            r#"action = "home_assistant"
connection = "a\nb"
service = "a\n.b"
entity = "a\nb""#,
        ] {
            let words = risk(&act(toml)).expect("is listed");
            assert_eq!(words.lines().count(), 1, "{words:?}");
        }
    }

    #[test]
    fn an_import_says_what_goes_through_a_connection() {
        for (toml, words) in [
            (
                r#"action = "http"
connection = "home"
url = "/api/lock"
method = "DELETE""#,
                "sends a web request to /api/lock through the connection “home” (DELETE)",
            ),
            (
                r#"action = "http"
connection = "home"
url = "/api"
body = "{\n  \"open\": true\n}""#,
                "sends a web request to /api through the connection “home” (POST, with { \"open\": true })",
            ),
            (
                r#"action = "mqtt"
connection = "broker"
topic = "door/set""#,
                "publishes to door/set through the connection “broker”",
            ),
            (
                r#"action = "mqtt"
connection = "broker"
topic = "door/set"
payload = "OPEN"
retain = true"#,
                "publishes “OPEN” to door/set through the connection “broker” (retained)",
            ),
            (
                r#"action = "websocket"
connection = "deck"
message = "next""#,
                "sends “next” through the connection “deck”",
            ),
            (
                r#"action = "obs"
connection = "studio"
command = "scene"
target = "Live""#,
                "switches OBS to the scene “Live” through the connection “studio”",
            ),
            (
                r#"action = "obs"
connection = "studio"
command = "toggle_mute"
target = "Mic""#,
                "mutes or unmutes “Mic” in OBS through the connection “studio”",
            ),
            (
                r#"action = "obs"
connection = "studio"
command = "toggle_stream""#,
                "starts or stops streaming in OBS through the connection “studio”",
            ),
            (
                r#"action = "obs"
connection = "studio"
command = "toggle_record""#,
                "starts or stops recording in OBS through the connection “studio”",
            ),
            (
                r#"action = "obs"
connection = "studio"
command = "save_replay""#,
                "saves the OBS replay buffer through the connection “studio”",
            ),
            (
                r#"action = "home_assistant"
connection = "ha"
service = "lock.unlock""#,
                "calls Home Assistant’s lock.unlock through the connection “ha”",
            ),
            (
                r#"action = "home_assistant"
connection = "ha"
service = "light.turn_on"
entity = "light.desk"
data = "{\"brightness_pct\": 40}""#,
                "calls Home Assistant’s light.turn_on on light.desk through the connection “ha” (with {\"brightness_pct\": 40})",
            ),
        ] {
            assert_eq!(risk(&act(toml)).as_deref(), Some(words), "{toml}");
        }
        for toml in [
            "action = \"screen\"",
            "action = \"profile\"",
            "action = \"brightness\"\nvalue = 0",
            "action = \"media\"\nkey = \"mute\"",
        ] {
            assert_eq!(risk(&act(toml)), None, "{toml}");
        }
    }
}
