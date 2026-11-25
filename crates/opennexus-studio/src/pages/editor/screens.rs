use super::*;

pub(super) fn screens_row(
    ui: &mut Ui,
    doc: &mut Doc,
    st: &mut EditorState,
    preview: &mut crate::preview::Preview,
) {
    ui.label(RichText::new("Screens").text_style(text::headline()).strong());
    ui.add_space(6.0);
    let n = doc.profile().screens.len();
    let mut action: Option<(usize, &'static str)> = None;
    let mut cards: Vec<Rect> = Vec::with_capacity(n);
    let mut dropped = false;
    ui.horizontal_wrapped(|ui| {
        for i in 0..n {
            let selected = i == doc.screen;
            let thumb = preview
                .thumbnail(ui.ctx(), doc.profile, doc.profile(), i, doc.version)
                .id();
            let (rect, resp) = ui.allocate_exact_size(vec2(176.0, 64.0), Sense::click_and_drag());
            cards.push(rect);
            ui::a11y(
                ui,
                &resp,
                egui::Role::Tab,
                &format!("Screen {}: {}", i + 1, doc.profile().screens[i].name),
                Some(selected),
            );
            let t = ui::press(ui, &resp);
            let rect = ui::pressed_rect(ui, rect, t);
            if resp.drag_started() && n > 1 {
                st.screen_drag = Some(i);
            }
            dropped |= resp.drag_stopped();
            let dragging = st.screen_drag == Some(i);
            if dragging {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            let mut ui_painter = ui.painter().clone();
            if dragging {
                ui_painter.multiply_opacity(0.4);
            }
            ui_painter.rect_filled(
                rect,
                es::radius("md"),
                ui::pressed_fill(ui, col(ui, "bg-surface"), t),
            );
            let stroke = if selected {
                Stroke::new(2.0, col(ui, "text-primary"))
            } else {
                Stroke::new(1.0, col(ui, "separator"))
            };
            ui_painter.rect_stroke(rect, es::radius("md"), stroke, egui::StrokeKind::Inside);
            let img = Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(160.0, 12.0));
            ui_painter.image(
                thumb,
                img,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            if st.rename.as_ref().is_some_and(|(r, _)| *r == i) {
                let (_, name) = st.rename.as_mut().unwrap();
                // A child UI takes no space in the row; otherwise the row grows and the next cards jump down.
                let at = Rect::from_min_size(rect.min + vec2(8.0, 31.0), vec2(rect.width() - 16.0, 26.0));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at));
                let edit = child.add(
                    egui::TextEdit::singleline(name)
                        .font(egui::FontId::proportional(13.0))
                        .margin(egui::Margin::symmetric(6, 4))
                        .desired_width(at.width() - 12.0),
                );
                edit.request_focus();
                if edit.lost_focus() {
                    let (idx, name) = st.rename.take().unwrap();
                    doc.rename_screen(idx, &name);
                }
            } else {
                let tape = ui::Tape {
                    hue: if selected { "tape-saffron" } else { "tape-neutral" },
                    size: 13.0,
                };
                let label = format!("{:02} {}", i + 1, doc.profile().screens[i].name);
                let label = tape.fit(ui, &label, rect.width() - 50.0);
                tape.paint(ui, &ui_painter, rect.min + vec2(9.0, 46.0), &label);
            }
            if resp.double_clicked() {
                st.rename = Some((i, doc.profile().screens[i].name.clone()));
            } else if resp.clicked() {
                doc.select_screen(i);
            }
            let hovered = resp.hovered();
            let resp = resp.on_hover_text("Drag to reorder");
            resp.context_menu(|ui| screen_menu(ui, i, n, &mut action));
            if (selected || hovered) && st.rename.as_ref().is_none_or(|(r, _)| *r != i) {
                const GAP: u8 = 6;
                let size = ui.spacing().interact_size;
                let at = Rect::from_min_size(rect.right_bottom() - size - Vec2::splat(f32::from(GAP)), size);
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at));
                child.spacing_mut().button_padding = vec2(4.0, 2.0);
                let r = egui::CornerRadius::same(es::radius("md").nw.saturating_sub(GAP));
                let w = &mut child.visuals_mut().widgets;
                for state in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
                    state.corner_radius = r;
                }
                let menu = child
                    .menu_image_button(ui::overflow_icon(&child), |ui| screen_menu(ui, i, n, &mut action));
                ui::named(
                    menu.response,
                    &format!("Actions for screen {}", doc.profile().screens[i].name),
                );
            }
        }
        let (rect, resp) = ui.allocate_exact_size(vec2(104.0, 64.0), Sense::click());
        ui::a11y(ui, &resp, egui::Role::Button, "New screen", None);
        let t = ui::press(ui, &resp);
        let rect = ui::pressed_rect(ui, rect, t);
        if t > 0.0 {
            ui.painter().rect_filled(
                rect,
                es::radius("md"),
                ui::pressed_fill(ui, Color32::TRANSPARENT, t),
            );
        }
        ui::dashed_rect(ui, rect.shrink(1.0), col(ui, "separator"));
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "+  New screen",
            egui::FontId::proportional(13.0),
            col(ui, "text-secondary"),
        );
        if resp.clicked() {
            action = Some((n, "new"));
        }
    });

    if let Some(from) = st.screen_drag {
        let to = ui.ctx().pointer_interact_pos().map(|p| insert_index(&cards, p));
        if let Some(to) = to {
            let bar_x = cards
                .get(to)
                .map_or(cards[n - 1].right() + 4.0, |r| r.left() - 4.0);
            let row = cards.get(to).unwrap_or(&cards[n - 1]);
            ui.painter().line_segment(
                [pos2(bar_x, row.top()), pos2(bar_x, row.bottom())],
                Stroke::new(3.0, col(ui, "accent")),
            );
        }
        if dropped || !ui.ctx().input(|i| i.pointer.any_down()) {
            st.screen_drag = None;
            if let Some(to) = to
                && let Some(at) = moved_to(from, to)
            {
                doc.edit(|p| {
                    let screen = p.screens.remove(from);
                    p.screens.insert(at, screen);
                });
                doc.select_screen(at);
            }
        }
    }

    if let Some((i, key)) = action {
        match key {
            "rename" => st.rename = Some((i, doc.profile().screens[i].name.clone())),
            "dup" => {
                let mut copy = doc.profile().screens[i].clone();
                copy.name = unique_name(doc, &format!("{} copy", copy.name));
                doc.edit(|p| p.screens.insert(i + 1, copy));
                doc.select_screen(i + 1);
            }
            "left" => {
                doc.edit(|p| p.screens.swap(i, i - 1));
                doc.select_screen(i - 1);
            }
            "right" => {
                doc.edit(|p| p.screens.swap(i, i + 1));
                doc.select_screen(i + 1);
            }
            "delete" => doc.delete_screen(i),
            "new" => {
                let name = unique_name(doc, "Screen");
                doc.edit(|p| {
                    p.screens.push(Screen {
                        name,
                        background: Background::default(),
                        button_opacity: None,
                        elements: Vec::new(),
                    })
                });
                doc.select_screen(i);
            }
            _ => {}
        }
    }
}

