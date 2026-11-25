use egui::{Color32, CornerRadius, Margin, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};
use opennexus_theme::Mode;
use opennexus_theme::egui_style::{self as es, text};

pub fn color_image(pm: &opennexus_icons::Pixmap) -> egui::ColorImage {
    egui::ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data())
}

/// White, to be tinted when drawing; rasterized at 2x for sharpness.
pub fn icon_texture(ctx: &egui::Context, id: &'static str, size: f32) -> Option<egui::TextureHandle> {
    let key = egui::Id::unique(("icon", id, size.to_bits()));
    ctx.data(|d| d.get_temp::<egui::TextureHandle>(key)).or_else(|| {
        let svg = crate::icons::svg(id)?;
        let pm = opennexus_icons::rasterize_pixmap(&svg, (size * 2.0) as u32).ok()?;
        let tex = ctx.load_texture(
            format!("icon-{id}"),
            color_image(&pm),
            egui::TextureOptions::LINEAR,
        );
        ctx.data_mut(|d| d.insert_temp(key, tex.clone()));
        Some(tex)
    })
}

pub fn pack_icon(ui: &mut Ui, id: &'static str, size: f32, tint: Color32) -> Response {
    match icon_texture(ui.ctx(), id, size) {
        Some(t) => ui.add(
            egui::Image::new(&t)
                .fit_to_exact_size(Vec2::splat(size))
                .tint(tint),
        ),
        None => ui.allocate_response(Vec2::splat(size), Sense::hover()),
    }
}

pub fn icon_button(ui: &Ui, id: &'static str, text: &str) -> egui::Button<'static> {
    let tint = ui.visuals().text_color();
    let img = icon_texture(ui.ctx(), id, 16.0).map(|t| {
        egui::Image::new(&t)
            .fit_to_exact_size(Vec2::splat(16.0))
            .tint(tint)
    });
    let text = (!text.is_empty()).then(|| egui::WidgetText::from(text.to_string()));
    egui::Button::opt_image_and_text(img, text)
}

pub fn primary_icon_button(ui: &Ui, id: &'static str, text: &str) -> egui::Button<'static> {
    let ink = col(ui, "tape-on-saffron");
    let img = icon_texture(ui.ctx(), id, 16.0).map(|t| {
        egui::Image::new(&t)
            .fit_to_exact_size(Vec2::splat(16.0))
            .tint(ink)
    });
    egui::Button::opt_image_and_text(img, Some(RichText::new(text.to_string()).color(ink).into()))
        .fill(primary_fill(ui))
        .corner_radius(es::radius("md"))
}

/// Fills a slider with a neutral ink instead of the accent, per DESIGN.md.
pub struct Neutral<W>(pub W);

impl<W: egui::Widget> egui::Widget for Neutral<W> {
    fn ui(self, ui: &mut Ui) -> Response {
        ui.scope(|ui| {
            ui.visuals_mut().selection.bg_fill = col(ui, "text-secondary");
            ui.add(self.0)
        })
        .inner
    }
}

pub fn overflow_icon(ui: &Ui) -> egui::Image<'static> {
    let tex = icon_texture(ui.ctx(), "dots", 16.0).map_or(egui::TextureId::default(), |t| t.id());
    egui::Image::from_texture((tex, Vec2::splat(16.0))).tint(col(ui, "text-secondary"))
}

/// For custom-painted controls. `selected` is for toggles and selectable items.
pub fn a11y(ui: &Ui, resp: &Response, role: egui::Role, label: &str, selected: Option<bool>) {
    a11y_info(resp, role, label, selected);
    if resp.has_focus() {
        ui.painter().rect_stroke(
            resp.rect.expand(2.0),
            es::radius("md"),
            Stroke::new(2.0, col(ui, "text-primary")),
            StrokeKind::Outside,
        );
    }
}

/// [`a11y`] for controls that draw their own focus ring.
pub fn a11y_info(resp: &Response, role: egui::Role, label: &str, selected: Option<bool>) {
    let label = label.to_string();
    resp.widget_info(|| match selected {
        Some(on) => egui::WidgetInfo::selected(role, true, on, &label),
        None => egui::WidgetInfo::labeled(role, true, &label),
    });
}

/// Dashed, unlike the solid selection outline, so "focused, nothing selected" never reads as
/// a selection.
pub fn strip_focus_ring(ui: &Ui, rect: egui::Rect) {
    dashed_rect(ui, rect.expand(3.0), col(ui, "strip-text-secondary"));
}

pub fn named(resp: Response, label: &str) -> Response {
    let label = label.to_string();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, resp.enabled(), &label));
    resp
}

