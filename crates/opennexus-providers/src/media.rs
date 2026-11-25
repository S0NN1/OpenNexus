//! macOS reads Spotify and Apple Music over AppleScript, the only public route since macOS 15.4
//! closed the private MediaRemote now-playing API to third-party apps.

use std::sync::{Arc, Mutex};
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
use std::time::Duration;
use std::time::Instant;

#[derive(Debug, Clone, PartialEq)]
pub struct MediaInfo {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// The player's app id (e.g. `Spotify.exe`, `SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify`).
    pub source: String,
    pub playing: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub track_key: u64,
}

/// Straight-alpha RGBA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Art {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaCommand {
    PlayPause,
    Next,
    Prev,
}

/// `Ok(false)` when no player is running.
#[cfg(target_os = "linux")]
pub fn send_to_active_player(cmd: MediaCommand) -> Result<bool, String> {
    mpris::send(cmd)
}

pub const ART_SIZE: u32 = 64;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
const POLL: Duration = Duration::from_millis(1000);

#[derive(Debug, Clone)]
struct Session {
    /// The backend's exact handle: the app id (AUMID) on Windows, the bus name on Linux, the
    /// application name on macOS.
    id: String,
    info: MediaInfo,
    /// When `info.position_ms` was true (for interpolation).
    at: Instant,
    art: Option<Arc<Art>>,
}

#[derive(Debug, Default)]
struct Shared {
    sessions: Vec<Session>,
    started: bool,
}

/// Chosen by [`pick`] on the caller's side, so a command reaches the player `now()` shows.
#[derive(Debug, Clone)]
struct Target {
    id: String,
    /// Only Windows needs it, to tell apart sessions sharing an app id (browser tabs).
    #[cfg_attr(not(windows), allow(dead_code))]
    playing: bool,
}

type CommandTx = std::sync::mpsc::Sender<(MediaCommand, Target)>;

#[derive(Debug, Clone, Default)]
pub struct Media {
    shared: Arc<Mutex<Shared>>,
    commands: Arc<Mutex<Option<CommandTx>>>,
}

fn matches(source: &str, filter: &str) -> bool {
    filter.is_empty() || source.to_ascii_lowercase().contains(&filter.to_ascii_lowercase())
}

/// The one rule behind `now`, `art` and `control`: the first playing match, else the first match.
fn pick<'a>(sessions: &'a [Session], filter: &str) -> Option<&'a Session> {
    let mut matching = sessions.iter().filter(|x| matches(&x.info.source, filter));
    let first = matching.clone().next();
    matching.find(|x| x.info.playing).or(first)
}

impl Media {
    pub fn new() -> Self {
        Self::default()
    }

    fn ensure_started(&self) {
        let mut s = self.shared.lock().unwrap();
        if s.started {
            return;
        }
        s.started = true;
        drop(s);
        #[cfg(windows)]
        {
            let (tx, rx) = std::sync::mpsc::channel();
            *self.commands.lock().unwrap() = Some(tx);
            let shared = self.shared.clone();
            std::thread::Builder::new()
                .name("media".into())
                .spawn(move || win::run(shared, rx))
                .expect("spawn media thread");
        }
        #[cfg(target_os = "linux")]
        {
            let (tx, rx) = std::sync::mpsc::channel();
            *self.commands.lock().unwrap() = Some(tx);
            let shared = self.shared.clone();
            std::thread::Builder::new()
                .name("media".into())
                .spawn(move || mpris::run(shared, rx))
                .expect("spawn media thread");
        }
        #[cfg(target_os = "macos")]
        {
            let (tx, rx) = std::sync::mpsc::channel();
            *self.commands.lock().unwrap() = Some(tx);
            let shared = self.shared.clone();
            std::thread::Builder::new()
                .name("media".into())
                .spawn(move || apple::run(shared, rx))
                .expect("spawn media thread");
        }
    }

    pub fn now(&self, filter: &str) -> Option<MediaInfo> {
        self.ensure_started();
        let s = self.shared.lock().unwrap();
        let chosen = pick(&s.sessions, filter)?;
        let mut info = chosen.info.clone();
        if info.playing {
            info.position_ms += chosen.at.elapsed().as_millis() as u64;
        }
        if info.duration_ms > 0 {
            info.position_ms = info.position_ms.min(info.duration_ms);
        }
        Some(info)
    }

    pub fn art(&self, filter: &str) -> Option<Arc<Art>> {
        self.ensure_started();
        let s = self.shared.lock().unwrap();
        pick(&s.sessions, filter).and_then(|x| x.art.clone())
    }

