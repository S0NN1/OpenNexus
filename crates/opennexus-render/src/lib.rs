//! The studio's preview uses this renderer too, so the editor shows exactly the device's pixels.

#![forbid(unsafe_code)]

pub mod backdrop;
pub mod ops;
#[doc(hidden)]
pub mod testing;

pub type StripImage = tiny_skia::Pixmap;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, SwashCache, Wrap};
use opennexus_core::{Background, Color, ElementKind, Placement, Profile, ViewState};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform};

/// Modification time and length when decoded; None if the file could not be read.
type FileStamp = Option<(SystemTime, u64)>;

fn file_stamp(path: &Path) -> FileStamp {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

fn drop_changed<T>(cache: &mut HashMap<PathBuf, (FileStamp, T)>) -> bool {
    let before = cache.len();
    cache.retain(|path, (stamp, _)| *stamp == file_stamp(path));
    cache.len() != before
}

pub const WIDTH: u32 = 640;
pub const HEIGHT: u32 = 48;

/// Element index under which [`Renderer::render_with`] asks for the screen's background plugin.
pub const BACKGROUND: usize = usize::MAX;

#[derive(Debug, Clone)]
pub struct Style {
    pub screen_bg: Color,
    pub button_fill: Color,
    pub button_outline: Color,
    /// Must be opaque: the label's contrast colour is chosen against it.
    pub button_pressed: Color,
    pub text: Color,
    pub radius: f32,
    pub inset_y: f32,
    pub dot_on: Color,
    pub dot_off: Color,
    pub widget_outline: Color,
    pub muted_text: Color,
}

impl Default for Style {
    /// Always the dark tokens: the strip has a single appearance.
    fn default() -> Self {
        let t = opennexus_theme::Tokens::get();
        let c = |name: &str| t.color(opennexus_theme::Mode::Dark, name);
        // Without a custom theme, labels are white and outlines grey, not the `strip-text` and
        // `strip-accent` tokens.
        let theme = opennexus_theme::custom::active();
        let themed = |name: &str| theme.as_ref().and_then(|th| th.colors.get(name).copied());
        Self {
            screen_bg: c("strip-bg"),
            button_fill: c("strip-button"),
            button_outline: themed("strip-accent").unwrap_or_else(|| c("strip-button-pressed")),
            button_pressed: c("strip-button-pressed"),
            text: themed("strip-text").unwrap_or(Color::WHITE),
            radius: t.radius("strip-button"),
            inset_y: 3.0,
            dot_on: c("strip-dot-active"),
            dot_off: c("strip-dot"),
            widget_outline: c("strip-text-secondary"),
            muted_text: c("strip-text-secondary"),
        }
    }
}

pub struct Renderer {
    fonts: FontSystem,
    glyphs: SwashCache,
    images: HashMap<PathBuf, (FileStamp, Option<Pixmap>)>,
    backdrops: HashMap<PathBuf, (FileStamp, Option<backdrop::Backdrop>)>,
    clock: std::time::Duration,
    pub animate: bool,
    pixmap: Pixmap,
    pub style: Style,
    style_of: u64,
    pub live: Live,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Live {
    pub lit: std::collections::HashSet<usize>,
    /// By element index: true if the action worked (green outline), false if it failed (red).
    pub flash: HashMap<usize, bool>,
}

fn flash(name: &str) -> Color {
    opennexus_theme::Tokens::get().base_color(opennexus_theme::Mode::Dark, name)
}

impl std::fmt::Debug for Renderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Renderer")
            .field("cached_images", &self.images.len())
            .finish_non_exhaustive()
    }
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

/// Only the embedded font, so output is identical on every OS; read from the binary image, with no heap copy.
fn strip_fonts() -> FontSystem {
    let mut db = cosmic_text::fontdb::Database::new();
    db.load_font_source(cosmic_text::fontdb::Source::Binary(std::sync::Arc::new(
        opennexus_theme::fonts::INTER_MEDIUM,
    )));
    FontSystem::new_with_locale_and_db("en-US".into(), db)
}

/// Inter's default spacing gets cramped at 10 px and below, so `strip-tracking-small` (px) is added there.
fn strip_attrs(px: f32) -> Attrs<'static> {
    let a = Attrs::new()
        .family(Family::Name(opennexus_theme::fonts::FAMILY))
        .weight(cosmic_text::Weight::MEDIUM);
    if px <= 10.0 {
        let tracking = opennexus_theme::Tokens::get().type_num("strip-tracking-small");
        a.letter_spacing(tracking / px.max(1.0))
    } else {
        a
    }
}