pub const SWATCHES: [([u8; 3], &str); 7] = [
    ([0x5b, 0x7c, 0xff], "Blue"),
    ([0x30, 0xd1, 0x58], "Green"),
    ([0xff, 0x45, 0x3a], "Red"),
    ([0xff, 0xb3, 0x40], "Orange"),
    ([0xbf, 0x5a, 0xf2], "Purple"),
    ([0xf2, 0xf2, 0xf7], "White"),
    ([0x8e, 0x8e, 0x93], "Grey"),
];

/// `none` names a leading "no colour" choice. Returns a new choice; `Some(None)` is no colour.
pub fn colour_choice(ui: &mut Ui, current: Option<[u8; 3]>, none: Option<&str>) -> Option<Option<[u8; 3]>> {
    let mut out = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let dot = |ui: &mut Ui, fill: Color32, name: &str, on: bool| {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
            a11y(ui, &resp, egui::Role::RadioButton, name, Some(on));
            let p = ui.painter();
            p.circle_filled(rect.center(), 8.5, fill);
            // A hairline keeps light swatches visible on light surfaces.
            p.circle_stroke(rect.center(), 8.5, Stroke::new(1.0, col(ui, "separator")));
            if on {
                p.circle_stroke(rect.center(), 11.0, Stroke::new(2.0, col(ui, "text-primary")));
            }
            resp.on_hover_text(name).clicked()
        };
        if let Some(name) = none
            && dot(ui, col(ui, "strip-button"), name, current.is_none())
        {
            out = Some(None);
        }
        for (rgb, name) in SWATCHES {
            if dot(
                ui,
                Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                name,
                current == Some(rgb),
            ) {
                out = Some(Some(rgb));
            }
        }
        let custom = current.filter(|c| !SWATCHES.iter().any(|(s, _)| s == c));
        // Neutral while unused: a colour here would read as a second choice.
        let neutral = col(ui, "bg-control");
        let mut rgb = custom.unwrap_or([neutral.r(), neutral.g(), neutral.b()]);
        // Labelled on its own line: beside the swatches the square reads as one more swatch.
        ui.end_row();
        caption(ui, "Custom");
        ui.add_space(6.0);
        let resp = ui.color_edit_button_srgb(&mut rgb).on_hover_text("Custom colour");
        let resp = named(resp, "Custom colour");
        ui.painter().rect_stroke(
            resp.rect,
            es::radius("sm"),
            Stroke::new(1.0, col(ui, "separator")),
            StrokeKind::Inside,
        );
        if custom.is_some() {
            ui.painter().rect_stroke(
                resp.rect.expand(2.0),
                es::radius("sm"),
                Stroke::new(2.0, col(ui, "text-primary")),
                StrokeKind::Outside,
            );
        }
        if resp.changed() {
            out = Some(Some(rgb));
        }
    });
    out
}

/// egui's box is only a fill, so an unchecked one gets lost on light surfaces.
pub fn checkbox(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    ui.scope(|ui| {
        let edge = Stroke::new(1.0, col(ui, "text-tertiary"));
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.bg_stroke = edge;
        w.hovered.bg_stroke = edge;
        ui.checkbox(on, label)
    })
    .inner
}

pub fn shortcut(key: &str, shift: bool) -> String {
    if cfg!(target_os = "macos") {
        format!("{}⌘{key}", if shift { "⇧" } else { "" })
    } else {
        format!("Ctrl+{}{key}", if shift { "Shift+" } else { "" })
    }
}

pub fn col(ui: &Ui, name: &str) -> Color32 {
    es::c(
        if ui.visuals().dark_mode {
            Mode::Dark
        } else {
            Mode::Light
        },
        name,
    )
}

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(col(ui, "bg-surface"))
        .stroke(Stroke::new(1.0, col(ui, "separator")))
        .corner_radius(es::radius("lg"))
        .inner_margin(Margin::same(16))
        .show(ui, add)
        .inner
}

pub fn section(ui: &mut Ui, label: &str) {
    ui.add_space(4.0);
    ui.label(
        RichText::new(label)
            .text_style(text::caption())
            .strong()
            .color(col(ui, "text-secondary")),
    );
}