    pub fn control(&self, cmd: MediaCommand, filter: &str) {
        self.ensure_started();
        let target = {
            let s = self.shared.lock().unwrap();
            pick(&s.sessions, filter).map(|x| Target {
                id: x.id.clone(),
                playing: x.info.playing,
            })
        };
        if let (Some(target), Some(tx)) = (target, self.commands.lock().unwrap().as_ref()) {
            let _ = tx.send((cmd, target));
        }
    }

    /// The next `now`, `art` or `control` call starts the watcher again.
    pub fn stop(&self) {
        // Dropping the sender ends the thread at its next wake-up.
        *self.commands.lock().unwrap() = None;
        let mut s = self.shared.lock().unwrap();
        s.started = false;
        s.sessions.clear();
    }

    pub fn set_fake(&self, sessions: Vec<(MediaInfo, Option<Art>)>) {
        let mut s = self.shared.lock().unwrap();
        s.started = true;
        s.sessions = sessions
            .into_iter()
            .map(|(info, art)| Session {
                id: info.source.clone(),
                info,
                at: Instant::now(),
                art: art.map(Arc::new),
            })
            .collect();
    }
}

fn track_key(title: &str, artist: &str, album: &str, source: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (title, artist, album, source).hash(&mut h);
    h.finish()
}

pub fn decode_art(bytes: &[u8]) -> Option<Art> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let side = img.width().min(img.height());
    let (x, y) = ((img.width() - side) / 2, (img.height() - side) / 2);
    let square = image::imageops::crop_imm(&img, x, y, side, side).to_image();
    let small = image::imageops::resize(&square, ART_SIZE, ART_SIZE, image::imageops::FilterType::Triangle);
    Some(Art {
        width: ART_SIZE,
        height: ART_SIZE,
        rgba: small.into_raw(),
    })
}

/// Album art by URL (Spotify) comes through the system `curl`: where it is missing, there is no art.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn fetch_art(url: &str) -> Option<Art> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return None;
    }
    let out = std::process::Command::new("curl")
        .args(["-sfL", "--max-time", "5", "--max-filesize", "8000000", "--", url])
        .output()
        .ok()?;
    out.status.success().then_some(())?;
    decode_art(&out.stdout)
}

