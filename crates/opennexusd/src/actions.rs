use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use log::{info, warn};
use opennexus_core::{Action, MediaKey, keys, parse_chord};

pub struct Executor {
    enigo: Option<Enigo>,
}

impl Executor {
    pub fn new() -> Self {
        Self { enigo: None }
    }

    fn keyboard(&mut self) -> Option<&mut Enigo> {
        if self.enigo.is_none() {
            self.enigo = Enigo::new(&Settings::default())
                .map_err(|e| warn!("keyboard emulation unavailable: {e}"))
                .ok();
        }
        self.enigo.as_mut()
    }

    pub fn run(&mut self, action: &Action) {
        info!("action: {action:?}");
        match action {
            Action::Url { url } => {
                // `open` can't show folders on Windows: see `open_folder`.
                let r = match local_dir(url) {
                    Some(dir) => opennexus_platform::open_folder(&dir),
                    None => open::that_detached(url),
                };
                if let Err(e) = r {
                    warn!("open {url}: {e}");
                }
            }
            Action::Launch { command, args } => {
                if let Err(e) = std::process::Command::new(command).args(args).spawn() {
                    warn!("launch {command}: {e}");
                }
            }
            Action::Media { key } => {
                #[cfg(target_os = "linux")]
                match linux_media(*key) {
                    Ok(()) => return,
                    Err(e) => warn!("media key {key:?}: {e}; falling back to a key press"),
                }
                let k = media(*key);
                if let Some(kb) = self.keyboard()
                    && let Err(e) = kb.key(k, Direction::Click)
                {
                    warn!("media key {key:?}: {e}");
                }
            }
            Action::Keys { keys } => match chord(keys) {
                Ok(chord) => {
                    if let Some(kb) = self.keyboard()
                        && let Err(e) = press_chord(kb, &chord)
                    {
                        warn!("keys {keys:?}: {e}");
                    }
                }
                Err(e) => warn!("keys {keys:?}: {e}"),
            },
            // Handled elsewhere: by the controller, the device thread or the connections hub.
            Action::Screen { .. }
            | Action::Profile { .. }
            | Action::Brightness { .. }
            | Action::Http { .. }
            | Action::Mqtt { .. }
            | Action::Websocket { .. }
            | Action::Obs { .. }
            | Action::HomeAssistant { .. } => {}
        }
    }
}

#[cfg(any(target_os = "linux", test))]
fn wpctl_args(k: MediaKey) -> Option<&'static [&'static str]> {
    const SINK: &str = "@DEFAULT_AUDIO_SINK@";
    match k {
        MediaKey::Mute => Some(&["set-mute", SINK, "toggle"]),
        // `-l 1.0` stops at 100%, like the desktop's own volume keys.
        MediaKey::VolumeUp => Some(&["set-volume", "-l", "1.0", SINK, "5%+"]),
        MediaKey::VolumeDown => Some(&["set-volume", SINK, "5%-"]),
        MediaKey::PlayPause | MediaKey::Next | MediaKey::Prev => None,
    }
}

/// On Wayland, faked key presses go through GNOME's Remote Desktop prompt, so use `wpctl` and MPRIS.
/// An error means "not available here": the caller falls back to a key press.
#[cfg(target_os = "linux")]
fn linux_media(k: MediaKey) -> Result<(), String> {
    use opennexus_providers::media::{MediaCommand, send_to_active_player};
    if let Some(args) = wpctl_args(k) {
        let status = std::process::Command::new("wpctl")
            .args(args)
            .status()
            .map_err(|e| format!("wpctl: {e}"))?;
        return if status.success() {
            Ok(())
        } else {
            Err(format!("wpctl {}: {status}", args.join(" ")))
        };
    }
    let cmd = match k {
        MediaKey::Next => MediaCommand::Next,
        MediaKey::Prev => MediaCommand::Prev,
        _ => MediaCommand::PlayPause,
    };
    if !send_to_active_player(cmd)? {
        // Nothing to control; a faked key would only bring up the prompt.
        info!("media key {k:?}: no media player running");
    }
    Ok(())
}

fn media(k: MediaKey) -> Key {
    match k {
        MediaKey::PlayPause => Key::MediaPlayPause,
        MediaKey::Next => Key::MediaNextTrack,
        MediaKey::Prev => Key::MediaPrevTrack,
        MediaKey::VolumeUp => Key::VolumeUp,
        MediaKey::VolumeDown => Key::VolumeDown,
        MediaKey::Mute => Key::VolumeMute,
    }
}

