use super::*;

#[derive(Default)]
pub(super) struct IconTextures(std::collections::HashMap<&'static str, egui::TextureHandle>);

impl std::fmt::Debug for IconTextures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "IconTextures({})", self.0.len())
    }
}

impl IconTextures {
    fn get(&mut self, ctx: &egui::Context, id: &'static str, svg: &str) -> Option<&egui::TextureHandle> {
        if !self.0.contains_key(id) {
            let pm = opennexus_icons::rasterize_pixmap(svg, 40).ok()?;
            let img = crate::ui::color_image(&pm);
            self.0.insert(
                id,
                ctx.load_texture(format!("icon-{id}"), img, egui::TextureOptions::LINEAR),
            );
        }
        self.0.get(id)
    }
}

pub(super) fn icon_picker(ctx: &egui::Context, doc: &mut Doc, st: &mut EditorState) {
    let Some(i) = st.icon_picker else { return };
    if i >= doc.screen().elements.len() {
        st.icon_picker = None;
        return;
    }
    let mut open = true;
    let mut chosen: Option<std::path::PathBuf> = None;
    let mut error = None;
    egui::Window::new("Choose an icon")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(560.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut st.icon_search)
                        .hint_text("Search icons")
                        .desired_width(200.0),
                );
                if !r.has_focus() && st.icon_search.is_empty() {
                    r.request_focus();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .button("From file…")
                        .on_hover_text("Use your own PNG")
                        .clicked()
                    {
                        open_image_dialog(ui.ctx(), egui::Id::unique(("icon file dialog", i)));
                    }
                });
            });
            ui.add_space(6.0);
            let mut tabs = vec!["All"];
            tabs.extend(opennexus_icons::GROUPS.iter().copied());
            if let Some(k) = ui::segmented_sized(ui, 540.0, &tabs, st.icon_group, &[]) {
                st.icon_group = k;
            }
            ui.add_space(8.0);
            let q = st.icon_search.to_lowercase();
            let group = (st.icon_group > 0).then(|| opennexus_icons::GROUPS[st.icon_group - 1]);
            let current = match &doc.screen().elements[i].kind {
                ElementKind::Button { icon: Some(ic), .. } => opennexus_icons::pack_id(&ic.image),
                _ => None,
            };
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for (id, label, g, svg) in opennexus_icons::ICONS {
                        if group.is_some_and(|gr| gr != *g)
                            || (!q.is_empty() && !label.to_lowercase().contains(&q) && !id.contains(&q))
                        {
                            continue;
                        }
                        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(52.0), Sense::click());
                        ui::a11y(ui, &resp, egui::Role::Button, label, Some(current == Some(*id)));
                        let fill = if current == Some(*id) {
                            col(ui, "bg-selected")
                        } else if resp.hovered() {
                            col(ui, "bg-control-hover")
                        } else {
                            col(ui, "bg-control")
                        };
                        ui.painter().rect_filled(rect, es::radius("md"), fill);
                        let tint = col(ui, "text-primary");
                        if let Some(tex) = st.icon_tex.get(ui.ctx(), id, svg) {
                            ui.painter().image(
                                tex.id(),
                                Rect::from_center_size(rect.center(), Vec2::splat(26.0)),
                                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                tint,
                            );
                        }
                        if resp.on_hover_text(*label).clicked() {
                            match opennexus_icons::install(id, &doc.profile().dir) {
                                Ok(rel) => chosen = Some(rel),
                                Err(e) => error = Some(e),
                            }
                        }
                    }
                });
            });
            ui.add_space(6.0);
            ui::caption(
                ui,
                "Tabler Icons (MIT). Brand logos are trademarks of their owners.",
            );
        });
    if let Some(e) = error {
        doc.last_error = Some(e);
    }
    let chosen = chosen.or_else(|| take_into_profile(doc, egui::Id::unique(("icon file dialog", i))));
    if let Some(rel) = chosen {
        doc.edit_screen(|s| {
            if let ElementKind::Button { icon, .. } = &mut s.elements[i].kind {
                let (color, size) = icon
                    .as_ref()
                    .map_or((Some(Color::WHITE), TextSize::M), |ic| (ic.color, ic.size));
                *icon = Some(IconSpec {
                    image: rel,
                    color,
                    size,
                });
            }
        });
        open = false;
    }
    if !open {
        st.icon_picker = None;
        st.icon_search.clear();
    }
}