fn screen_menu(ui: &mut Ui, i: usize, n: usize, action: &mut Option<(usize, &'static str)>) {
    for (label, key) in [
        ("Rename", "rename"),
        ("Duplicate", "dup"),
        ("Move left", "left"),
        ("Move right", "right"),
        ("Delete", "delete"),
    ] {
        let enabled = match key {
            "left" => i > 0,
            "right" => i + 1 < n,
            "delete" => n > 1,
            _ => true,
        };
        if key == "delete" {
            ui.separator();
        }
        let text = if key == "delete" {
            RichText::new(label).color(col(ui, "danger"))
        } else {
            RichText::new(label)
        };
        if ui.add_enabled(enabled, egui::Button::new(text)).clicked() {
            *action = Some((i, key));
            ui.close();
        }
    }
}

fn insert_index(cards: &[Rect], p: egui::Pos2) -> usize {
    cards
        .iter()
        .position(|r| p.y < r.top() || (p.y <= r.bottom() && p.x < r.center().x))
        .unwrap_or(cards.len())
}

fn moved_to(from: usize, to: usize) -> Option<usize> {
    let at = if to > from { to - 1 } else { to };
    (at != from).then_some(at)
}

fn unique_name(doc: &Doc, base: &str) -> String {
    crate::bundle::unique_label(base, doc.profile().screens.iter().map(|s| s.name.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_position_and_resulting_index() {
        let card = |x: f32, y: f32| Rect::from_min_size(pos2(x, y), vec2(100.0, 50.0));
        let cards = [
            card(0.0, 0.0),
            card(110.0, 0.0),
            card(220.0, 0.0),
            card(0.0, 60.0),
        ];
        assert_eq!(
            insert_index(&cards, pos2(10.0, 25.0)),
            0,
            "left half of the first card"
        );
        assert_eq!(
            insert_index(&cards, pos2(170.0, 25.0)),
            2,
            "right half of the second"
        );
        assert_eq!(
            insert_index(&cards, pos2(400.0, 25.0)),
            3,
            "past the first row: next row starts"
        );
        assert_eq!(
            insert_index(&cards, pos2(80.0, 85.0)),
            4,
            "right half of the last card: the end"
        );
        assert_eq!(
            insert_index(&cards, pos2(10.0, 200.0)),
            4,
            "below everything: the end"
        );
        assert_eq!(moved_to(0, 2), Some(1));
        assert_eq!(moved_to(0, 4), Some(3));
        assert_eq!(moved_to(3, 0), Some(0));
        assert_eq!(moved_to(1, 1), None, "dropped on its own left edge");
        assert_eq!(moved_to(1, 2), None, "dropped on its own right edge");
    }
}
