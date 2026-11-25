//! The daemon presses these keys and the studio checks them, both through here, so what the
//! studio accepts is what the daemon can press.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Control,
    Shift,
    Alt,
    Meta,
    Return,
    Tab,
    Escape,
    Space,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    /// The key that types this character on the current layout.
    Char(char),
}

pub fn parse_chord(chord: &str) -> Result<Vec<Key>, String> {
    let keys: Vec<Key> = key_names(chord).map(parse_key).collect::<Result<_, _>>()?;
    if keys.is_empty() {
        return Err("empty key chord".into());
    }
    Ok(keys)
}

pub fn key_names(chord: &str) -> impl Iterator<Item = &str> {
    chord.split('+').map(str::trim).filter(|p| !p.is_empty())
}

pub fn parse_key(name: &str) -> Result<Key, String> {
    let lower = name.to_ascii_lowercase();
    Ok(match lower.as_str() {
        "ctrl" | "control" => Key::Control,
        "shift" => Key::Shift,
        "alt" | "option" => Key::Alt,
        "win" | "super" | "meta" | "cmd" => Key::Meta,
        "enter" | "return" => Key::Return,
        "tab" => Key::Tab,
        "esc" | "escape" => Key::Escape,
        "space" => Key::Space,
        "backspace" => Key::Backspace,
        "delete" | "del" => Key::Delete,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        f if f.starts_with('f') && f.len() > 1 && f[1..].parse::<u8>().is_ok() => {
            match f[1..].parse::<u8>().unwrap() {
                1 => Key::F1,
                2 => Key::F2,
                3 => Key::F3,
                4 => Key::F4,
                5 => Key::F5,
                6 => Key::F6,
                7 => Key::F7,
                8 => Key::F8,
                9 => Key::F9,
                10 => Key::F10,
                11 => Key::F11,
                12 => Key::F12,
                n => return Err(format!("unsupported function key F{n}")),
            }
        }
        _ => {
            let mut chars = lower.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => Key::Char(c),
                _ => return Err(format!("unknown key {name:?}")),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_then_the_key() {
        assert_eq!(
            parse_chord("ctrl+Shift+M"),
            Ok(vec![Key::Control, Key::Shift, Key::Char('m')])
        );
        assert_eq!(parse_chord(" alt ++ é "), Ok(vec![Key::Alt, Key::Char('é')]));
    }

    #[test]
    fn named_and_function_keys() {
        let cases = [
            ("control", Key::Control),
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
            ("up", Key::Up),
            ("down", Key::Down),
            ("left", Key::Left),
            ("right", Key::Right),
            ("home", Key::Home),
            ("end", Key::End),
            ("pageup", Key::PageUp),
            ("PageDown", Key::PageDown),
            ("f1", Key::F1),
            ("f01", Key::F1),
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
            ("f", Key::Char('f')),
            ("-", Key::Char('-')),
            ("É", Key::Char('É')),
        ];
        for (name, key) in cases {
            assert_eq!(parse_key(name), Ok(key), "{name}");
        }
    }

    #[test]
    fn what_is_no_key_says_why() {
        assert_eq!(
            parse_chord("ctrl+f13"),
            Err("unsupported function key F13".into())
        );
        assert_eq!(parse_chord("f0"), Err("unsupported function key F0".into()));
        assert_eq!(parse_chord("Banana"), Err("unknown key \"Banana\"".into()));
        assert_eq!(parse_chord(" + "), Err("empty key chord".into()));
        for bad in ["f256", "command", "windows", "f9zz"] {
            assert!(parse_key(bad).is_err(), "{bad}");
        }
    }
}
