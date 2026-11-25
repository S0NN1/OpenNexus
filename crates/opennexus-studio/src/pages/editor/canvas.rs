use super::*;

#[derive(Debug, Clone)]
pub(super) struct DragPayload {
    pub(super) item: Item,
    pub(super) element: Element,
    pub(super) images: ImagesIn,
    pub(super) image: egui::TextureId,
    pub(super) uv: Rect,
    /// Where the pointer grabbed it, as a fraction of its size.
    pub(super) grab: Vec2,
    pub(super) source: Rect,
}

impl DragPayload {
    pub(super) fn start(self, ctx: &egui::Context) {
        motion::set(ctx, lift_id(), 1.0, 0.0);
        egui::DragAndDrop::set_payload(ctx, self);
    }
}

fn lift_id() -> egui::Id {
    egui::Id::unique("drag-ghost-lift")
}
fn landing_id() -> egui::Id {
    egui::Id::unique("drag-landing")
}
fn scale_id() -> egui::Id {
    egui::Id::unique("strip-canvas-scale")
}

fn ghost_rect(ctx: &egui::Context, p: &DragPayload, pos: egui::Pos2) -> Rect {
    let scale = ctx.data(|d| d.get_temp::<f32>(scale_id())).unwrap_or(1.0);
    let lift_to = if motion::reduced(ctx) { 1.0 } else { 1.04 };
    let lift = motion::value(ctx, lift_id(), lift_to, motion::Spring::Press);
    let size = vec2(crate::preview::tile_width(p.element.size), STRIP_H as f32) * scale * lift;
    Rect::from_min_size(pos - p.grab * size, size)
}

#[derive(Debug, Clone)]
struct Landing {
    image: egui::TextureId,
    uv: Rect,
    to: Rect,
    /// Strip area painted over until the ghost arrives: the strip already shows the element there.
    cover: Option<Rect>,
    /// Frame it started on. The strip texture only shows a drop from the next frame, so the
    /// flight is drawn from then on.
    frame: u64,
}

fn start_landing(ctx: &egui::Context, from: Rect, landing: Landing) {
    if motion::reduced(ctx) {
        return;
    }
    let velocity = ctx.input(|i| i.pointer.velocity());
    motion::set_rect(ctx, landing_id(), from, velocity);
    ctx.data_mut(|d| d.insert_temp(landing_id(), landing));
}

pub(super) fn drag_ghost(ui: &Ui) {
    let ctx = ui.ctx();
    let frame = ctx.cumulative_frame_nr();
    let painter = |order| ctx.layer_painter(egui::LayerId::new(order, egui::Id::unique("drag-ghost")));
    let shadow = ui.style().visuals.popup_shadow;
    let radius = es::radius("md");

    let landing = ctx.data(|d| d.get_temp::<Landing>(landing_id()));
    let landed_now = landing.as_ref().is_some_and(|l| l.frame == frame);
    if let Some(l) = landing.filter(|l| l.frame != frame) {
        let r = motion::rect(ctx, landing_id(), l.to, motion::Spring::Momentum);
        if let Some(c) = l.cover {
            painter(egui::Order::Foreground).rect_filled(c, 0.0, col(ui, "strip-bg"));
        }
        let p = painter(egui::Order::Tooltip);
        p.add(shadow.as_shape(r, radius));
        p.image(l.image, r, l.uv, Color32::WHITE);
        if motion::rect_settled(ctx, landing_id(), l.to) {
            ctx.data_mut(|d| d.remove::<Landing>(landing_id()));
        }
    }

    let (Some(p), Some(pos)) = (
        egui::DragAndDrop::payload::<DragPayload>(ctx),
        ctx.pointer_hover_pos(),
    ) else {
        return;
    };
    let r = ghost_rect(ctx, &p, pos);
    let gp = painter(egui::Order::Tooltip);
    gp.add(shadow.as_shape(r, radius));
    gp.image(p.image, r, p.uv, Color32::WHITE.gamma_multiply(0.92));
    gp.rect_stroke(
        r,
        radius,
        Stroke::new(1.5, col(ui, "accent")),
        egui::StrokeKind::Outside,
    );
    if ctx.input(|i| i.pointer.any_released()) && !landed_now {
        let cover = matches!(p.item, Item::Move { .. }).then_some(p.source);
        start_landing(
            ctx,
            r,
            Landing {
                image: p.image,
                uv: p.uv,
                to: p.source,
                cover,
                frame: frame.wrapping_sub(1),
            },
        );
    }
}