pub fn caption(ui: &mut Ui, s: impl Into<String>) -> Response {
    ui.label(
        RichText::new(s.into())
            .text_style(text::caption())
            .color(col(ui, "text-secondary")),
    )
}

pub fn page_title(ui: &mut Ui, title: &str, subtitle: &str, hue: &str) {
    ui.vertical(|ui| {
        Tape { hue, size: 20.0 }.show(ui, title);
        if !subtitle.is_empty() {
            ui.add_space(4.0);
            caption(ui, subtitle);
        }
    });
}

pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let size = Vec2::new(34.0, 20.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    a11y(ui, &resp, egui::Role::Switch, label, Some(*on));
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    // On light surfaces the control grey is too faint (about 1.3:1) to read as a control.
    let off_bg = if ui.visuals().dark_mode {
        col(ui, "bg-control-hover")
    } else {
        lerp_color(col(ui, "text-tertiary"), col(ui, "text-secondary"), 0.35)
    };
    let bg = lerp_color(off_bg, col(ui, "tape-saffron"), t);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(10), bg);
    let knob_x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, t);
    p.circle_filled(egui::pos2(knob_x, rect.center().y), 8.0, Color32::WHITE);
    resp
}

/// 0..1. A drag ends the press, since the dragged thing takes over.
pub fn press(ui: &Ui, resp: &Response) -> f32 {
    let down =
        resp.is_pointer_button_down_on() && !resp.dragged() && !egui::DragAndDrop::has_any_payload(ui.ctx());
    crate::motion::value(
        ui.ctx(),
        resp.id.with("press"),
        if down { 1.0 } else { 0.0 },
        crate::motion::Spring::Press,
    )
}

pub fn pressed_rect(ui: &Ui, rect: egui::Rect, t: f32) -> egui::Rect {
    if crate::motion::reduced(ui.ctx()) {
        return rect;
    }
    egui::Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.03 * t))
}

pub fn pressed_fill(ui: &Ui, fill: Color32, t: f32) -> Color32 {
    lerp_color(fill, col(ui, "text-primary"), 0.08 * t)
}

pub(crate) fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t) as u8;
    Color32::from_rgba_unmultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// Only logs a failure: the button has nowhere better to say so.
pub fn reveal_folder(dir: &std::path::Path) {
    if let Err(e) = std::fs::create_dir_all(dir).and_then(|()| opennexus_platform::open_folder(dir)) {
        log::warn!("open {}: {e}", dir.display());
    }
}

pub fn open_link(url: &str) {
    if let Err(e) = open::that_detached(url) {
        log::warn!("open {url}: {e}");
    }
}

pub fn dropped_files(ctx: &egui::Context) -> Vec<std::path::PathBuf> {
    ctx.input(|i| {
        i.raw
            .dropped_files
            .iter()
            .map(|f| f.path().to_path_buf())
            .filter(|p| !p.as_os_str().is_empty())
            .collect()
    })
}

/// `prominent` tints it even when nothing is dragged. `content` is told whether files hover.
pub fn drop_zone(ui: &mut Ui, height: f32, prominent: bool, content: impl FnOnce(&mut Ui, bool)) {
    let hovering = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
    let accent = col(ui, "accent");
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let fill = match (hovering, prominent) {
        (true, _) => Some(accent.gamma_multiply(0.18)),
        (false, true) => Some(accent.gamma_multiply(0.07)),
        (false, false) => None,
    };
    if let Some(f) = fill {
        ui.painter().rect_filled(rect, es::radius("md"), f);
    }
    let edge = if hovering || prominent {
        accent
    } else {
        col(ui, "text-tertiary")
    };
    dashed_rect(ui, rect.shrink(0.5), edge);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink(10.0))
            .layout(egui::Layout::top_down(egui::Align::Center)),
    );
    content(&mut child, hovering);
}

