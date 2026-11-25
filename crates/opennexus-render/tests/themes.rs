//! A separate test binary because the active theme is process-wide: this must not run beside the
//! plain-token snapshots.

use std::path::Path;

use opennexus_core::{Profile, ViewState};
use opennexus_render::Renderer;
use opennexus_theme::custom::{self, BUILTIN, DARK_STRIP, LIGHT_STRIP, Theme};

const PROFILE: &str = r##"
name = "Themes"

[[screen]]
name = "Home"
[[screen.element]]
kind = "button"
label = { text = "Default" }
[[screen.element]]
kind = "button"
label = { text = "Accent" }
accent = "#0a84ff"
[[screen.element]]
kind = "button"
size = 2
label = { text = "Own colour" }
background = { color = "#2c2c2e" }

[[screen]]
name = "Second"
"##;

#[test]
fn bundled_themes_on_the_strip() {
    let p = Profile::from_toml(PROFILE, Path::new("tests/snapshots/profile.toml")).unwrap();
    let view = ViewState {
        profile: 0,
        screen: 0,
        pressed: Some(0),
    };
    let mut r = Renderer::new();
    let plain = r.render(&p, view).clone();
    for (id, text) in BUILTIN
        .iter()
        .chain([&("dark", DARK_STRIP), &("light", LIGHT_STRIP)])
    {
        let theme = Theme::parse(id, text).unwrap();
        let bg = theme.colors["strip-bg"];
        custom::set_active(Some(theme));
        let pm = r.render(&p, view).clone();
        let at = |x, y| {
            let c = pm.pixel(x, y).unwrap().demultiply();
            [c.red(), c.green(), c.blue()]
        };
        assert_eq!(at(600, 10), [bg.0[0], bg.0[1], bg.0[2]], "{id}: strip-bg");
        assert_eq!(at(330, 10), [0x2c, 0x2c, 0x2e], "{id}: explicit colour wins");
        assert_ne!(pm.data(), plain.data(), "{id} changes the strip");
        opennexus_render::testing::assert_snapshot(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/snapshots/theme-{id}.png")),
            &pm,
        );
    }
    custom::set_active(None);
    assert_eq!(
        r.render(&p, view).data(),
        plain.data(),
        "back to the plain tokens"
    );
}