#[derive(Clone)]
struct Slide {
    old: egui::TextureHandle,
    dir: f32,
    t0: f64,
}

fn slide_id() -> egui::Id {
    egui::Id::unique("strip-slide")
}

/// Draws the strip, sliding or crossfading after a screen change. Returns how settled the
/// slide is (1 = at rest), to fade overlays.
fn draw_strip(
    ui: &Ui,
    strip: Rect,
    tex: egui::TextureId,
    outgoing: Option<(usize, usize, egui::TextureHandle)>,
) -> f32 {
    let ctx = ui.ctx();
    let now = ctx.input(|i| i.time);
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    if let Some((from, to, old)) = outgoing {
        let dir = if to > from { 1.0 } else { -1.0 };
        // Continue from the current offset and speed: the screen that was coming in is now leaving.
        let (x, v) = motion::current(ctx, slide_id()).unwrap_or((0.0, 0.0));
        motion::set(ctx, slide_id(), x + dir, v);
        ctx.data_mut(|d| d.insert_temp(slide_id(), Slide { old, dir, t0: now }));
    }
    let painter = ui.painter().with_clip_rect(strip);
    let Some(slide) = ctx.data(|d| d.get_temp::<Slide>(slide_id())) else {
        painter.image(tex, strip, full, Color32::WHITE);
        return 1.0;
    };
    if motion::reduced(ctx) {
        let fade_ms = opennexus_theme::Tokens::get().motion("reduced-crossfade");
        let t = ((now - slide.t0) as f32 * 1000.0 / fade_ms).clamp(0.0, 1.0);
        painter.image(tex, strip, full, Color32::WHITE);
        painter.image(
            slide.old.id(),
            strip,
            full,
            Color32::WHITE.gamma_multiply(1.0 - t),
        );
        if t < 1.0 {
            ctx.request_repaint();
        } else {
            ctx.data_mut(|d| d.remove::<Slide>(slide_id()));
        }
        return t;
    }
    let off = motion::value(ctx, slide_id(), 0.0, motion::Spring::Page);
    let w = strip.width();
    painter.image(tex, strip.translate(vec2(off * w, 0.0)), full, Color32::WHITE);
    painter.image(
        slide.old.id(),
        strip.translate(vec2((off - slide.dir) * w, 0.0)),
        full,
        Color32::WHITE,
    );
    if off == 0.0 {
        ctx.data_mut(|d| d.remove::<Slide>(slide_id()));
    }
    1.0 - off.abs().min(1.0)
}

struct Canvas {
    strip: Rect,
    scale: f32,
    placements: Vec<opennexus_core::layout::Placement>,
    tex: egui::TextureId,
}

impl Canvas {
    fn to_screen(&self, x: f32) -> f32 {
        self.strip.left() + x * self.scale
    }

    fn column_at(&self, pos: egui::Pos2) -> u32 {
        ((pos.x - self.strip.left()) / self.scale).max(0.0) as u32
    }

    fn slot_under(&self, pos: egui::Pos2) -> u8 {
        slot_at(self.column_at(pos))
    }

    fn hit(&self, pos: egui::Pos2) -> Option<&opennexus_core::layout::Placement> {
        opennexus_core::layout::hit(&self.placements, self.column_at(pos))
    }

    fn occupied(&self, s: u8) -> bool {
        self.placements
            .iter()
            .any(|p| (p.slot..p.slot + p.slots).contains(&s))
    }

    fn slot_rect(&self, s: u8, n: u8) -> Rect {
        let inset = opennexus_render::SIDE_INSET;
        let left = if s == 0 { inset } else { 0.0 };
        let right = if s + n >= 6 { inset } else { 0.0 };
        let x0 = self.to_screen(slot_x(s) as f32 + left);
        let w = (span_width(n) as f32 - left - right) * self.scale;
        Rect::from_min_size(
            pos2(x0, self.strip.top() + 3.0 * self.scale),
            vec2(w, (STRIP_H as f32 - 8.0) * self.scale),
        )
    }

