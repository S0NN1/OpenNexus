//! Interface icons: the built-in pack, plus a few it lacks taken from Tabler Icons (MIT).

const EXTRA: &[(&str, &str)] = &[
    ("x", r#"<path d="M18 6l-12 12"/><path d="M6 6l12 12"/>"#),
    (
        "dots",
        r#"<path d="M4 12a1 1 0 1 0 2 0a1 1 0 1 0 -2 0"/><path d="M11 12a1 1 0 1 0 2 0a1 1 0 1 0 -2 0"/><path d="M18 12a1 1 0 1 0 2 0a1 1 0 1 0 -2 0"/>"#,
    ),
    (
        "pencil",
        r#"<path d="M4 20h4l10.5 -10.5a2.828 2.828 0 1 0 -4 -4l-10.5 10.5v4"/><path d="M13.5 6.5l4 4"/>"#,
    ),
    (
        "arrows-up-down",
        r#"<path d="M7 3l0 18"/><path d="M10 6l-3 -3l-3 3"/><path d="M20 18l-3 3l-3 -3"/><path d="M17 21l0 -18"/>"#,
    ),
    (
        "arrow-back-up",
        r#"<path d="M9 14l-4 -4l4 -4"/><path d="M5 10h11a4 4 0 1 1 0 8h-1"/>"#,
    ),
    (
        "arrow-forward-up",
        r#"<path d="M15 14l4 -4l-4 -4"/><path d="M19 10h-11a4 4 0 1 0 0 8h1"/>"#,
    ),
    (
        "circle-check",
        r#"<path d="M3 12a9 9 0 1 0 18 0a9 9 0 1 0 -18 0"/><path d="M9 12l2 2l4 -4"/>"#,
    ),
    (
        "info-circle",
        r#"<path d="M3 12a9 9 0 1 0 18 0a9 9 0 1 0 -18 0"/><path d="M12 9h.01"/><path d="M11 12h1v4h1"/>"#,
    ),
    (
        "alert-triangle",
        r#"<path d="M12 9v4"/><path d="M10.363 3.591l-8.106 13.534a1.914 1.914 0 0 0 1.636 2.871h16.214a1.914 1.914 0 0 0 1.636 -2.87l-8.106 -13.536a1.914 1.914 0 0 0 -3.274 0z"/><path d="M12 16h.01"/>"#,
    ),
];

pub fn svg(id: &str) -> Option<String> {
    if let Some((_, paths)) = EXTRA.iter().find(|(n, _)| *n == id) {
        return Some(format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{paths}</svg>"#
        ));
    }
    opennexus_icons::ICONS
        .iter()
        .find(|i| i.0 == id)
        .map(|i| i.3.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_interface_icon_renders() {
        for id in [
            "pencil",
            "layout-grid",
            "arrows-up-down",
            "bolt",
            "settings",
            "arrow-back-up",
            "arrow-forward-up",
            "player-play",
            "upload",
            "trash",
            "circle-check",
            "info-circle",
            "alert-triangle",
            "download",
            "sun-high",
            "sun-low",
        ] {
            let svg = super::svg(id).unwrap_or_else(|| panic!("no icon {id}"));
            let pm = opennexus_icons::rasterize_pixmap(&svg, 32).unwrap();
            assert!(pm.data().iter().any(|&b| b != 0), "{id} rendered empty");
        }
    }
}