/// Measuring and drawing both go through this, so a label measures exactly as it is drawn.
fn shape(fonts: &mut FontSystem, text: &str, px: f32) -> Buffer {
    let px = px.max(1.0);
    let mut buf = Buffer::new(fonts, Metrics::new(px, px * 1.2));
    let mut b = buf.borrow_with(fonts);
    b.set_wrap(Wrap::None);
    b.set_size(None, None);
    b.set_text(text, &strip_attrs(px), Shaping::Advanced, None);
    b.shape_until_scroll(false);
    buf
}

fn line_width(buf: &Buffer) -> f32 {
    buf.layout_runs().map(|r| r.line_w).fold(0.0, f32::max)
}

impl Renderer {
    pub fn new() -> Self {
        Self {
            fonts: strip_fonts(),
            glyphs: SwashCache::new(),
            images: HashMap::new(),
            backdrops: HashMap::new(),
            clock: std::time::Duration::ZERO,
            animate: true,
            pixmap: Pixmap::new(WIDTH, HEIGHT).expect("non-zero size"),
            style: Style::default(),
            style_of: opennexus_theme::custom::generation(),
            live: Live::default(),
        }
    }

    pub fn clear_image_cache(&mut self) {
        self.images.clear();
        self.backdrops.clear();
    }

    /// Costs a `stat` per cached file, so it is for the studio, whose files change under it. The
    /// daemon reloads on a change instead.
    pub fn forget_changed_images(&mut self) -> bool {
        drop_changed(&mut self.images) | drop_changed(&mut self.backdrops)
    }

    /// `t` is the time since animations started.
    pub fn set_clock(&mut self, t: std::time::Duration) {
        self.clock = t;
    }

    /// None: nothing animates, or [`Renderer::animate`] is off.
    pub fn next_frame_in(&mut self, profile: &Profile, view: ViewState) -> Option<std::time::Duration> {
        if !self.animate {
            return None;
        }
        let rel = profile.screens.get(view.screen)?.background.image.as_deref()?;
        let clock = self.clock;
        match self.backdrop(&profile.dir, rel)? {
            backdrop::Backdrop::Animated(a) => Some(a.at(clock).1),
            backdrop::Backdrop::Still(_) => None,
        }
    }

    pub fn render(&mut self, profile: &Profile, view: ViewState) -> &Pixmap {
        self.render_with(profile, view, &mut |_, _, _| WidgetContent::Missing)
    }