    fn element_rect(&self, s: u8, n: u8) -> Rect {
        Rect::from_min_size(
            pos2(self.to_screen(slot_x(s) as f32), self.strip.top()),
            vec2(span_width(n) as f32 * self.scale, STRIP_H as f32 * self.scale),
        )
    }
}

fn element_uv(s: u8, n: u8) -> Rect {
    let x0 = slot_x(s) as f32 / STRIP_W as f32;
    let x1 = (slot_x(s) + span_width(n)) as f32 / STRIP_W as f32;
    Rect::from_min_max(pos2(x0, 0.0), pos2(x1, 1.0))
}

pub(super) fn strip_canvas(
    ui: &mut Ui,
    doc: &mut Doc,
    tex: egui::TextureId,
    outgoing: Option<(usize, usize, egui::TextureHandle)>,
) {
    let scale = strip_scale(ui.available_width() - 32.0, ui.ctx().pixels_per_point());
    let size = vec2(STRIP_W as f32, STRIP_H as f32) * scale;
    let bezel = Vec2::splat(10.0);
    let (outer, _) = ui.allocate_exact_size(size + bezel * 2.0 + vec2(0.0, 22.0), Sense::hover());
    let frame = Rect::from_min_size(outer.min, size + bezel * 2.0);
    // On whole screen pixels, so each strip pixel covers the same number of them.
    let origin = egui::emath::GuiRounding::round_to_pixels(frame.min + bezel, ui.ctx().pixels_per_point());
    let strip = Rect::from_min_size(origin, size);
    ui.ctx().data_mut(|d| d.insert_temp(scale_id(), scale));
    ui.painter()
        .rect_filled(frame, es::radius("lg"), col(ui, "strip-bg"));
    let settled = draw_strip(ui, strip, tex, outgoing);
    let canvas = Canvas {
        strip,
        scale,
        placements: doc.placements(),
        tex,
    };

    slot_marks(ui, &canvas, settled, strip.bottom() + bezel.y + 11.0);
    let selection_id = ui.scope_id().with("selection");
    selection_outline(ui, doc, &canvas, selection_id);
    dim_lifted_element(ui, &canvas);

    let resp = ui.interact(strip, ui.scope_id().with("strip"), Sense::click_and_drag());
    slot_stops(ui, doc, &canvas);
    press_feedback(ui, &resp, &canvas);
    start_drag(ui, doc, &resp, &canvas);
    drop_on_strip(ui, doc, &resp, &canvas, selection_id);
    select_on_click(ui, doc, &resp, &canvas);
    hover_actions(ui, doc, resp, &canvas);
}

fn slot_marks(ui: &Ui, canvas: &Canvas, settled: f32, numbers_y: f32) {
    for s in 0..6u8 {
        if !canvas.occupied(s) {
            let r = canvas.slot_rect(s, 1).shrink(1.0);
            let mark = col(ui, "text-tertiary").gamma_multiply(settled);
            ui::dashed_rect(ui, r, mark);
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                "+",
                egui::FontId::proportional(16.0),
                mark,
            );
        }
        let c = pos2(canvas.slot_rect(s, 1).center().x, numbers_y);
        ui.painter().text(
            c,
            egui::Align2::CENTER_CENTER,
            format!("{:02}", s + 1),
            egui::FontId::proportional(11.0),
            // Not text-tertiary: about 3.3:1 on the light canvas, too faint for text this small.
            col(ui, "text-secondary"),
        );
    }
}