pub fn plural(n: impl Into<usize>, one: &str) -> String {
    let n = n.into();
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

pub fn human_size(bytes: u64) -> String {
    match bytes {
        b if b < 1024 => format!("{b} B"),
        b if b < 1024 * 1024 => format!("{} KB", b.div_ceil(1024)),
        b => format!("{:.1} MB", b as f64 / (1024.0 * 1024.0)),
    }
}

pub fn segmented_sized(
    ui: &mut Ui,
    width: f32,
    options: &[&str],
    selected: usize,
    enabled: &[bool],
) -> Option<usize> {
    ui.allocate_ui(Vec2::new(width, 28.0), |ui| {
        segmented(ui, options, selected, enabled)
    })
    .inner
}

/// Returns an option newly clicked. Options without an `enabled` entry are enabled.
pub fn segmented(ui: &mut Ui, options: &[&str], selected: usize, enabled: &[bool]) -> Option<usize> {
    let mut clicked = None;
    egui::Frame::new()
        .fill(col(ui, "bg-control"))
        .corner_radius(es::radius("md"))
        .inner_margin(Margin::same(2))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            // With egui's default padding a bold "System" outgrows a third of a 200 px control.
            ui.spacing_mut().button_padding.x = 4.0;
            // `horizontal` would follow a right-to-left parent, and `with_layout` fill its whole height.
            let row = Vec2::new(ui.available_width(), 24.0);
            ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let w = (ui.available_width() / options.len() as f32).max(24.0);
                for (i, o) in options.iter().enumerate() {
                    let on = i == selected;
                    let ok = enabled.get(i).copied().unwrap_or(true);
                    let mut label = RichText::new(*o);
                    label = if !ok {
                        label.color(col(ui, "text-tertiary"))
                    } else if on {
                        label.color(col(ui, "tape-on-saffron")).strong()
                    } else {
                        label.color(col(ui, "text-secondary"))
                    };
                    let fill = if on {
                        col(ui, "tape-saffron")
                    } else {
                        Color32::TRANSPARENT
                    };
                    let stroke = Stroke::NONE;
                    let b = egui::Button::new(label)
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(es::radius("sm"))
                        .min_size(Vec2::new(w, 24.0));
                    let r = ui.add_enabled(ok, b);
                    if r.clicked() && !on {
                        clicked = Some(i);
                    }
                }
            });
        });
    clicked
}

pub fn nav_item(ui: &mut Ui, icon: &'static str, hue: &str, label: &str, selected: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
    a11y(ui, &resp, egui::Role::Tab, label, Some(selected));
    let t = press(ui, &resp);
    let painter = ui.painter().clone();
    if !selected && (resp.hovered() || t > 0.0) {
        painter.rect_filled(rect, es::radius("md"), pressed_fill(ui, col(ui, "bg-control"), t));
    }
    // Saffron is too pale for an icon on the light sidebar.
    let tint = if hue == "tape-saffron" && !ui.visuals().dark_mode {
        lerp_color(col(ui, hue), Color32::BLACK, 0.35)
    } else {
        col(ui, hue)
    };
    if let Some(tex) = icon_texture(ui.ctx(), icon, 16.0) {
        let at = egui::Rect::from_center_size(rect.left_center() + Vec2::new(17.0, 0.0), Vec2::splat(16.0));
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        painter.image(tex.id(), at, uv, tint);
    }
    if selected {
        Tape { hue, size: 15.0 }.paint(ui, &painter, rect.left_center() + Vec2::new(32.0, 0.0), label);
        return resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    painter.text(
        rect.left_center() + Vec2::new(32.0, 0.0),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.0),
        col(ui, "text-primary"),
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, color);
}

/// `kind`: "warning", "info", "success" or "danger".
pub fn notice(ui: &mut Ui, kind: &str, add: impl FnOnce(&mut Ui)) {
    let (fill, fg) = match kind {
        "warning" => (col(ui, "warning-bg"), col(ui, "warning")),
        "info" => (col(ui, "accent").gamma_multiply(0.12), col(ui, "accent")),
        other => {
            let c = col(ui, other);
            (c.gamma_multiply(0.12), c)
        }
    };
    let icon = match kind {
        "success" => "circle-check",
        "info" => "info-circle",
        _ => "alert-triangle",
    };
    egui::Frame::new()
        .fill(fill)
        .corner_radius(es::radius("md"))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                pack_icon(ui, icon, 16.0, fg);
                ui.vertical(add);
            });
        });
}

pub fn primary(ui: &mut Ui, label: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(label).color(col(ui, "tape-on-saffron")))
            .fill(primary_fill(ui))
            .corner_radius(es::radius("md")),
    )
}

pub fn primary_fill(ui: &Ui) -> Color32 {
    col(ui, "tape-saffron")
}

/// Label tape (DESIGN.md) for names people give. Never drawn on the strip itself.
#[derive(Debug, Clone, Copy)]
pub struct Tape<'a> {
    pub hue: &'a str,
    pub size: f32,
}

