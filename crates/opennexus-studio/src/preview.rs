//! Live strip preview: the daemon's own strip player, so the editor shows exactly the
//! pixels the device will.

use std::collections::HashMap;
use std::time::Instant;

use egui::{ColorImage, TextureHandle, TextureOptions};
use std::path::Path;

use opennexus_core::{Element, Profile, Screen, ViewState};
use opennexus_plugin_host::player::Player;
use opennexus_plugin_host::runtime::Widgets;

use crate::doc::Doc;

pub const STRIP_W: usize = 640;
/// Clocks move on, so a library widget is rendered again after this.
const WIDGET_PREVIEW_TTL: std::time::Duration = std::time::Duration::from_secs(30);
pub const STRIP_H: usize = 48;

pub struct Preview {
    player: Player,
    strip: Option<TextureHandle>,
    /// The last strip image, kept to snapshot the outgoing screen on a screen change.
    strip_img: Option<ColorImage>,
    /// A screen change: (from, to, the `from` screen as last drawn).
    outgoing: Option<(usize, usize, TextureHandle)>,
    /// (profile, screen, doc version) the strip texture shows.
    key: (usize, usize, u64),
    thumbs: HashMap<(usize, usize), (u64, TextureHandle)>,
    /// Keyed by the element's `Debug` text and its image folder.
    elements: HashMap<String, TextureHandle>,
    widget_previews: HashMap<String, (Instant, TextureHandle)>,
    /// An image file changed since the strip texture was drawn.
    stale: bool,
}

impl std::fmt::Debug for Preview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Preview").finish_non_exhaustive()
    }
}

fn image(pm: &opennexus_render::StripImage) -> ColorImage {
    ColorImage::from_rgba_premultiplied([STRIP_W, STRIP_H], pm.data())
}

impl Preview {
    pub fn new(doc: &Doc) -> Self {
        let widgets = Widgets::for_config(&doc.root, doc.app(), None);
        Self {
            player: Player::new(widgets, doc.app(), Instant::now()),
            strip: None,
            strip_img: None,
            outgoing: None,
            key: (usize::MAX, 0, 0),
            thumbs: HashMap::new(),
            elements: HashMap::new(),
            widget_previews: HashMap::new(),
            stale: false,
        }
    }

    /// Each with whether it is bundled.
    pub fn manifests(&self) -> Vec<(opennexus_plugin_host::Manifest, bool)> {
        self.player.manifests()
    }

    pub fn rescan_plugins(&mut self) {
        self.player.rescan_plugins();
        self.key.2 = 0;
    }

    /// Restarts the widgets, so changed grants show at once.
    pub fn apply(&mut self, app: &opennexus_core::AppConfig) {
        self.player.apply(app);
        self.player.restart();
        self.key.2 = 0;
    }

    pub fn restyle(&mut self) {
        self.key.0 = usize::MAX;
        self.thumbs.clear();
        self.elements.clear();
        self.widget_previews.clear();
    }

    /// Cheap to call every frame: the player looks at the disk at most once a second.
    fn check_files(&mut self, now: Instant) {
        if self.player.files_changed(now) {
            self.thumbs.clear();
            self.elements.clear();
            self.stale = true;
        }
    }

    pub fn strip(&mut self, ctx: &egui::Context, doc: &Doc) -> &TextureHandle {
        let now = Instant::now();
        let key = (doc.profile, doc.screen, doc.version);
        if key.2 != self.key.2 {
            self.player.sync(doc.profile());
        }
        self.check_files(now);
        let view = ViewState {
            profile: doc.profile,
            screen: doc.screen,
            pressed: None,
        };
        let changed = self.player.show(doc.profile(), view, now);
        if key != self.key || changed || self.stale || self.strip.is_none() {
            self.stale = false;
            let img = image(self.player.render(doc.profile(), view, now));
            if key.0 == self.key.0
                && key.1 != self.key.1
                && let Some(old) = self.strip_img.take()
            {
                let tex = ctx.load_texture("strip-outgoing", old, TextureOptions::LINEAR);
                self.outgoing = Some((self.key.1, key.1, tex));
            }
            self.strip_img = Some(img.clone());
            match &mut self.strip {
                Some(t) => t.set(img, TextureOptions::LINEAR),
                None => self.strip = Some(ctx.load_texture("strip", img, TextureOptions::LINEAR)),
            }
            self.key = key;
        }
        if let Some(due) = self.player.next_due(doc.profile(), view, now, true) {
            ctx.request_repaint_after(due.saturating_duration_since(now));
        }
        self.strip.as_ref().expect("rendered above")
    }

    pub fn take_outgoing(&mut self) -> Option<(usize, usize, TextureHandle)> {
        self.outgoing.take()
    }

    pub fn widget(&mut self, ctx: &egui::Context, plugin: &str, slots: u8) -> &TextureHandle {
        let fresh = self
            .widget_previews
            .get(plugin)
            .is_some_and(|(t, _)| t.elapsed() < WIDGET_PREVIEW_TTL);
        if !fresh {
            let el = Element {
                slot: Some(0),
                size: slots.clamp(1, 6),
                kind: opennexus_core::ElementKind::Widget {
                    plugin: plugin.to_string(),
                    settings: Default::default(),
                },
                on_tap: None,
                on_hold: None,
            };
            let img = self.render_alone(&el, std::path::Path::new(""), true);
            let tex = ctx.load_texture(format!("widget-{plugin}"), img, TextureOptions::LINEAR);
            self.widget_previews
                .insert(plugin.to_string(), (Instant::now(), tex));
        }
        ctx.request_repaint_after(WIDGET_PREVIEW_TTL);
        &self.widget_previews[plugin].1
    }