fn selection_outline(ui: &Ui, doc: &Doc, canvas: &Canvas, selection_id: egui::Id) {
    let selected = match doc.selected {
        Selection::Element(i) => canvas
            .placements
            .iter()
            .find(|p| p.index == i)
            .map(|p| canvas.slot_rect(p.slot, p.slots)),
        Selection::Empty(s) => Some(canvas.slot_rect(s, 1)),
        Selection::None => None,
    };
    // Hidden until the ghost lands: its cover over the slot would hide the outline's bottom edge.
    let dragging = egui::DragAndDrop::has_any_payload(ui.ctx())
        || ui.ctx().data(|d| d.get_temp::<Landing>(landing_id())).is_some();
    let Some(r) = selected.filter(|_| !dragging) else {
        return;
    };
    let r = motion::rect(ui.ctx(), selection_id, r, motion::Spring::Default);
    ui::selection_outline(ui, r);
    let frame = ui.ctx().cumulative_frame_nr();
    if let Some((at, i)) = ui.ctx().data(|d| d.get_temp::<(u64, usize)>(replacing_id()))
        && at + 1 >= frame
        && doc.selected == Selection::Element(i)
    {
        ui::outline(ui, r.expand(2.0), col(ui, "accent"));
    }
}

fn dim_lifted_element(ui: &Ui, canvas: &Canvas) {
    if let Some(p) = egui::DragAndDrop::payload::<DragPayload>(ui.ctx())
        && let Item::Move { index, .. } = p.item
        && let Some(pl) = canvas.placements.iter().find(|pl| pl.index == index)
    {
        ui.painter().rect_filled(
            canvas.element_rect(pl.slot, pl.slots),
            0.0,
            col(ui, "strip-bg").gamma_multiply(0.75),
        );
    }
}

/// Named stops for Tab and screen readers. They sense focus only, so clicks and drags still
/// reach the strip.
fn slot_stops(ui: &mut Ui, doc: &mut Doc, canvas: &Canvas) {
    let moved_by_keys = ui
        .ctx()
        .data_mut(|d| d.remove_temp::<bool>(keys_moved_id()))
        .unwrap_or(false);
    for s in 0..6u8 {
        let Some((sel, n, label)) = slot_description(doc, canvas, s) else {
            continue;
        };
        let stop = slot_stop(ui, canvas.slot_rect(s, n), s);
        let cmd = if cfg!(target_os = "macos") {
            "Command"
        } else {
            "Control"
        };
        let label = format!(
            "{label}. Arrows select, {cmd} plus arrows move, Shift plus arrows resize, {cmd} plus D duplicates, Delete removes."
        );
        ui::a11y_info(&stop, egui::Role::Button, &label, Some(doc.selected == sel));
        if stop.has_focus() && doc.selected != sel {
            ui::strip_focus_ring(ui, stop.rect);
        }
        if stop.gained_focus() {
            doc.selected = sel;
        }
        if moved_by_keys && doc.selected == sel {
            // Focused so that a screen reader reads the new selection.
            stop.request_focus();
        }
    }
}

/// `None` for a slot inside an element that starts further left: that element's stop covers it.
fn slot_description(doc: &Doc, canvas: &Canvas, s: u8) -> Option<(Selection, u8, String)> {
    let at = canvas
        .placements
        .iter()
        .find(|p| (p.slot..p.slot + p.slots).contains(&s));
    match at {
        Some(p) if p.slot != s => None,
        Some(p) => {
            let el = &doc.screen().elements[p.index];
            let kind = if matches!(el.kind, ElementKind::Widget { .. }) {
                "widget"
            } else {
                "button"
            };
            let label = format!(
                "Slot {}: {}, {kind}, {} wide{}",
                s + 1,
                crate::model::element_title(el),
                ui::plural(p.slots, "slot"),
                actions_line(el).map(|a| format!(". {a}")).unwrap_or_default()
            );
            Some((Selection::Element(p.index), p.slots, label))
        }
        None => Some((Selection::Empty(s), 1, format!("Slot {}: empty", s + 1))),
    }
}