    /// `widgets(element_index, width, height)` gives each widget's content.
    pub fn render_with(
        &mut self,
        profile: &Profile,
        view: ViewState,
        widgets: &mut dyn FnMut(usize, u32, u32) -> WidgetContent,
    ) -> &Pixmap {
        let screen = &profile.screens[view.screen];
        let theme = opennexus_theme::custom::generation();
        if theme != self.style_of {
            self.style = Style::default();
            self.style_of = theme;
        }
        let style = self.style.clone();
        let mut pm = std::mem::replace(&mut self.pixmap, Pixmap::new(1, 1).unwrap());
        pm.fill(skia(screen.background.color.unwrap_or(style.screen_bg)));
        let full = Rect::from_xywh(0.0, 0.0, WIDTH as f32, HEIGHT as f32).unwrap();
        if let Some(rel) = screen.background.image.as_deref() {
            let t = if self.animate {
                self.clock
            } else {
                std::time::Duration::ZERO
            };
            match self.backdrop(&profile.dir, rel) {
                Some(backdrop::Backdrop::Still(img)) => draw_cover(&mut pm, img, full, 1.0),
                Some(backdrop::Backdrop::Animated(a)) => {
                    pm.draw_pixmap(
                        0,
                        0,
                        a.at(t).0.as_ref(),
                        &PixmapPaint::default(),
                        Transform::identity(),
                        None,
                    );
                }
                None => {}
            }
        }
        if let Some(plugin) = &screen.background.plugin {
            match widgets(BACKGROUND, WIDTH, HEIGHT) {
                WidgetContent::Ops(list) => self.draw_ops(&mut pm, full, &list),
                WidgetContent::Error(e) => {
                    let clip = ClipRect::from(full);
                    let msg = format!("{plugin}: {e}");
                    self.text_at(
                        &mut pm,
                        &msg,
                        10.0,
                        style.muted_text,
                        6.0,
                        HEIGHT as f32 / 2.0,
                        ops::Align::Start,
                        clip,
                    );
                }
                WidgetContent::Missing => {}
            }
        }

        let placements = screen.placements();
        for p in &placements {
            let el = &screen.elements[p.index];
            let pressed = view.pressed == Some(p.index);
            match &el.kind {
                ElementKind::Button {
                    label,
                    icon,
                    background,
                    accent,
                    ..
                } => {
                    let pressed = pressed || self.live.lit.contains(&p.index);
                    let outline = match self.live.flash.get(&p.index) {
                        Some(true) => flash("success"),
                        Some(false) => flash("danger"),
                        None => accent.unwrap_or(style.button_outline),
                    };
                    let pressed_fill = accent.unwrap_or(style.button_pressed);
                    let opacity = screen.button_opacity(background.as_ref());
                    self.draw_button_frame(
                        &mut pm,
                        &profile.dir,
                        p,
                        background.as_ref(),
                        (outline, pressed_fill),
                        pressed,
                        opacity,
                    );
                    // White is every label's default, so it means "follow the theme".
                    let ink = |c: Color| if c == Color::WHITE { style.text } else { c };
                    let fg = |c: Color| if pressed { contrast(pressed_fill) } else { ink(c) };
                    let icon_px = icon.as_ref().map(|i| i.size.icon_px());
                    let has_label = label.as_ref().is_some_and(|l| !l.text.is_empty());
                    let mid = element_mid(p);
                    if let (Some(icon), Some(size)) = (icon, icon_px) {
                        let size = if has_label { size.min(24.0) } else { size };
                        let cy = if has_label { 17.0 } else { HEIGHT as f32 / 2.0 };
                        if let Some(img) = self.image(&profile.dir, Some(&icon.image)).cloned() {
                            let tint = icon.color.map(fg).or(pressed.then(|| contrast(pressed_fill)));
                            draw_icon(&mut pm, &img, mid, cy, size, tint);
                        }
                    }
                    if let Some(l) = label.as_ref().filter(|_| has_label) {
                        let cy = if icon.is_some() { 37.0 } else { HEIGHT as f32 / 2.0 };
                        self.draw_text(&mut pm, &l.text, l.size.text_px(), fg(l.color), mid, cy, p);
                    }
                }
                ElementKind::Widget { plugin, .. } => {
                    let r = element_rect(p, style.inset_y);
                    let size = (r.width().round() as u32, r.height().round() as u32);
                    match widgets(p.index, size.0, size.1) {
                        WidgetContent::Ops(list) => {
                            let fill = fade(style.button_fill, screen.button_opacity(None));
                            fill_rrect(&mut pm, r, style.radius, fill);
                            self.draw_ops(&mut pm, r, &list);
                            let outline = if pressed {
                                style.dot_on
                            } else {
                                style.button_outline
                            };
                            stroke_rrect(&mut pm, r, style.radius, outline, 1.5, None);
                        }
                        other => {
                            stroke_rrect(
                                &mut pm,
                                r,
                                style.radius,
                                style.widget_outline,
                                1.0,
                                Some([3.0, 3.0]),
                            );
                            let msg = match other {
                                WidgetContent::Error(e) => format!("{plugin}: {e}"),
                                _ => plugin.clone(),
                            };
                            let mid = element_mid(p);
                            self.draw_text(
                                &mut pm,
                                &msg,
                                10.0,
                                style.muted_text,
                                mid,
                                HEIGHT as f32 / 2.0,
                                p,
                            );
                        }
                    }
                }
            }
        }

        let n = profile.screens.len();
        if n > 1 {
            for i in 0..n {
                let cx = WIDTH as f32 / 2.0 + (i as f32 - (n - 1) as f32 / 2.0) * 8.0;
                let c = if i == view.screen {
                    style.dot_on
                } else {
                    style.dot_off
                };
                fill_circle(&mut pm, cx, HEIGHT as f32 - 1.5, 1.5, c);
            }
        }
        self.pixmap = pm;
        &self.pixmap
    }

    pub fn picture(&self) -> &Pixmap {
        &self.pixmap
    }

    pub fn render_rgb(&mut self, profile: &Profile, view: ViewState, out: &mut [u8]) {
        self.render_rgb_with(profile, view, &mut |_, _, _| WidgetContent::Missing, out);
    }

