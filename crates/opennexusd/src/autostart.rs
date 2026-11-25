use auto_launch::{AutoLaunch, AutoLaunchBuilder};

const BUNDLE_ID: &str = "io.github.s0nn1.opennexus";

fn handle() -> Result<AutoLaunch, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut b = AutoLaunchBuilder::new();
    b.set_app_name("OpenNexus");
    // macOS: ties the launch agent to the app bundle, so Login Items and its "can run in the
    // background" notice show "OpenNexus" with the app icon rather than "opennexusd".
    b.set_bundle_identifiers(&[BUNDLE_ID]);
    // Inside an AppImage this binary sits on a mount that is gone after logout: register
    // the AppImage itself, whose entry point hands `--daemon` to us.
    match std::env::var("APPIMAGE") {
        Ok(image) => b.set_app_path(&image).set_args(&["--daemon"]),
        Err(_) => b.set_app_path(&exe.to_string_lossy()),
    };
    b.build().map_err(|e| e.to_string())
}

pub fn is_enabled() -> bool {
    handle()
        .and_then(|h| h.is_enabled().map_err(|e| e.to_string()))
        .unwrap_or(false)
}

pub fn set(enabled: bool) -> Result<(), String> {
    let h = handle()?;
    if enabled { h.enable() } else { h.disable() }.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_bundle_id_is_the_packaged_one() {
        let packager = include_str!("../../../Packager.toml");
        let line = format!("identifier = \"{}\"", super::BUNDLE_ID);
        assert!(packager.lines().any(|l| l == line));
    }
}