fn press_feedback(ui: &Ui, resp: &egui::Response, canvas: &Canvas) {
    let press_id = ui.scope_id().with("strip-press");
    let down =
        resp.is_pointer_button_down_on() && !resp.dragged() && !egui::DragAndDrop::has_any_payload(ui.ctx());
    if down && let Some(pos) = resp.interact_pointer_pos() {
        match canvas.hit(pos) {
            Some(p) => ui.ctx().data_mut(|d| {
                d.insert_temp(press_id, (p.slot, p.slots));
            }),
            None => ui.ctx().data_mut(|d| {
                d.remove::<(u8, u8)>(press_id);
            }),
        }
    }
    let t = motion::value(
        ui.ctx(),
        press_id.with("t"),
        if down { 1.0 } else { 0.0 },
        motion::Spring::Press,
    );
    if t > 0.0
        && let Some((s, n)) = ui.ctx().data(|d| d.get_temp::<(u8, u8)>(press_id))
    {
        let r = canvas.element_rect(s, n);
        ui.painter().rect_filled(r, 0.0, col(ui, "strip-bg"));
        let shade = (255.0 * (1.0 - 0.18 * t)) as u8;
        ui.painter().image(
            canvas.tex,
            ui::pressed_rect(ui, r, t),
            element_uv(s, n),
            Color32::from_gray(shade),
        );
    }
}

fn start_drag(ui: &Ui, doc: &mut Doc, resp: &egui::Response, canvas: &Canvas) {
    if !resp.drag_started() {
        return;
    }
    let Some(pos) = resp.interact_pointer_pos() else {
        return;
    };
    let Some(p) = canvas.hit(pos) else {
        return;
    };
    let el = &doc.screen().elements[p.index];
    let source = canvas.element_rect(p.slot, p.slots);
    DragPayload {
        item: Item::Move {
            index: p.index,
            grab: canvas.slot_under(pos).saturating_sub(p.slot),
        },
        element: el.clone(),
        images: ImagesIn::Profile,
        image: canvas.tex,
        uv: element_uv(p.slot, p.slots),
        grab: (pos - source.min) / source.size(),
        source,
    }
    .start(ui.ctx());
    doc.selected = Selection::Element(p.index);
}

fn drop_on_strip(ui: &Ui, doc: &mut Doc, resp: &egui::Response, canvas: &Canvas, selection_id: egui::Id) {
    let (Some(payload), Some(pos)) = (
        resp.dnd_hover_payload::<DragPayload>(),
        ui.ctx().pointer_hover_pos(),
    ) else {
        return;
    };
    let plan = placement::plan(&canvas.placements, payload.item, canvas.slot_under(pos));
    match plan {
        Some(d) => {
            let (s, n) = d.target();
            let r = motion::rect(
                ui.ctx(),
                ui.scope_id().with("drop-target"),
                canvas.slot_rect(s, n),
                motion::Spring::Default,
            );
            let accent = col(ui, "accent");
            ui.painter()
                .rect_filled(r, es::radius("md"), accent.gamma_multiply(0.25));
            ui::dashed_rect(ui, r, accent);
        }
        None => ui::outline(ui, canvas.slot_rect(canvas.slot_under(pos), 1), col(ui, "danger")),
    }
    let Some(payload) = resp.dnd_release_payload::<DragPayload>() else {
        return;
    };
    motion::forget_rect(ui.ctx(), selection_id);
    let Some(d) = plan else {
        return;
    };
    let (s, n) = d.target();
    let to = canvas.element_rect(s, n);
    start_landing(
        ui.ctx(),
        ghost_rect(ui.ctx(), &payload, pos),
        Landing {
            image: canvas.tex,
            uv: element_uv(s, n),
            to,
            cover: Some(to),
            frame: ui.ctx().cumulative_frame_nr(),
        },
    );
    apply_strip_drop(doc, d, &payload.element, payload.images);
}

pub(super) fn apply_strip_drop(doc: &mut Doc, d: Drop, element: &Element, images: ImagesIn) {
    let mut el = element.clone();
    if matches!(d, Drop::Place { .. } | Drop::Replace { .. }) && !doc.bring_images(&mut el, images) {
        return;
    }
    match d {
        Drop::Place { slot, size } => {
            el.size = size;
            add_element(doc, slot, el);
        }
        Drop::Replace { slot, size } => {
            let old = doc
                .placements()
                .into_iter()
                .find(|p| p.slot == slot)
                .map(|p| crate::model::element_title(&doc.screen().elements[p.index]));
            replace_element(doc, slot, size, el);
            if let Some(old) = old {
                doc.notify(format!("Replaced {old}"));
            }
        }
        d => doc.apply_drop(d),
    }
}

