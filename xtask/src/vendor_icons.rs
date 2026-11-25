//! `<package>` is the unpacked npm tarball of `@tabler/icons` (MIT).

use std::path::Path;
use std::process::Command;

/// (group, Tabler name, label), in picker order. Brand logos remain their owners' trademarks.
const ICONS: &[(&str, &str, &str)] = &[
    ("Games", "brand-steam", "Steam"),
    ("Games", "brand-xbox", "Xbox"),
    ("Games", "device-gamepad-2", "Gamepad"),
    ("Games", "brand-minecraft", "Minecraft"),
    ("Games", "brand-fortnite", "Fortnite"),
    ("Games", "brand-valorant", "Valorant"),
    ("Games", "brand-itch", "itch.io"),
    ("Games", "trophy", "Trophy"),
    ("Social", "brand-discord", "Discord"),
    ("Social", "brand-teams", "Teams"),
    ("Social", "brand-slack", "Slack"),
    ("Social", "brand-zoom", "Zoom"),
    ("Social", "brand-skype", "Skype"),
    ("Social", "brand-whatsapp", "WhatsApp"),
    ("Social", "brand-telegram", "Telegram"),
    ("Social", "brand-signal", "Signal"),
    ("Social", "brand-messenger", "Messenger"),
    ("Social", "brand-reddit", "Reddit"),
    ("Social", "brand-x", "X"),
    ("Social", "brand-instagram", "Instagram"),
    ("Social", "brand-tiktok", "TikTok"),
    ("Social", "brand-mastodon", "Mastodon"),
    ("Social", "brand-bluesky", "Bluesky"),
    ("Social", "brand-threads", "Threads"),
    ("Media", "brand-spotify", "Spotify"),
    ("Media", "brand-twitch", "Twitch"),
    ("Media", "brand-kick", "Kick"),
    ("Media", "brand-youtube", "YouTube"),
    ("Media", "brand-netflix", "Netflix"),
    ("Media", "brand-soundcloud", "SoundCloud"),
    ("Media", "brand-tidal", "Tidal"),
    ("Media", "brand-deezer", "Deezer"),
    ("Media", "brand-vlc", "VLC"),
    ("Media", "broadcast", "Go live"),
    ("Media", "video", "Video"),
    ("Media", "camera", "Camera"),
    ("Media", "music", "Music"),
    ("Media", "headphones", "Headphones"),
    ("Apps", "brand-chrome", "Chrome"),
    ("Apps", "brand-firefox", "Firefox"),
    ("Apps", "brand-edge", "Edge"),
    ("Apps", "brand-opera", "Opera"),
    ("Apps", "brand-vivaldi", "Vivaldi"),
    ("Apps", "brand-windows", "Windows"),
    ("Apps", "brand-apple", "Apple"),
    ("Apps", "brand-ubuntu", "Ubuntu"),
    ("Apps", "brand-vscode", "VS Code"),
    ("Apps", "brand-visual-studio", "Visual Studio"),
    ("Apps", "brand-github", "GitHub"),
    ("Apps", "brand-blender", "Blender"),
    ("Apps", "brand-figma", "Figma"),
    ("Apps", "brand-notion", "Notion"),
    ("Apps", "brand-trello", "Trello"),
    ("Apps", "brand-office", "Office"),
    ("Apps", "brand-gmail", "Gmail"),
    ("Apps", "brand-google-drive", "Google Drive"),
    ("Apps", "brand-onedrive", "OneDrive"),
    ("Apps", "brand-dropbox", "Dropbox"),
    ("Apps", "brand-openai", "OpenAI"),
    ("Apps", "terminal-2", "Terminal"),
    ("Apps", "folder", "Folder"),
    ("Apps", "world", "Browser"),
    ("Apps", "calculator", "Calculator"),
    ("Apps", "mail", "Mail"),
    ("Apps", "calendar", "Calendar"),
    ("Controls", "player-play", "Play"),
    ("Controls", "player-pause", "Pause"),
    ("Controls", "player-track-next", "Next track"),
    ("Controls", "player-track-prev", "Previous track"),
    ("Controls", "player-stop", "Stop"),
    ("Controls", "volume", "Volume up"),
    ("Controls", "volume-2", "Volume down"),
    ("Controls", "volume-off", "Mute"),
    ("Controls", "microphone", "Microphone"),
    ("Controls", "microphone-off", "Mic off"),
    ("Controls", "sun-high", "Bright"),
    ("Controls", "sun-low", "Dim"),
    ("Controls", "bulb", "Lights"),
    ("Controls", "moon", "Night"),
    ("System", "device-desktop", "Desktop"),
    ("System", "screenshot", "Screenshot"),
    ("System", "lock", "Lock"),
    ("System", "power", "Power"),
    ("System", "settings", "Settings"),
    ("System", "cpu", "CPU"),
    ("System", "temperature", "Temperature"),
    ("System", "keyboard", "Keyboard"),
    ("System", "mouse", "Mouse"),
    ("System", "home", "Home"),
    ("System", "arrow-left", "Back"),
    ("System", "arrow-right", "Forward"),
    ("System", "layout-grid", "Apps"),
    ("System", "refresh", "Refresh"),
    ("System", "search", "Search"),
    ("System", "copy", "Copy"),
    ("System", "clipboard", "Paste"),
    ("System", "download", "Download"),
    ("System", "upload", "Upload"),
    ("System", "trash", "Trash"),
    ("System", "bolt", "Bolt"),
    ("System", "rocket", "Rocket"),
    ("System", "star", "Star"),
    ("System", "heart", "Heart"),
    ("System", "bell", "Bell"),
    ("System", "message", "Message"),
    ("System", "code", "Code"),
    ("System", "clock", "Clock"),
];