#[cfg(windows)]
mod win {
    use std::sync::mpsc::{Receiver, RecvTimeoutError};
    use std::sync::{Arc, Mutex};
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Gsmtc,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    };
    use windows::Storage::Streams::DataReader;

    use super::{Art, MediaCommand, MediaInfo, POLL, Session, Shared, Target, decode_art, track_key};

    /// 100 ns ticks between 1601-01-01 and 1970-01-01.
    const EPOCH_DIFF: i64 = 116_444_736_000_000_000;

    fn now_ticks() -> i64 {
        let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        EPOCH_DIFF + (d.as_nanos() / 100) as i64
    }

    pub fn run(shared: Arc<Mutex<Shared>>, commands: Receiver<(MediaCommand, Target)>) {
        opennexus_platform::init_winrt_mta();
        let manager = match Manager::RequestAsync().and_then(|op| op.join()) {
            Ok(m) => m,
            Err(e) => {
                log::warn!("media sessions unavailable: {e}");
                return;
            }
        };
        loop {
            let sessions = poll(&manager, &shared);
            shared.lock().unwrap().sessions = sessions;
            match commands.recv_timeout(POLL) {
                Ok((cmd, target)) => {
                    if let Err(e) = control(&manager, cmd, &target) {
                        log::warn!("media {cmd:?}: {e}");
                    }
                    // Players change state after accepting a command: give them a moment, or the
                    // poll right after this would show the old state for another second.
                    std::thread::sleep(std::time::Duration::from_millis(150));
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn poll(manager: &Manager, shared: &Arc<Mutex<Shared>>) -> Vec<Session> {
        let Ok(list) = manager.GetSessions() else {
            return Vec::new();
        };
        let previous = shared.lock().unwrap().sessions.clone();
        let mut out = Vec::new();
        for s in &list {
            match snapshot(&s, &previous) {
                Ok(Some(x)) => out.push(x),
                Ok(None) => {}
                Err(e) => log::debug!("media session read failed: {e}"),
            }
        }
        out
    }

    fn snapshot(s: &Gsmtc, previous: &[Session]) -> windows::core::Result<Option<Session>> {
        let source = s.SourceAppUserModelId()?.to_string();
        let props = s.TryGetMediaPropertiesAsync()?.join()?;
        let title = props.Title()?.to_string();
        if title.is_empty() {
            return Ok(None);
        }
        let artist = props.Artist()?.to_string();
        let album = props.AlbumTitle()?.to_string();
        let playing = s.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing;
        let tl = s.GetTimelineProperties()?;
        let (pos, end) = (tl.Position()?.Duration, tl.EndTime()?.Duration);
        // The player reports position as of LastUpdatedTime; advance it to "now" if playing.
        let mut position_ms = (pos / 10_000).max(0) as u64;
        if playing {
            let updated = tl.LastUpdatedTime()?.UniversalTime;
            let since = (now_ticks() - updated).max(0) / 10_000;
            position_ms += since as u64;
        }
        let key = track_key(&title, &artist, &album, &source);
        let art = match previous.iter().find(|p| p.info.track_key == key) {
            Some(p) if p.art.is_some() => p.art.clone(),
            _ => load_art(&props).map(Arc::new),
        };
        Ok(Some(Session {
            id: source.clone(),
            info: MediaInfo {
                title,
                artist,
                album,
                source,
                playing,
                position_ms,
                duration_ms: (end / 10_000).max(0) as u64,
                track_key: key,
            },
            at: Instant::now(),
            art,
        }))
    }

    fn load_art(
        props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
    ) -> Option<Art> {
        let thumb = props.Thumbnail().ok()?;
        let stream = thumb.OpenReadAsync().ok()?.join().ok()?;
        let size = u32::try_from(stream.Size().ok()?).ok()?.min(8 << 20);
        if size == 0 {
            return None;
        }
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0).ok()?).ok()?;
        reader.LoadAsync(size).ok()?.join().ok()?;
        let mut buf = vec![0u8; size as usize];
        reader.ReadBytes(&mut buf).ok()?;
        decode_art(&buf)
    }

    /// Several sessions can share an app id (browser tabs): prefer the one whose playing state matches.
    fn control(manager: &Manager, cmd: MediaCommand, target: &Target) -> windows::core::Result<()> {
        let list = manager.GetSessions()?;
        let mut found = None;
        for s in &list {
            if s.SourceAppUserModelId()? != target.id.as_str() {
                continue;
            }
            let playing = s.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing;
            if found.is_none() || playing == target.playing {
                found = Some(s);
                if playing == target.playing {
                    break;
                }
            }
        }
        let Some(s) = found else { return Ok(()) };
        match cmd {
            MediaCommand::PlayPause => s.TryTogglePlayPauseAsync()?.join()?,
            MediaCommand::Next => s.TrySkipNextAsync()?.join()?,
            MediaCommand::Prev => s.TrySkipPreviousAsync()?.join()?,
        };
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod mpris {
    use std::collections::HashMap;
    use std::sync::mpsc::{Receiver, RecvTimeoutError};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    use zbus::blocking::Connection;
    use zbus::zvariant::{OwnedValue, Value};

    use super::{
        Art, MediaCommand, MediaInfo, POLL, Session, Shared, Target, decode_art, fetch_art, track_key,
    };

    const PREFIX: &str = "org.mpris.MediaPlayer2.";
    const PATH: &str = "/org/mpris/MediaPlayer2";
    const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

    pub fn run(shared: Arc<Mutex<Shared>>, commands: Receiver<(MediaCommand, Target)>) {
        let conn = match Connection::session() {
            Ok(c) => c,
            Err(e) => {
                log::warn!("media sessions unavailable (no D-Bus session bus): {e}");
                return;
            }
        };
        loop {
            let previous = shared.lock().unwrap().sessions.clone();
            let sessions = poll(&conn, &previous);
            shared.lock().unwrap().sessions = sessions;
            match commands.recv_timeout(POLL) {
                Ok((cmd, target)) => {
                    if let Err(e) = control(&conn, cmd, &target) {
                        log::warn!("media {cmd:?}: {e}");
                    }
                    std::thread::sleep(std::time::Duration::from_millis(150));
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn players(conn: &Connection) -> zbus::Result<Vec<String>> {
        let names: Vec<String> = conn
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "ListNames",
                &(),
            )?
            .body()
            .deserialize()?;
        Ok(names.into_iter().filter(|n| n.starts_with(PREFIX)).collect())
    }

    fn poll(conn: &Connection, previous: &[Session]) -> Vec<Session> {
        let names = players(conn).unwrap_or_default();
        names
            .iter()
            .filter_map(|n| match snapshot(conn, n, previous) {
                Ok(s) => s,
                Err(e) => {
                    log::debug!("mpris {n}: {e}");
                    None
                }
            })
            .collect()
    }

    fn int(v: &Value) -> i64 {
        match v {
            Value::I64(x) => *x,
            Value::U64(x) => *x as i64,
            Value::I32(x) => i64::from(*x),
            Value::U32(x) => i64::from(*x),
            Value::Value(x) => int(x),
            _ => 0,
        }
    }

    /// Lists are joined with ", " (`xesam:artist` is a list).
    fn text(v: &Value) -> String {
        match v {
            Value::Str(s) => s.to_string(),
            Value::Array(a) => a
                .iter()
                .filter_map(|x| {
                    if let Value::Str(s) = x {
                        Some(s.as_str())
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
                .join(", "),
            Value::Value(x) => text(x),
            _ => String::new(),
        }
    }

    fn snapshot(conn: &Connection, name: &str, previous: &[Session]) -> zbus::Result<Option<Session>> {
        let mut props: HashMap<String, OwnedValue> = conn
            .call_method(
                Some(name),
                PATH,
                Some("org.freedesktop.DBus.Properties"),
                "GetAll",
                &(PLAYER,),
            )?
            .body()
            .deserialize()?;
        let meta: HashMap<String, OwnedValue> = props
            .remove("Metadata")
            .and_then(|m| m.try_into().ok())
            .unwrap_or_default();
        let get = |k: &str| meta.get(k).map(|v| text(v)).unwrap_or_default();
        let title = get("xesam:title");
        if title.is_empty() {
            return Ok(None);
        }
        let (artist, album) = (get("xesam:artist"), get("xesam:album"));
        let source = name.trim_start_matches(PREFIX).to_string();
        let playing = props.get("PlaybackStatus").is_some_and(|v| text(v) == "Playing");
        let duration_ms = meta
            .get("mpris:length")
            .map_or(0, |v| int(v).max(0) as u64 / 1000);
        let mut position_ms = props.get("Position").map_or(0, |v| int(v).max(0) as u64 / 1000);
        let key = track_key(&title, &artist, &album, &source);
        let prev = previous.iter().find(|p| p.info.track_key == key);
        // Spotify on Linux reports Position = 0 all the time: keep interpolating our own clock. This
        // misses seeks in such players (`Seeked` would report them).
        if position_ms == 0
            && let Some(p) = prev
        {
            position_ms = p.info.position_ms
                + if p.info.playing {
                    p.at.elapsed().as_millis() as u64
                } else {
                    0
                };
        }
        let art = match prev {
            Some(p) if p.art.is_some() => p.art.clone(),
            _ => meta
                .get("mpris:artUrl")
                .and_then(|v| load_art(&text(v)))
                .map(Arc::new),
        };
        Ok(Some(Session {
            id: name.to_string(),
            info: MediaInfo {
                title,
                artist,
                album,
                source,
                playing,
                position_ms,
                duration_ms,
                track_key: key,
            },
            at: Instant::now(),
            art,
        }))
    }

    fn load_art(url: &str) -> Option<Art> {
        if url.starts_with("file://") {
            let path = url::Url::parse(url).ok()?.to_file_path().ok()?;
            decode_art(&std::fs::read(path).ok()?)
        } else {
            fetch_art(url)
        }
    }

    pub fn send(cmd: MediaCommand) -> Result<bool, String> {
        let conn = Connection::session().map_err(|e| e.to_string())?;
        let names = players(&conn).map_err(|e| e.to_string())?;
        let playing = |name: &str| {
            conn.call_method(
                Some(name),
                PATH,
                Some("org.freedesktop.DBus.Properties"),
                "GetAll",
                &(PLAYER,),
            )
            .and_then(|m| m.body().deserialize::<HashMap<String, OwnedValue>>())
            .is_ok_and(|p| p.get("PlaybackStatus").is_some_and(|v| text(v) == "Playing"))
        };
        let Some(id) = names.iter().find(|n| playing(n)).or(names.first()) else {
            return Ok(false);
        };
        let target = Target {
            id: id.clone(),
            playing: true,
        };
        control(&conn, cmd, &target).map_err(|e| e.to_string())?;
        Ok(true)
    }

    fn control(conn: &Connection, cmd: MediaCommand, target: &Target) -> zbus::Result<()> {
        let method = match cmd {
            MediaCommand::PlayPause => "PlayPause",
            MediaCommand::Next => "Next",
            MediaCommand::Prev => "Previous",
        };
        conn.call_method(Some(target.id.as_str()), PATH, Some(PLAYER), method, &())?;
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod apple {
    use std::sync::mpsc::{Receiver, RecvTimeoutError};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    use opennexus_platform::AppleScript;

    use super::{MediaCommand, MediaInfo, POLL, Session, Shared, Target, fetch_art, track_key};

    /// App, then the AppleScript for its duration (ms) and art URL. Music exposes its artwork only as
    /// raw image data, so it gets no art.
    const PLAYERS: [(&str, &str, &str); 2] = [
        ("Spotify", "duration of t", "artwork url of t"),
        ("Music", "(duration of t) * 1000 as integer", "\"\""),
    ];

    /// Returns state, title, artist, album, position ms, duration ms and art URL, split by U+001F.
    /// `is running` keeps a closed app closed; `timeout` (seconds) cuts short a lost Apple event
    /// reply, which would otherwise stall for 2 minutes.
    fn poll_script(app: &str, duration: &str, art: &str, timeout: u32) -> String {
        format!(
            r#"if application "{app}" is running then
    with timeout of {timeout} seconds
        tell application "{app}"
            set t to current track
            set us to character id 31
            return (player state as text) & us & (name of t) & us & (artist of t) & us & (album of t) & us & ((player position * 1000) as integer) & us & ({duration}) & us & ({art})
        end tell
    end timeout
end if
return """#
        )
    }

    pub fn run(shared: Arc<Mutex<Shared>>, commands: Receiver<(MediaCommand, Target)>) {
        // The first Apple event may be waiting on the Automation consent dialog. A short timeout would
        // cancel it, and macOS would close the dialog and show it again on every poll: use the long
        // timeout until the player answers (a track or a refusal).
        struct Player {
            app: &'static str,
            first: AppleScript,
            steady: AppleScript,
            answered: bool,
            refusal_logged: bool,
        }
        const TIMED_OUT: i64 = -1712;
        const NOT_ALLOWED: i64 = -1743;
        let mut players: Vec<Player> = PLAYERS
            .iter()
            .filter_map(|&(app, d, a)| {
                Some(Player {
                    app,
                    first: AppleScript::new(&poll_script(app, d, a, 120))?,
                    steady: AppleScript::new(&poll_script(app, d, a, 2))?,
                    answered: false,
                    refusal_logged: false,
                })
            })
            .collect();
        loop {
            let previous = shared.lock().unwrap().sessions.clone();
            let mut sessions = Vec::new();
            for p in &mut players {
                let app = p.app;
                let result = if p.answered { &p.steady } else { &p.first }.run();
                // An empty result means the player is closed: no consent asked yet.
                p.answered |= match &result {
                    Ok(text) => !text.is_empty(),
                    Err(e) => e.number != TIMED_OUT,
                };
                match result {
                    Ok(text) => sessions.extend(parse(app, &text, &previous)),
                    // Spotify now and then drops an Apple event reply: keep the last state (still
                    // interpolated) instead of flashing "nothing playing".
                    Err(e) if e.number == TIMED_OUT => {
                        sessions.extend(previous.iter().filter(|s| s.id == app).cloned());
                        log::debug!("media ({app}): {e}");
                    }
                    // The user can fix this one, in System Settings.
                    Err(e) if e.number == NOT_ALLOWED && !p.refusal_logged => {
                        p.refusal_logged = true;
                        log::warn!("media ({app}, AppleScript): {e}");
                    }
                    // -1700/-1728: no current track.
                    Err(e) => log::debug!("media ({app}): {e}"),
                }
            }
            shared.lock().unwrap().sessions = sessions;
            match commands.recv_timeout(POLL) {
                Ok((cmd, target)) => {
                    control(cmd, &target);
                    std::thread::sleep(std::time::Duration::from_millis(150));
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    pub(super) fn parse(app: &str, text: &str, previous: &[Session]) -> Option<Session> {
        let f: Vec<&str> = text.split('\u{1f}').collect();
        let [state, title, artist, album, pos, dur, art_url] = f[..] else {
            return None;
        };
        if title.is_empty() {
            return None;
        }
        let key = track_key(title, artist, album, app);
        let art = match previous.iter().find(|p| p.info.track_key == key) {
            Some(p) if p.art.is_some() => p.art.clone(),
            _ => fetch_art(art_url).map(Arc::new),
        };
        Some(Session {
            id: app.to_string(),
            info: MediaInfo {
                title: title.into(),
                artist: artist.into(),
                album: album.into(),
                source: app.into(),
                playing: state == "playing",
                position_ms: pos.trim().parse().unwrap_or(0),
                duration_ms: dur.trim().parse().unwrap_or(0),
                track_key: key,
            },
            at: Instant::now(),
            art,
        })
    }

    fn control(cmd: MediaCommand, target: &Target) {
        let verb = match cmd {
            MediaCommand::PlayPause => "playpause",
            MediaCommand::Next => "next track",
            MediaCommand::Prev => "previous track",
        };
        // `target.id` is one of PLAYERS (set by `parse`), never outside input.
        let src = format!(
            "with timeout of 3 seconds\ntell application \"{}\" to {verb}\nend timeout",
            target.id
        );
        match AppleScript::new(&src).map(|s| s.run()) {
            None => log::warn!("media {cmd:?}: did not compile"),
            Some(Err(e)) => log::warn!("media {cmd:?}: {e}"),
            Some(Ok(_)) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn info(title: &str, source: &str, playing: bool) -> MediaInfo {
        MediaInfo {
            title: title.into(),
            artist: "A".into(),
            album: "B".into(),
            source: source.into(),
            playing,
            position_ms: 1000,
            duration_ms: 200_000,
            track_key: track_key(title, "A", "B", source),
        }
    }

    #[test]
    fn filter_prefers_playing_and_interpolates() {
        let m = Media::new();
        m.set_fake(vec![
            (info("Paused song", "Spotify.exe", false), None),
            (info("Browser video", "chrome", true), None),
        ]);
        assert_eq!(m.now("spotify").unwrap().title, "Paused song");
        assert_eq!(
            m.now("").unwrap().title,
            "Browser video",
            "any source: the playing one wins"
        );
        assert!(m.now("vlc").is_none());
        std::thread::sleep(Duration::from_millis(30));
        assert!(
            m.now("chrome").unwrap().position_ms >= 1030,
            "position advances while playing"
        );
        assert_eq!(m.now("spotify").unwrap().position_ms, 1000, "frozen while paused");
    }

    #[test]
    fn show_and_control_pick_the_same_session() {
        let m = Media::new();
        let red = Art {
            width: 1,
            height: 1,
            rgba: vec![255, 0, 0, 255],
        };
        m.set_fake(vec![
            (info("Paused", "Spotify.exe", false), None),
            (info("First playing", "Spotify.exe", true), Some(red.clone())),
            (info("Second playing", "Spotify.exe", true), None),
        ]);
        assert_eq!(m.now("spotify").unwrap().title, "First playing");
        assert_eq!(m.art("spotify").as_deref(), Some(&red));
        let s = m.shared.lock().unwrap();
        let chosen = pick(&s.sessions, "spotify").unwrap();
        assert_eq!(
            (chosen.info.title.as_str(), chosen.info.playing),
            ("First playing", true)
        );
        let paused: Vec<Session> = s.sessions.iter().filter(|x| !x.info.playing).cloned().collect();
        drop(s);
        assert_eq!(pick(&paused, "").unwrap().info.title, "Paused");
    }

    #[test]
    fn art_is_cropped_and_scaled() {
        let mut png = Vec::new();
        let img = image::RgbaImage::from_pixel(120, 80, image::Rgba([200, 30, 30, 255]));
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let art = decode_art(&png).unwrap();
        assert_eq!((art.width, art.height, art.rgba.len()), (64, 64, 64 * 64 * 4));
        assert_eq!(&art.rgba[..4], &[200, 30, 30, 255]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn applescript_result_parses() {
        let s = apple::parse(
            "Spotify",
            "playing\u{1f}Song\u{1f}Artist\u{1f}Album\u{1f}61500\u{1f}200000\u{1f}",
            &[],
        )
        .unwrap();
        assert_eq!(
            (s.id.as_str(), s.info.title.as_str(), s.info.playing),
            ("Spotify", "Song", true)
        );
        assert_eq!((s.info.position_ms, s.info.duration_ms), (61_500, 200_000));
        assert!(apple::parse("Music", "", &[]).is_none(), "closed player");
        assert!(
            apple::parse("Music", "paused\u{1f}\u{1f}\u{1f}\u{1f}0\u{1f}0\u{1f}", &[]).is_none(),
            "no track"
        );
    }
}