/// Also focuses the slot's stop: the strip's keys only work while one has focus.
fn select_on_click(ui: &Ui, doc: &mut Doc, resp: &egui::Response, canvas: &Canvas) {
    if !resp.clicked() {
        return;
    }
    let Some(pos) = resp.interact_pointer_pos() else {
        return;
    };
    let (sel, stop) = match canvas.hit(pos) {
        Some(p) => (Selection::Element(p.index), Some(p.slot)),
        None => {
            let s = canvas.slot_under(pos);
            if canvas.occupied(s) {
                (Selection::None, None)
            } else {
                (Selection::Empty(s), Some(s))
            }
        }
    };
    doc.selected = sel;
    if let Some(s) = stop {
        ui.memory_mut(|m| m.request_focus(slot_stop_id(s)));
    }
}

fn hover_actions(ui: &Ui, doc: &Doc, resp: egui::Response, canvas: &Canvas) {
    let line = resp
        .hover_pos()
        .and_then(|pos| canvas.hit(pos))
        .and_then(|p| actions_line(&doc.screen().elements[p.index]));
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if let Some(a) = line
        && !egui::DragAndDrop::has_any_payload(ui.ctx())
    {
        resp.on_hover_text(a);
    }
}

/// Points per strip pixel, for a canvas `width` points wide at `ppp` screen pixels per point.
/// Prefers whole screen pixels per strip pixel, which keep text and icons sharp.
fn strip_scale(width: f32, ppp: f32) -> f32 {
    let fit = (width / STRIP_W as f32).clamp(0.6, 1.25);
    let fits =
        |pixels: f32| pixels >= 1.0 && pixels / ppp <= 1.25 * 1.1 && pixels / ppp * STRIP_W as f32 <= width;
    let pixels = fit * ppp;
    [pixels.round(), pixels.floor()]
        .into_iter()
        .find(|&p| fits(p))
        .map_or(fit, |p| p / ppp)
}

/// While focused, the arrows and Esc are the strip's own keys: egui would otherwise move
/// focus to a neighbour or drop it on Esc.
pub(super) fn slot_stop(ui: &mut Ui, rect: Rect, s: u8) -> egui::Response {
    let stop = ui.interact(rect, slot_stop_id(s), Sense::focusable_noninteractive());
    if stop.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                stop.id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: false,
                    escape: true,
                    tab: false,
                },
            )
        });
    }
    stop
}

/// Holds `(frame, element)`, written by the library every frame while "Replace with…" is picking.
pub(super) fn replacing_id() -> egui::Id {
    egui::Id::unique("strip-replacing")
}

pub(super) fn slot_stop_id(s: u8) -> egui::Id {
    egui::Id::unique(("strip-slot-stop", s))
}

pub(super) fn keys_moved_id() -> egui::Id {
    egui::Id::unique("strip-selection-moved-by-keys")
}

fn actions_line(el: &Element) -> Option<String> {
    let tap = el
        .on_tap
        .as_ref()
        .map(|a| format!("Tap: {}", crate::actions::summary(a)));
    let hold = el
        .on_hold
        .as_ref()
        .map(|a| format!("Hold: {}", crate::actions::summary(a)));
    match (tap, hold) {
        (None, None) => None,
        (t, h) => Some([t, h].into_iter().flatten().collect::<Vec<_>>().join(" · ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_scale_snaps_to_whole_pixels() {
        let pixels = |width: f32, ppp: f32| strip_scale(width, ppp) * ppp;
        assert_eq!(pixels(650.0, 1.0), 1.0);
        assert_eq!(pixels(900.0, 1.5), 2.0);
        assert_eq!(pixels(800.0, 1.5), 1.0);
        assert!((strip_scale(500.0, 1.0) - 500.0 / STRIP_W as f32).abs() < 1e-4);
        for (w, ppp) in [(650.0, 1.0), (800.0, 1.25), (900.0, 1.5), (1300.0, 2.0)] {
            assert!(strip_scale(w, ppp) * STRIP_W as f32 <= w, "{w} @ {ppp}");
        }
    }
}