pub fn vendor(root: &Path, pkg: &Path) -> Result<(), String> {
    let src = pkg.join("icons/outline");
    let dest = root.join("crates/opennexus-icons/icons/tabler");
    let read = |p: &Path| std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()));
    let package: serde_json::Value =
        serde_json::from_str(&read(&pkg.join("package.json"))?).map_err(|e| format!("package.json: {e}"))?;
    let version = package["version"].as_str().ok_or("package.json has no version")?;
    // Before the vendored copy is deleted, so a missing icon leaves it intact.
    if let Some((_, name, _)) = ICONS
        .iter()
        .find(|(_, name, _)| !src.join(format!("{name}.svg")).is_file())
    {
        return Err(format!("missing icon: {name}"));
    }

    if dest.exists() {
        std::fs::remove_dir_all(&dest).map_err(|e| e.to_string())?;
    }
    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    let copy = |from: &Path, to: &Path| {
        std::fs::copy(from, to)
            .map(drop)
            .map_err(|e| format!("{}: {e}", from.display()))
    };
    copy(&pkg.join("LICENSE"), &dest.join("LICENSE"))?;

    let mut out = format!(
        "//! Generated by `cargo xtask vendor-icons` from Tabler Icons {version} (MIT, `icons/tabler/LICENSE`).\n\
         //! Outline icons, single colour (`currentColor`). Brand logos remain their owners' trademarks.\n\
         \n\
         pub const ICONS: &[(&str, &str, &str, &str)] = &[\n"
    );
    for (group, name, label) in ICONS {
        copy(
            &src.join(format!("{name}.svg")),
            &dest.join(format!("{name}.svg")),
        )?;
        out += &format!(
            "    (\"{name}\", \"{label}\", \"{group}\", include_str!(\"../icons/tabler/{name}.svg\")),\n"
        );
    }
    let mut groups: Vec<&str> = Vec::new();
    for (group, ..) in ICONS {
        if !groups.contains(group) {
            groups.push(group);
        }
    }
    let groups: Vec<String> = groups.iter().map(|g| format!("\"{g}\"")).collect();
    out += &format!("];\n\npub const GROUPS: &[&str] = &[{}];\n", groups.join(", "));

    let pack = root.join("crates/opennexus-icons/src/pack.rs");
    std::fs::write(&pack, out).map_err(|e| e.to_string())?;
    let status = Command::new("rustfmt")
        .args(["--edition", "2024"])
        .arg(&pack)
        .status()
        .map_err(|e| format!("rustfmt: {e}"))?;
    if !status.success() {
        return Err("rustfmt failed on pack.rs".into());
    }
    println!("{} icons from Tabler {version}", ICONS.len());
    Ok(())
}