fn local_dir(url: &str) -> Option<std::path::PathBuf> {
    let path = match url.trim().strip_prefix("file://") {
        Some(rest) => {
            let rest = rest.strip_prefix("localhost").unwrap_or(rest);
            // `file:///C:/x` on Windows: the slash before the drive letter isn't part of it.
            let rest = match rest.as_bytes() {
                [b'/', d, b':', ..] if d.is_ascii_alphabetic() => &rest[1..],
                _ => rest,
            };
            percent_decode(rest)?
        }
        None => url.trim().to_string(),
    };
    let path = std::path::PathBuf::from(path);
    path.is_dir().then_some(path)
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn chord(keys: &str) -> Result<Vec<Key>, String> {
    Ok(parse_chord(keys)?.into_iter().map(enigo_key).collect())
}

fn enigo_key(k: keys::Key) -> Key {
    use keys::Key as K;
    match k {
        K::Control => Key::Control,
        K::Shift => Key::Shift,
        K::Alt => Key::Alt,
        K::Meta => Key::Meta,
        K::Return => Key::Return,
        K::Tab => Key::Tab,
        K::Escape => Key::Escape,
        K::Space => Key::Space,
        K::Backspace => Key::Backspace,
        K::Delete => Key::Delete,
        K::Up => Key::UpArrow,
        K::Down => Key::DownArrow,
        K::Left => Key::LeftArrow,
        K::Right => Key::RightArrow,
        K::Home => Key::Home,
        K::End => Key::End,
        K::PageUp => Key::PageUp,
        K::PageDown => Key::PageDown,
        K::F1 => Key::F1,
        K::F2 => Key::F2,
        K::F3 => Key::F3,
        K::F4 => Key::F4,
        K::F5 => Key::F5,
        K::F6 => Key::F6,
        K::F7 => Key::F7,
        K::F8 => Key::F8,
        K::F9 => Key::F9,
        K::F10 => Key::F10,
        K::F11 => Key::F11,
        K::F12 => Key::F12,
        K::Char(c) => Key::Unicode(c),
    }
}

/// Releases every modifier that went down even after a failure: one left held would act on all typing.
fn press_chord(kb: &mut Enigo, chord: &[Key]) -> enigo::InputResult<()> {
    let (last, mods) = chord.split_last().expect("non-empty");
    let mut held = 0;
    let mut result = Ok(());
    for m in mods {
        result = kb.key(*m, Direction::Press);
        if result.is_err() {
            break;
        }
        held += 1;
    }
    if result.is_ok() {
        result = kb.key(*last, Direction::Click);
    }
    for m in mods[..held].iter().rev() {
        let released = kb.key(*m, Direction::Release);
        if result.is_ok() {
            result = released;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_keys_target_the_default_output_and_transport_keys_do_not_use_wpctl() {
        assert_eq!(
            wpctl_args(MediaKey::Mute),
            Some(&["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"][..])
        );
        assert_eq!(wpctl_args(MediaKey::VolumeUp).unwrap().last(), Some(&"5%+"));
        assert_eq!(wpctl_args(MediaKey::VolumeDown).unwrap().last(), Some(&"5%-"));
        for k in [MediaKey::PlayPause, MediaKey::Next, MediaKey::Prev] {
            assert_eq!(wpctl_args(k), None);
        }
    }

    #[test]
    fn folder_urls() {
        let dir = std::env::temp_dir().join("opennexus actions test");
        std::fs::create_dir_all(&dir).unwrap();
        let s = dir.to_string_lossy().replace('\\', "/");
        let url = |p: &str| {
            let sep = if p.starts_with('/') { "" } else { "/" };
            format!("file://{sep}{}", p.replace(' ', "%20"))
        };
        assert_eq!(local_dir(&url(&s)).as_deref(), Some(std::path::Path::new(&s)));
        assert_eq!(local_dir(&s).as_deref(), Some(std::path::Path::new(&s)));
        assert_eq!(local_dir("https://example.com"), None);
        assert_eq!(local_dir("steam://run/440"), None);
        assert_eq!(local_dir(&url(&format!("{s}/missing"))), None);
        assert_eq!(percent_decode("a%20b%zz").as_deref(), Some("a b%zz"));
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn chords() {
        assert_eq!(
            chord("ctrl+shift+m").unwrap(),
            vec![Key::Control, Key::Shift, Key::Unicode('m')]
        );
        assert_eq!(chord("Alt + F4").unwrap(), vec![Key::Alt, Key::F4]);
        assert!(chord("ctrl+banana").is_err());
        assert!(chord("").is_err());
    }

    #[test]
    fn every_spelling_presses_its_key() {
        let cases = [
            ("ctrl", Key::Control),
            ("Control", Key::Control),
            ("SHIFT", Key::Shift),
            ("alt", Key::Alt),
            ("option", Key::Alt),
            ("win", Key::Meta),
            ("super", Key::Meta),
            ("meta", Key::Meta),
            ("cmd", Key::Meta),
            ("enter", Key::Return),
            ("return", Key::Return),
            ("tab", Key::Tab),
            ("esc", Key::Escape),
            ("escape", Key::Escape),
            ("space", Key::Space),
            ("backspace", Key::Backspace),
            ("delete", Key::Delete),
            ("del", Key::Delete),
            ("up", Key::UpArrow),
            ("down", Key::DownArrow),
            ("left", Key::LeftArrow),
            ("right", Key::RightArrow),
            ("home", Key::Home),
            ("end", Key::End),
            ("pageup", Key::PageUp),
            ("PageDown", Key::PageDown),
            ("f1", Key::F1),
            ("f2", Key::F2),
            ("f3", Key::F3),
            ("f4", Key::F4),
            ("f5", Key::F5),
            ("f6", Key::F6),
            ("f7", Key::F7),
            ("f8", Key::F8),
            ("f9", Key::F9),
            ("f10", Key::F10),
            ("f11", Key::F11),
            ("F12", Key::F12),
            ("f01", Key::F1),
            ("f", Key::Unicode('f')),
            ("M", Key::Unicode('m')),
            ("-", Key::Unicode('-')),
            ("é", Key::Unicode('é')),
            ("É", Key::Unicode('É')),
        ];
        for (name, key) in cases {
            assert_eq!(chord(name), Ok(vec![key]), "{name}");
        }
        assert_eq!(chord(" ctrl ++ m "), Ok(vec![Key::Control, Key::Unicode('m')]));
        for bad in ["f0", "f13", "f256", "command", "windows", "+", "ctrl+f9zz"] {
            assert!(chord(bad).is_err(), "{bad}");
        }
        assert_eq!(chord("f13"), Err("unsupported function key F13".into()));
        assert_eq!(chord("Banana"), Err("unknown key \"Banana\"".into()));
        assert_eq!(chord("  "), Err("empty key chord".into()));
    }
}