    pub fn render_rgb_with(
        &mut self,
        profile: &Profile,
        view: ViewState,
        widgets: &mut dyn FnMut(usize, u32, u32) -> WidgetContent,
        out: &mut [u8],
    ) {
        assert_eq!(out.len(), (WIDTH * HEIGHT * 3) as usize, "rgb buffer size");
        let pm = self.render_with(profile, view, widgets);
        for (dst, src) in out.as_chunks_mut::<3>().0.iter_mut().zip(pm.pixels()) {
            let c = src.demultiply();
            dst.copy_from_slice(&[c.red(), c.green(), c.blue()]);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_button_frame(
        &mut self,
        pm: &mut Pixmap,
        dir: &Path,
        p: &Placement,
        bg: Option<&Background>,
        (outline, pressed_fill): (Color, Color),
        pressed: bool,
        opacity: f32,
    ) {
        let r = element_rect(p, self.style.inset_y);
        let fill = if pressed {
            pressed_fill
        } else {
            fade(
                bg.and_then(|b| b.color).unwrap_or(self.style.button_fill),
                opacity,
            )
        };
        fill_rrect(pm, r, self.style.radius, fill);
        if !pressed && let Some(img) = self.image(dir, bg.and_then(|b| b.image.as_deref())) {
            let img = img.clone();
            draw_cover(pm, &img, r, opacity);
        }
        stroke_rrect(pm, r, self.style.radius, outline, 1.5, None);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &mut self,
        pm: &mut Pixmap,
        text: &str,
        px: f32,
        color: Color,
        cx: f32,
        cy: f32,
        clip: &Placement,
    ) {
        let clip_rect = ClipRect {
            x0: clip.x0 as f32 + 4.0 + if clip.x0 == 0 { SIDE_INSET } else { 0.0 },
            y0: 0.0,
            x1: clip.x1 as f32 - 4.0 - if clip.x1 >= WIDTH { SIDE_INSET } else { 0.0 },
            y1: HEIGHT as f32,
        };
        if text.is_empty() || px < 1.0 {
            return;
        }
        let buf = shape(&mut self.fonts, text, px);
        let x = (cx - line_width(&buf) / 2.0).max(clip_rect.x0);
        self.draw_line(pm, buf, px, color, x, cy, clip_rect);
    }

    pub fn measure_text(&mut self, text: &str, px: f32) -> f32 {
        line_width(&shape(&mut self.fonts, text, px))
    }

    #[allow(clippy::too_many_arguments)]
    fn text_at(
        &mut self,
        pm: &mut Pixmap,
        text: &str,
        px: f32,
        color: Color,
        x: f32,
        cy: f32,
        align: ops::Align,
        clip: ClipRect,
    ) {
        if text.is_empty() || px < 1.0 {
            return;
        }
        let buf = shape(&mut self.fonts, text, px);
        let w = line_width(&buf);
        let left = match align {
            ops::Align::Start => x,
            ops::Align::Center => x - w / 2.0,
            ops::Align::End => x - w,
        };
        self.draw_line(pm, buf, px, color, left, cy, clip);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_line(
        &mut self,
        pm: &mut Pixmap,
        mut buf: Buffer,
        px: f32,
        color: Color,
        left: f32,
        cy: f32,
        clip: ClipRect,
    ) {
        let ox = left.round() as i32;
        let oy = (cy - px * 1.2 / 2.0).round() as i32;
        let (cx0, cx1) = (clip.x0.floor() as i32, clip.x1.ceil() as i32);
        let (cy0, cy1) = (clip.y0.floor() as i32, clip.y1.ceil() as i32);
        let tc = cosmic_text::Color::rgba(color.0[0], color.0[1], color.0[2], color.0[3]);
        buf.draw(&mut self.fonts, &mut self.glyphs, tc, |gx, gy, w, h, c| {
            for yy in 0..h as i32 {
                for xx in 0..w as i32 {
                    let (px_x, px_y) = (ox + gx + xx, oy + gy + yy);
                    if (cx0..cx1).contains(&px_x) && (cy0..cy1).contains(&px_y) {
                        blend(pm, px_x, px_y, [c.r(), c.g(), c.b()], c.a());
                    }
                }
            }
        });
    }

    fn draw_ops(&mut self, pm: &mut Pixmap, area: Rect, ops_list: &[ops::DrawOp]) {
        let base = ClipRect::from(area);
        let mut stack = vec![base];
        let mut mask = clip_mask(base);
        let t = Transform::from_translate(area.left(), area.top());
        for op in ops_list {
            let clip = *stack.last().unwrap();
            match op {
                ops::DrawOp::FillRect { rect, radius, color } => {
                    if let Some(r) = rect.to_skia() {
                        let path = if *radius > 0.0 {
                            rrect(r, *radius)
                        } else {
                            PathBuilder::from_rect(r)
                        };
                        pm.fill_path(&path, &paint(*color), FillRule::Winding, t, Some(&mask));
                    }
                }
                ops::DrawOp::StrokeRect {
                    rect,
                    radius,
                    width,
                    color,
                } => {
                    if let Some(r) = rect.to_skia() {
                        let path = if *radius > 0.0 {
                            rrect(r, *radius)
                        } else {
                            PathBuilder::from_rect(r)
                        };
                        let stroke = Stroke {
                            width: *width,
                            ..Stroke::default()
                        };
                        pm.stroke_path(&path, &paint(*color), &stroke, t, Some(&mask));
                    }
                }
                ops::DrawOp::Circle { cx, cy, r, color } => {
                    if let Some(path) = PathBuilder::from_circle(*cx, *cy, *r) {
                        pm.fill_path(&path, &paint(*color), FillRule::Winding, t, Some(&mask));
                    }
                }
                ops::DrawOp::Line {
                    x0,
                    y0,
                    x1,
                    y1,
                    width,
                    color,
                } => {
                    let mut pb = PathBuilder::new();
                    pb.move_to(*x0, *y0);
                    pb.line_to(*x1, *y1);
                    if let Some(path) = pb.finish() {
                        let stroke = Stroke {
                            width: *width,
                            line_cap: tiny_skia::LineCap::Round,
                            ..Stroke::default()
                        };
                        pm.stroke_path(&path, &paint(*color), &stroke, t, Some(&mask));
                    }
                }
                ops::DrawOp::Text {
                    text,
                    x,
                    y,
                    size,
                    color,
                    align,
                } => {
                    let (x, y) = (area.left() + x, area.top() + y);
                    self.text_at(pm, text, *size, *color, x, y, *align, clip);
                }
                ops::DrawOp::Image {
                    width,
                    height,
                    rgba,
                    dest,
                } => {
                    if let (Some(img), Some(d)) = (rgba_pixmap(*width, *height, rgba), dest.to_skia()) {
                        let sx = d.width() / *width as f32;
                        let sy = d.height() / *height as f32;
                        let it = Transform::from_row(
                            sx,
                            0.0,
                            0.0,
                            sy,
                            d.left() + area.left(),
                            d.top() + area.top(),
                        );
                        let paint = PixmapPaint {
                            quality: tiny_skia::FilterQuality::Bilinear,
                            ..PixmapPaint::default()
                        };
                        pm.draw_pixmap(0, 0, img.as_ref(), &paint, it, Some(&mask));
                    }
                }
                ops::DrawOp::PushClip(r) => {
                    let r = ClipRect {
                        x0: r.x + area.left(),
                        y0: r.y + area.top(),
                        x1: r.x + r.w + area.left(),
                        y1: r.y + r.h + area.top(),
                    };
                    let next = clip.intersect(r);
                    stack.push(next);
                    mask = clip_mask(next);
                }
                ops::DrawOp::PopClip => {
                    if stack.len() > 1 {
                        stack.pop();
                        mask = clip_mask(*stack.last().unwrap());
                    }
                }
            }
        }
    }

    fn backdrop(&mut self, dir: &Path, rel: &Path) -> Option<&backdrop::Backdrop> {
        let path = dir.join(rel);
        self.backdrops
            .entry(path.clone())
            // Stamped before reading, so a write during the read is noticed later.
            .or_insert_with(|| (file_stamp(&path), backdrop::load(&path).map(|(b, _)| b).ok()))
            .1
            .as_ref()
    }

    fn image(&mut self, dir: &Path, rel: Option<&Path>) -> Option<&Pixmap> {
        let path = dir.join(rel?);
        self.images
            .entry(path.clone())
            .or_insert_with(|| (file_stamp(&path), Pixmap::load_png(&path).ok()))
            .1
            .as_ref()
    }
}

/// Separate from the renderer because plugins call `measure-text` while [`Renderer::render_with`]
/// has it borrowed.
pub struct TextMeasurer {
    fonts: FontSystem,
}

impl std::fmt::Debug for TextMeasurer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextMeasurer").finish_non_exhaustive()
    }
}

impl Default for TextMeasurer {
    fn default() -> Self {
        Self::new()
    }
}

impl TextMeasurer {
    pub fn new() -> Self {
        Self { fonts: strip_fonts() }
    }

