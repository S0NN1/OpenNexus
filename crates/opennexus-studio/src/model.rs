use opennexus_core::{Element, ElementKind, Library, Screen};

pub fn screens(lib: &Library) -> impl Iterator<Item = &Screen> {
    lib.profiles.iter().flat_map(|p| &p.screens)
}

/// Counts screen backgrounds drawn by `plugin` too.
pub fn widget_uses(lib: &Library, plugin: &str) -> usize {
    let widgets = screens(lib)
        .flat_map(|s| &s.elements)
        .filter(|e| matches!(&e.kind, ElementKind::Widget { plugin: p, .. } if p == plugin))
        .count();
    let backgrounds = screens(lib)
        .filter(|s| s.background.plugin.as_deref() == Some(plugin))
        .count();
    widgets + backgrounds
}

/// Ignores slot, width and the names images got when copied: a saved button placed and then
/// widened is still that button.
pub fn screens_with(lib: &Library, b: &Element) -> usize {
    let look = look_without_images(b);
    screens(lib)
        .filter(|s| {
            s.elements.iter().any(|e| {
                e.on_tap == b.on_tap
                    && e.on_hold == b.on_hold
                    // `zip` skips an image only one side has; the look comparison below catches that.
                    && e.images()
                        .zip(b.images())
                        .all(|(x, y)| crate::images::may_be_copies(x, y))
                    && look_without_images(e) == look
            })
        })
        .count()
}

fn look_without_images(e: &Element) -> ElementKind {
    let mut e = e.clone();
    e.for_each_image(|p| p.clear());
    e.kind
}

pub fn element_title(el: &Element) -> String {
    match &el.kind {
        ElementKind::Button { label: Some(l), .. } if !l.text.is_empty() => l.text.clone(),
        ElementKind::Button { icon: Some(ic), .. } => opennexus_icons::pack_id(&ic.image)
            .and_then(|id| opennexus_icons::ICONS.iter().find(|x| x.0 == id))
            .map_or_else(|| "Button".into(), |x| x.1.to_string()),
        ElementKind::Button { .. } => "Button".into(),
        // "now-playing" → "Now playing"
        ElementKind::Widget { plugin, .. } => {
            let words = plugin.replace(['-', '_'], " ");
            let mut c = words.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect())
                .unwrap_or_default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_numbered_image_counts_as_a_copy_only_of_the_name_it_was_made_from() {
        let button = |image: &str| -> Element {
            toml::from_str(&format!("kind = \"button\"\nicon = {{ image = \"{image}\" }}")).unwrap()
        };
        let same = |saved: &str, placed: &str| {
            let mut screen = Screen::new("Home");
            screen.elements.push(button(placed));
            let profile = opennexus_core::Profile {
                schema_version: 1,
                name: "P".into(),
                screens: vec![screen],
                dir: Default::default(),
            };
            let lib = Library {
                root: Default::default(),
                app: Default::default(),
                profiles: vec![profile],
            };
            screens_with(&lib, &button(saved)) == 1
        };
        assert!(same("icon.png", "icon.png"));
        assert!(same("icon.png", "icon-2.png"), "renamed when placed");
        assert!(same("icon-3.png", "icon.png"), "renamed when saved");
        assert!(same("page-2.png", "page-2-2.png"));
        assert!(same("art/icon.png", "icon.png"), "copied out of a folder");
        assert!(!same("page-1.png", "page-2.png"));
        assert!(!same("page-2.png", "page-3.png"));
        assert!(!same("page.png", "page-1.png"), "copies start at 2");
        assert!(!same("icon.png", "icon.jpg"));
    }
}
