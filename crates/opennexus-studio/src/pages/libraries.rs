use egui::{RichText, Ui, vec2};
use opennexus_core::Element;
use opennexus_theme::egui_style::{self as es, text};

use crate::actions::summary;
use crate::app::App;
use crate::ui::{self, col};

#[derive(Debug, Default)]
pub struct State {
    search: String,
    /// 0 = recent (newest first), 1 = A–Z, 2 = most used.
    sort: usize,
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let App {
        doc,
        preview,
        libraries: st,
        ..
    } = app;
    let (Ok(doc), Some(preview)) = (doc.as_mut(), preview.as_mut()) else {
        return;
    };
    ui.horizontal(|ui| {
        ui::page_title(
            ui,
            "Libraries",
            "Reusable buttons and widgets, shared by every profile",
            "tape-teal",
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut st.search)
                    .id_salt("libraries-search")
                    .hint_text("Search library")
                    .desired_width(200.0),
            );
        });
    });
    ui.add_space(14.0);
    let q = st.search.to_lowercase();
    let page_w = ui.available_width();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Saved buttons")
                        .text_style(text::headline())
                        .strong(),
                );
                ui::caption(ui, doc.saved_buttons.len().to_string());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(k) =
                        ui::segmented_sized(ui, 230.0, &["Recent", "A–Z", "Most used"], st.sort, &[])
                    {
                        st.sort = k;
                    }
                });
            });
            ui.add_space(6.0);
            if doc.saved_buttons.is_empty() {
                ui::caption(
                    ui,
                    "Select a button in the editor and choose ⋯ → Save to library.",
                );
            }
            let mut items: Vec<(usize, Element, usize)> = doc
                .saved_buttons
                .iter()
                .enumerate()
                .filter(|(_, b)| q.is_empty() || crate::model::element_title(b).to_lowercase().contains(&q))
                .map(|(k, b)| (k, b.clone(), crate::model::screens_with(&doc.lib, b)))
                .collect();
            match st.sort {
                1 => items.sort_by_key(|(_, b, _)| crate::model::element_title(b).to_lowercase()),
                2 => items.sort_by_key(|(k, _, n)| (std::cmp::Reverse(*n), std::cmp::Reverse(*k))),
                _ => items.reverse(),
            }
            let dir = doc.library_dir();
            let mut remove = None;
            // Rows are chunked by hand: an egui `Frame` doesn't wrap in `horizontal_wrapped`.
            const CARD_W: f32 = 216.0 + 34.0;
            let per_row = (((page_w + 12.0) / (CARD_W + 12.0)) as usize).max(1);
            let inner = ((page_w - 12.0 * (per_row as f32 - 1.0)) / per_row as f32 - 34.0).max(216.0);
            for row in items.chunks(per_row) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    for (k, b, uses) in row {
                        ui::card(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(inner);
                                let (rect, _) =
                                    ui.allocate_exact_size(vec2(inner, 72.0), egui::Sense::hover());
                                ui.painter()
                                    .rect_filled(rect, es::radius("md"), col(ui, "strip-bg"));
                                let tex = preview.element(ui.ctx(), b, &dir);
                                let size = tex.size_vec2();
                                let scale = ((rect.width() - 16.0) / size.x).min(1.0);
                                let img = egui::Rect::from_center_size(rect.center(), size * scale);
                                ui.painter().image(
                                    tex.id(),
                                    img,
                                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                    egui::Color32::WHITE,
                                );
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(crate::model::element_title(b)).strong());
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let menu = ui.menu_image_button(ui::overflow_icon(ui), |ui| {
                                            if ui.button("Remove from library").clicked() {
                                                remove = Some(*k);
                                                ui.close();
                                            }
                                        });
                                        ui::named(
                                            menu.response,
                                            &format!("Actions for {}", crate::model::element_title(b)),
                                        );
                                        ui::caption(ui, ui::plural(b.size, "slot"));
                                    });
                                });
                                ui::caption(
                                    ui,
                                    b.on_tap
                                        .as_ref()
                                        .map(summary)
                                        .unwrap_or_else(|| "No action".into()),
                                );
                                ui::caption(
                                    ui,
                                    match uses {
                                        0 => "Not used yet".to_string(),
                                        1 => "Used on 1 screen".to_string(),
                                        n => format!("Used on {n} screens"),
                                    },
                                );
                            })
                        });
                    }
                });
                ui.add_space(12.0);
            }
            if let Some(k) = remove {
                doc.remove_button(k);
            }

            ui.add_space(18.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Widgets").text_style(text::headline()).strong());
                ui::caption(ui, "from built-ins and installed plugins");
            });
            ui.add_space(6.0);
            let card_w = page_w - 34.0;
            for (m, bundled) in preview.manifests().into_iter().filter(|(m, _)| m.is_widget()) {
                ui::card(ui, |ui| {
                    ui.set_width(card_w);
                    ui::trailing_row(
                        ui,
                        |ui| {
                            ui::caption(ui, format!("{}–{} slots", m.min_slots, m.max_slots));
                        },
                        |ui| {
                            let tex = preview.widget(ui.ctx(), &m.id, m.min_slots.max(2).min(m.max_slots));
                            let size = tex.size_vec2();
                            ui.add(
                                egui::Image::new((tex.id(), size))
                                    .fit_to_exact_size(egui::vec2(size.x * 40.0 / size.y, 40.0))
                                    .corner_radius(opennexus_theme::egui_style::radius("sm")),
                            );
                            ui.add_space(12.0);
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&m.name).strong());
                                ui::caption(
                                    ui,
                                    format!(
                                        "{} · {}",
                                        if bundled { "Built-in" } else { "Plugin" },
                                        m.description
                                    ),
                                );
                            });
                        },
                    );
                });
                ui.add_space(6.0);
            }
        });
}