    pub fn measure(&mut self, text: &str, px: f32) -> f32 {
        line_width(&shape(&mut self.fonts, text, px))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum WidgetContent {
    Missing,
    Error(String),
    Ops(Vec<ops::DrawOp>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ClipRect {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

impl ClipRect {
    fn intersect(self, o: Self) -> Self {
        Self {
            x0: self.x0.max(o.x0),
            y0: self.y0.max(o.y0),
            x1: self.x1.min(o.x1).max(self.x0.max(o.x0)),
            y1: self.y1.min(o.y1).max(self.y0.max(o.y0)),
        }
    }
}

impl From<Rect> for ClipRect {
    fn from(r: Rect) -> Self {
        Self {
            x0: r.left(),
            y0: r.top(),
            x1: r.right(),
            y1: r.bottom(),
        }
    }
}

fn clip_mask(c: ClipRect) -> tiny_skia::Mask {
    let mut mask = tiny_skia::Mask::new(WIDTH, HEIGHT).expect("non-zero size");
    if let Some(r) = Rect::from_ltrb(c.x0, c.y0, c.x1, c.y1) {
        mask.fill_path(
            &PathBuilder::from_rect(r),
            FillRule::Winding,
            false,
            Transform::identity(),
        );
    }
    mask
}

pub(crate) fn rgba_pixmap(w: u32, h: u32, rgba: &[u8]) -> Option<Pixmap> {
    if w == 0 || h == 0 || rgba.len() != (w * h * 4) as usize {
        return None;
    }
    let mut pm = Pixmap::new(w, h)?;
    for (dst, s) in pm.pixels_mut().iter_mut().zip(rgba.as_chunks::<4>().0) {
        *dst = tiny_skia::ColorU8::from_rgba(s[0], s[1], s[2], s[3]).premultiply();
    }
    Some(pm)
}

fn skia(c: Color) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8(c.0[0], c.0[1], c.0[2], c.0[3])
}

fn paint(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(skia(c));
    p.anti_alias = true;
    p
}

fn contrast(c: Color) -> Color {
    let [r, g, b, _] = c.0.map(f32::from);
    if 0.299 * r + 0.587 * g + 0.114 * b > 150.0 {
        Color::BLACK
    } else {
        Color::WHITE
    }
}

/// The strip's outermost pixels sit under the bezel, which cut off the end elements' outlines.
/// Drawing only: touches still map to the full slot.
pub const SIDE_INSET: f32 = 4.0;

fn element_mid(p: &Placement) -> f32 {
    let r = element_rect(p, 0.0);
    (r.left() + r.right()) / 2.0
}

fn element_rect(p: &Placement, inset_y: f32) -> Rect {
    let left = if p.x0 == 0 { SIDE_INSET } else { 0.0 };
    let right = if p.x1 >= WIDTH { SIDE_INSET } else { 0.0 };
    Rect::from_ltrb(
        p.x0 as f32 + 0.75 + left,
        inset_y,
        p.x1 as f32 - 0.75 - right,
        HEIGHT as f32 - inset_y - 2.0,
    )
    .unwrap()
}

fn rrect(r: Rect, radius: f32) -> tiny_skia::Path {
    let k = 0.552_284_8 * radius;
    let (l, t, rr, b) = (r.left(), r.top(), r.right(), r.bottom());
    let mut pb = PathBuilder::new();
    pb.move_to(l + radius, t);
    pb.line_to(rr - radius, t);
    pb.cubic_to(rr - radius + k, t, rr, t + radius - k, rr, t + radius);
    pb.line_to(rr, b - radius);
    pb.cubic_to(rr, b - radius + k, rr - radius + k, b, rr - radius, b);
    pb.line_to(l + radius, b);
    pb.cubic_to(l + radius - k, b, l, b - radius + k, l, b - radius);
    pb.line_to(l, t + radius);
    pb.cubic_to(l, t + radius - k, l + radius - k, t, l + radius, t);
    pb.close();
    pb.finish().unwrap()
}

fn fill_rrect(pm: &mut Pixmap, r: Rect, radius: f32, c: Color) {
    pm.fill_path(
        &rrect(r, radius),
        &paint(c),
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

fn stroke_rrect(pm: &mut Pixmap, r: Rect, radius: f32, c: Color, width: f32, dash: Option<[f32; 2]>) {
    let stroke = Stroke {
        width,
        dash: dash.and_then(|d| tiny_skia::StrokeDash::new(d.to_vec(), 0.0)),
        ..Stroke::default()
    };
    pm.stroke_path(&rrect(r, radius), &paint(c), &stroke, Transform::identity(), None);
}

fn fill_circle(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, c: Color) {
    if let Some(path) = PathBuilder::from_circle(cx, cy, r) {
        pm.fill_path(&path, &paint(c), FillRule::Winding, Transform::identity(), None);
    }
}

fn fade(c: Color, opacity: f32) -> Color {
    let [r, g, b, a] = c.0;
    Color([r, g, b, (f32::from(a) * opacity.clamp(0.0, 1.0)).round() as u8])
}

fn draw_cover(pm: &mut Pixmap, img: &Pixmap, r: Rect, opacity: f32) {
    let s = (r.width() / img.width() as f32).max(r.height() / img.height() as f32);
    let tx = r.left() + (r.width() - img.width() as f32 * s) / 2.0;
    let ty = r.top() + (r.height() - img.height() as f32 * s) / 2.0;
    let mut mask = tiny_skia::Mask::new(pm.width(), pm.height()).unwrap();
    mask.fill_path(
        &PathBuilder::from_rect(r),
        FillRule::Winding,
        true,
        Transform::identity(),
    );
    let paint = PixmapPaint {
        opacity: opacity.clamp(0.0, 1.0),
        ..PixmapPaint::default()
    };
    pm.draw_pixmap(
        0,
        0,
        img.as_ref(),
        &paint,
        Transform::from_row(s, 0.0, 0.0, s, tx, ty),
        Some(&mask),
    );
}

fn draw_icon(pm: &mut Pixmap, img: &Pixmap, cx: f32, cy: f32, size: f32, tint: Option<Color>) {
    let s = size / img.width().max(img.height()) as f32;
    let (w, h) = (
        (img.width() as f32 * s).round().max(1.0) as u32,
        (img.height() as f32 * s).round().max(1.0) as u32,
    );
    // Area average, then 1:1 on whole pixels, so thin strokes survive.
    let small;
    let (img, t) = if s < 1.0 {
        small = downscale(img, w, h);
        let (x, y) = ((cx - w as f32 / 2.0).round(), (cy - h as f32 / 2.0).round());
        (&small, Transform::from_translate(x, y))
    } else {
        let (fw, fh) = (img.width() as f32 * s, img.height() as f32 * s);
        (
            img,
            Transform::from_row(s, 0.0, 0.0, s, cx - fw / 2.0, cy - fh / 2.0),
        )
    };
    match tint {
        None => pm.draw_pixmap(0, 0, img.as_ref(), &PixmapPaint::default(), t, None),
        Some(c) => {
            let mut tinted = img.clone();
            for px in tinted.pixels_mut() {
                let a = px.alpha();
                let mul = |v: u8| ((u16::from(v) * u16::from(a) + 127) / 255) as u8;
                *px = tiny_skia::PremultipliedColorU8::from_rgba(mul(c.0[0]), mul(c.0[1]), mul(c.0[2]), a)
                    .unwrap();
            }
            pm.draw_pixmap(0, 0, tinted.as_ref(), &PixmapPaint::default(), t, None);
        }
    }
}

/// Averaging the channels directly is correct because they are premultiplied.
fn downscale(img: &Pixmap, w: u32, h: u32) -> Pixmap {
    let mut out = Pixmap::new(w, h).expect("non-zero size");
    let (sw, sh) = (img.width() as f32 / w as f32, img.height() as f32 / h as f32);
    let src = img.pixels();
    for y in 0..h {
        let (y0, y1) = (
            (y as f32 * sh) as u32,
            (((y + 1) as f32 * sh).ceil() as u32).min(img.height()),
        );
        for x in 0..w {
            let (x0, x1) = (
                (x as f32 * sw) as u32,
                (((x + 1) as f32 * sw).ceil() as u32).min(img.width()),
            );
            let mut acc = [0u32; 4];
            let mut n = 0u32;
            for sy in y0..y1.max(y0 + 1) {
                for sx in x0..x1.max(x0 + 1) {
                    let p = src[(sy * img.width() + sx) as usize];
                    acc[0] += u32::from(p.red());
                    acc[1] += u32::from(p.green());
                    acc[2] += u32::from(p.blue());
                    acc[3] += u32::from(p.alpha());
                    n += 1;
                }
            }
            let avg = |v: u32| ((v + n / 2) / n) as u8;
            let a = avg(acc[3]);
            if let Some(px) = tiny_skia::PremultipliedColorU8::from_rgba(
                avg(acc[0]).min(a),
                avg(acc[1]).min(a),
                avg(acc[2]).min(a),
                a,
            ) {
                out.pixels_mut()[(y * w + x) as usize] = px;
            }
        }
    }
    out
}

fn blend(pm: &mut Pixmap, x: i32, y: i32, rgb: [u8; 3], a: u8) {
    if x < 0 || y < 0 || x >= pm.width() as i32 || y >= pm.height() as i32 || a == 0 {
        return;
    }
    let i = y as usize * pm.width() as usize + x as usize;
    let dst = pm.pixels()[i];
    let a32 = u32::from(a);
    let over = |s: u8, d: u8| ((u32::from(s) * a32 + u32::from(d) * (255 - a32) + 127) / 255) as u8;
    let out_a = over(255, dst.alpha());
    let px = tiny_skia::PremultipliedColorU8::from_rgba(
        over(rgb[0], dst.red()).min(out_a),
        over(rgb[1], dst.green()).min(out_a),
        over(rgb[2], dst.blue()).min(out_a),
        out_a,
    );
    pm.pixels_mut()[i] = px.unwrap_or(dst);
}

#[cfg(test)]
mod font_tests {
    use super::*;

    #[test]
    fn strip_font_is_inter_medium() {
        let fonts = strip_fonts();
        let faces: Vec<_> = fonts.db().faces().collect();
        assert_eq!(faces.len(), 1);
        assert_eq!(faces[0].families[0].0, opennexus_theme::fonts::FAMILY);
        assert_eq!(faces[0].weight, cosmic_text::Weight::MEDIUM);
        let mut m = TextMeasurer::new();
        let w = m.measure("Play", 12.0);
        assert!(w > 15.0 && w < 40.0, "Inter shapes the text ({w} px)");
    }

    #[test]
    fn small_text_gets_tracking() {
        let mut m = TextMeasurer::new();
        // 4 glyphs × the 0.2 px token; text just above 10 px gets none.
        let tracked = m.measure("Mute", 10.0) - m.measure("Mute", 10.0 + 1e-3) * 10.0 / (10.0 + 1e-3);
        assert!(
            (tracked - 0.8).abs() < 0.05,
            "tracking adds ~0.8 px, got {tracked}"
        );
    }
}

#[cfg(test)]
mod icon_tests {
    use super::*;

    #[test]
    fn downscale_averages_thin_strokes_instead_of_dropping_them() {
        let mut img = Pixmap::new(64, 64).unwrap();
        for y in 0..64 {
            let xs = if y < 32 { 28..32 } else { 30..34 };
            for x in xs {
                img.pixels_mut()[y * 64 + x] =
                    tiny_skia::PremultipliedColorU8::from_rgba(255, 255, 255, 255).unwrap();
            }
        }
        let small = downscale(&img, 16, 16);
        let row = |y: usize| -> Vec<u8> { (0..16).map(|x| small.pixels()[y * 16 + x].alpha()).collect() };
        let top = row(4);
        assert_eq!(top[7], 255, "{top:?}");
        assert_eq!(top.iter().filter(|a| **a == 0).count(), 15, "{top:?}");
        // A stroke across two cells keeps its weight as two half-covered columns.
        let bottom = row(12);
        assert_eq!((bottom[7], bottom[8]), (128, 128), "{bottom:?}");
    }
}

#[cfg(test)]
mod style_tests {
    use super::*;

    #[test]
    fn style_comes_from_the_strip_tokens() {
        let s = Style::default();
        assert_eq!(s.screen_bg, Color::rgb(0x0c, 0x0c, 0x0e), "strip-bg");
        assert_eq!(s.button_fill, Color::rgb(0x1f, 0x20, 0x24), "strip-button");
        assert_eq!(s.button_pressed.0[3], 255, "the pressed fill is opaque");
        assert_eq!(
            s.button_outline, s.button_pressed,
            "no theme: grey outline as before"
        );
        assert_eq!(s.text, Color::WHITE, "no theme: white labels as before");
        assert_eq!(s.radius, 8.0);
    }
}
