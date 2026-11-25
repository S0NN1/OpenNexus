//! Uses only built-in widgets and pack icons, so screenshots never show your own media or files.

use std::path::Path;

const PROFILE: &str = r##"schema_version = 1
name = "Desk"

[[screen]]
name = "Home"

[[screen.element]]
kind = "widget"
size = 2
plugin = "clock"
settings = { date = true }

[[screen.element]]
kind = "widget"
size = 2
plugin = "sensors"
settings = { sensor = "cpu.usage" }

[[screen.element]]
kind = "button"
label = { text = "Discord" }
icon = { image = "icon-brand-discord.png", color = "#ffffff" }
accent = "#5865f2"
on_tap = { action = "launch", command = "discord" }

[[screen]]
name = "Media"

[[screen.element]]
kind = "button"
icon = { image = "icon-player-track-prev.png", color = "#ffffff" }
on_tap = { action = "media", key = "prev" }

[[screen.element]]
kind = "button"
icon = { image = "icon-player-play.png", color = "#ffffff" }
accent = "#30d158"
on_tap = { action = "media", key = "play_pause" }

[[screen.element]]
kind = "button"
icon = { image = "icon-player-track-next.png", color = "#ffffff" }
on_tap = { action = "media", key = "next" }

[[screen.element]]
kind = "button"
label = { text = "Vol -" }
icon = { image = "icon-volume-2.png", color = "#ffffff" }
on_tap = { action = "media", key = "volume_down" }

[[screen.element]]
kind = "button"
label = { text = "Vol +" }
icon = { image = "icon-volume.png", color = "#ffffff" }
on_tap = { action = "media", key = "volume_up" }

[[screen.element]]
kind = "button"
label = { text = "Mute" }
icon = { image = "icon-volume-off.png", color = "#ffffff" }
on_tap = { action = "media", key = "mute" }

[[screen]]
name = "Stream"

[[screen.element]]
kind = "button"
size = 2
label = { text = "Go live" }
icon = { image = "icon-broadcast.png", color = "#ffffff" }
background = { color = "#ff453a" }
on_tap = { action = "keys", keys = "ctrl+shift+f9" }

[[screen.element]]
kind = "button"
label = { text = "Mic" }
icon = { image = "icon-microphone-off.png", color = "#ffffff" }
on_tap = { action = "keys", keys = "ctrl+shift+m" }

[[screen.element]]
kind = "button"
label = { text = "Camera" }
icon = { image = "icon-camera.png", color = "#ffffff" }
on_tap = { action = "keys", keys = "ctrl+shift+c" }

[[screen.element]]
kind = "button"
label = { text = "Screenshot" }
icon = { image = "icon-screenshot.png", color = "#ffffff" }
on_tap = { action = "keys", keys = "win+shift+s" }

[[screen.element]]
kind = "button"
label = { text = "Twitch" }
icon = { image = "icon-brand-twitch.png", color = "#ffffff" }
accent = "#9146ff"
on_tap = { action = "url", url = "https://dashboard.twitch.tv" }
"##;

const LIBRARY: &str = r##"[[button]]
kind = "button"
label = { text = "Spotify" }
icon = { image = "icon-brand-spotify.png", color = "#ffffff" }
accent = "#1ed760"
on_tap = { action = "launch", command = "spotify" }

[[button]]
kind = "button"
label = { text = "Lock" }
icon = { image = "icon-lock.png", color = "#ffffff" }
on_tap = { action = "keys", keys = "win+l" }

[[button]]
size = 2
kind = "button"
label = { text = "Go live" }
icon = { image = "icon-broadcast.png", color = "#ffffff" }
background = { color = "#ff453a" }
on_tap = { action = "keys", keys = "ctrl+shift+f9" }

[[button]]
kind = "button"
label = { text = "Night" }
icon = { image = "icon-moon.png", color = "#ffffff" }
on_tap = { action = "brightness", value = 20 }
"##;

pub fn write(dir: &Path) -> Result<(), String> {
    let profile = dir.join("profiles/Desk");
    std::fs::create_dir_all(&profile).map_err(|e| e.to_string())?;
    std::fs::write(
        dir.join("opennexus.toml"),
        "schema_version = 1\nactive_profile = \"Desk\"\n",
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(profile.join("profile.toml"), PROFILE).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("library.toml"), LIBRARY).map_err(|e| e.to_string())?;
    let mut n = 0;
    for text in [PROFILE, LIBRARY] {
        for id in text
            .split("image = \"icon-")
            .skip(1)
            .filter_map(|s| s.split(".png\"").next())
        {
            if !profile.join(opennexus_icons::file_name(id)).exists() {
                opennexus_icons::install(id, &profile)?;
                n += 1;
            }
        }
    }
    println!("demo config with {n} icons → {}", dir.display());
    Ok(())
}