    fn render_alone(&mut self, element: &Element, dir: &Path, live_widget: bool) -> ColorImage {
        let mut el = element.clone();
        el.slot = Some(0);
        let profile = Profile {
            schema_version: opennexus_core::config::SCHEMA_VERSION,
            name: String::new(),
            screens: vec![Screen {
                name: String::new(),
                background: Default::default(),
                button_opacity: None,
                elements: vec![el],
            }],
            dir: dir.to_path_buf(),
        };
        let view = ViewState {
            profile: 0,
            screen: 0,
            pressed: None,
        };
        let pm = if live_widget {
            self.player.render_sample(&profile, view)
        } else {
            self.player.render_still(&profile, view)
        };
        // Crop the side inset the renderer leaves at the strip's ends, so a tile's margins match.
        let inset = opennexus_render::SIDE_INSET as usize;
        let (x0, x1) = (inset, inset + tile_width(element.size) as usize);
        let data = pm.data();
        let rgba: Vec<u8> = (0..STRIP_H)
            .flat_map(|y| &data[(y * STRIP_W + x0) * 4..(y * STRIP_W + x1) * 4])
            .copied()
            .collect();
        ColorImage::from_rgba_premultiplied([x1 - x0, STRIP_H], &rgba)
    }

    /// Images resolve against `dir`.
    pub fn element(&mut self, ctx: &egui::Context, element: &Element, dir: &Path) -> &TextureHandle {
        self.check_files(Instant::now());
        let key = format!("{element:?}|{}", dir.display());
        if !self.elements.contains_key(&key) {
            let img = self.render_alone(element, dir, false);
            let tex = ctx.load_texture(
                format!("element-{}", self.elements.len()),
                img,
                TextureOptions::LINEAR,
            );
            self.elements.insert(key.clone(), tex);
        }
        &self.elements[&key]
    }

    /// Widgets are drawn as placeholders.
    pub fn thumbnail(
        &mut self,
        ctx: &egui::Context,
        profile_idx: usize,
        profile: &Profile,
        screen: usize,
        version: u64,
    ) -> &TextureHandle {
        self.check_files(Instant::now());
        let fresh = self
            .thumbs
            .get(&(profile_idx, screen))
            .is_some_and(|(v, _)| *v == version);
        if !fresh {
            let view = ViewState {
                profile: profile_idx,
                screen,
                pressed: None,
            };
            let img = image(self.player.render_still(profile, view));
            let tex = ctx.load_texture(
                format!("thumb-{profile_idx}-{screen}"),
                img,
                TextureOptions::LINEAR,
            );
            self.thumbs.insert((profile_idx, screen), (version, tex));
        }
        &self.thumbs[&(profile_idx, screen)].1
    }
}

/// In pixels, less the side inset the renderer leaves at each strip end the element touches.
pub fn tile_width(slots: u8) -> f32 {
    let w = opennexus_core::layout::span_width(slots.clamp(1, 6)) as f32;
    let inset = opennexus_render::SIDE_INSET;
    if slots >= 6 { w - 2.0 * inset } else { w - inset }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use opennexus_render::StripImage;

    use super::*;

    const RED: egui::Color32 = egui::Color32::from_rgb(255, 0, 0);
    const BLUE: egui::Color32 = egui::Color32::from_rgb(0, 0, 255);

    fn png(path: &Path, color: egui::Color32, stamp: u64) {
        let mut img = StripImage::new(64, 48).unwrap();
        for px in img.data_mut().as_chunks_mut::<4>().0 {
            px.copy_from_slice(&color.to_array());
        }
        img.save_png(path).unwrap();
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(stamp))
            .unwrap();
    }

    fn uploads(ctx: &egui::Context) -> Vec<egui::Color32> {
        let mut delta = ctx.tex_manager().write().take_delta();
        let pixels = delta
            .set
            .values()
            .flatten()
            .filter_map(|delta| {
                let egui::ImageData::Color(img) = &delta.image;
                (img.size[1] == STRIP_H).then(|| img.pixels[24 * img.size[0] + 50])
            })
            .collect();
        delta.clear();
        pixels
    }

    #[test]
    fn a_replaced_image_file_is_redrawn() {
        let tmp = opennexus_pack::TempDir::new(&std::env::temp_dir(), "preview-test").unwrap();
        let dir = tmp.0.join("profiles/Default");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("profile.toml"),
            "name = \"Default\"\n[[screen]]\nname = \"Home\"\n[[screen.element]]\n\
             kind = \"button\"\nbackground = { image = \"a.png\" }\n",
        )
        .unwrap();
        png(&dir.join("a.png"), RED, 1_000);
        let doc = Doc::load(&tmp.0).unwrap();
        let ctx = egui::Context::default();
        let mut preview = Preview::new(&doc);
        let button = doc.profile().screens[0].elements[0].clone();
        let draw = |preview: &mut Preview| {
            preview.strip(&ctx, &doc);
            preview.thumbnail(&ctx, 0, doc.profile(), 0, doc.version);
            preview.element(&ctx, &button, &dir);
            uploads(&ctx)
        };
        assert_eq!(draw(&mut preview), [RED, RED, RED]);
        assert_eq!(draw(&mut preview), [], "nothing changed, nothing uploaded");

        png(&dir.join("a.png"), BLUE, 2_000);
        // `sync` lets the next check look at the disk at once.
        preview.player.sync(doc.profile());
        assert_eq!(draw(&mut preview), [BLUE, BLUE, BLUE]);
    }
}