impl Tape<'_> {
    fn ink(&self) -> &'static str {
        match self.hue {
            "tape-saffron" => "tape-on-saffron",
            "tape-neutral" => "tape-on-neutral",
            _ => "tape-on-hue",
        }
    }

    fn galley(&self, ui: &Ui, text: &str, ink: Color32) -> std::sync::Arc<egui::Galley> {
        let format = egui::TextFormat {
            font_id: egui::FontId::new(self.size, es::tape()),
            color: ink,
            extra_letter_spacing: (self.size * 0.1).round(),
            ..Default::default()
        };
        let job = egui::text::LayoutJob::single_section(text.to_uppercase(), format);
        ui.painter().layout_job(job)
    }

    fn padding(&self) -> Vec2 {
        Vec2::new((self.size * 0.6).round(), (self.size * 0.38).round())
    }

    pub fn size_of(&self, ui: &Ui, text: &str) -> Vec2 {
        self.galley(ui, text, Color32::WHITE).size() + self.padding() * 2.0
    }

    pub fn paint(&self, ui: &Ui, painter: &egui::Painter, left_center: egui::Pos2, text: &str) -> egui::Rect {
        let fill = col(ui, self.hue);
        let galley = self.galley(ui, text, col(ui, self.ink()));
        let rect = egui::Rect::from_min_size(
            left_center - Vec2::new(0.0, (galley.size().y + self.padding().y * 2.0) / 2.0),
            galley.size() + self.padding() * 2.0,
        );
        painter.rect_filled(rect, CornerRadius::same(3), fill);
        painter.galley(rect.min + self.padding(), galley, col(ui, self.ink()));
        rect
    }

    pub fn fit(&self, ui: &Ui, text: &str, max_w: f32) -> String {
        if self.size_of(ui, text).x <= max_w {
            return text.to_string();
        }
        let mut c: Vec<char> = text.chars().collect();
        while c.len() > 1 && self.size_of(ui, &format!("{}…", c.iter().collect::<String>())).x > max_w {
            c.pop();
        }
        format!("{}…", c.iter().collect::<String>())
    }

    pub fn show(&self, ui: &mut Ui, text: &str) -> Response {
        let size = self.size_of(ui, text);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
        let painter = ui.painter().clone();
        self.paint(ui, &painter, rect.left_center(), text);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
        resp
    }
}

pub fn row<R>(ui: &mut Ui, label: &str, sub: &str, control: impl FnOnce(&mut Ui) -> R) -> R {
    // Full width, so every row's control ends at the same right edge.
    let w = ui.available_width();
    ui.allocate_ui_with_layout(
        Vec2::new(w, 0.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_width(w);
            ui.vertical(|ui| {
                ui.label(label);
                if !sub.is_empty() {
                    caption(ui, sub);
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control)
                .inner
        },
    )
    .inner
}

/// Long `leading` text wraps short of `trailing` instead of running under it.
pub fn trailing_row<R>(ui: &mut Ui, trailing: impl FnOnce(&mut Ui), leading: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            trailing(ui);
            ui.add_space(12.0);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), leading)
                .inner
        })
        .inner
    })
    .inner
}

pub fn dashed_rect(ui: &Ui, rect: egui::Rect, color: Color32) {
    let pts = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
        rect.left_top(),
    ];
    for w in pts.windows(2) {
        ui.painter().extend(egui::Shape::dashed_line(
            &[w[0], w[1]],
            Stroke::new(1.0, color),
            4.0,
            3.0,
        ));
    }
}

/// Outside `rect`, so it never merges with the element's own outline.
pub fn selection_outline(ui: &Ui, rect: egui::Rect) {
    // Clear on the top and sides; flush at the bottom, where the strip's page dots sit.
    let r = egui::Rect::from_min_max(rect.min - Vec2::splat(2.0), rect.max + Vec2::new(2.0, 0.0));
    ui.painter().rect_stroke(
        r,
        es::radius("md"),
        Stroke::new(2.0, col(ui, "strip-text")),
        StrokeKind::Outside,
    );
}

pub fn outline(ui: &Ui, rect: egui::Rect, color: Color32) {
    ui.painter().rect_stroke(
        rect,
        es::radius("md"),
        Stroke::new(2.0, color),
        StrokeKind::Outside,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_helpers() {
        assert_eq!(plural(1u8, "slot"), "1 slot");
        assert_eq!(plural(3usize, "screen"), "3 screens");
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(240 * 1024), "240 KB");
        assert_eq!(human_size(3 * 1024 * 1024 / 2), "1.5 MB");
    }
}
