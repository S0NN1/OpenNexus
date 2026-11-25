use super::*;
use crate::actions::{self, Kind, Shelf};

pub(super) fn preset_buttons() -> Vec<Element> {
    let b = |text: &str, accent: Option<Color>, tap: Action| Element {
        slot: None,
        size: 1,
        kind: ElementKind::Button {
            label: Some(TextSpec {
                text: text.into(),
                color: Color::WHITE,
                size: TextSize::M,
            }),
            icon: None,
            background: None,
            accent,
            state: None,
        },
        on_tap: Some(tap),
        on_hold: None,
    };
    vec![
        b(
            "Play/Pause",
            Some(Color::rgb(0x30, 0xd1, 0x58)),
            Action::Media {
                key: MediaKey::PlayPause,
            },
        ),
        b("Next", None, Action::Media { key: MediaKey::Next }),
        b("Mute", None, Action::Media { key: MediaKey::Mute }),
        b(
            "Vol +",
            None,
            Action::Media {
                key: MediaKey::VolumeUp,
            },
        ),
        b(
            "Vol −",
            None,
            Action::Media {
                key: MediaKey::VolumeDown,
            },
        ),
        b(
            "Next screen",
            Some(Color::rgb(0x5b, 0x7c, 0xff)),
            Action::Screen {
                target: None,
                direction: Some(Direction::Next),
            },
        ),
    ]
}

pub(super) fn library(
    ui: &mut Ui,
    doc: &mut Doc,
    st: &mut EditorState,
    preview: &mut crate::preview::Preview,
) {
    let manifests: Vec<_> = preview
        .manifests()
        .into_iter()
        .filter(|(m, _)| m.is_widget())
        .collect();
    let dir = doc.profile().dir.clone();
    let replacing_name = st
        .replace
        .filter(|&i| doc.selected == Selection::Element(i) && i < doc.screen().elements.len())
        .map(|i| crate::model::element_title(&doc.screen().elements[i]));
    {
        ui.horizontal(|ui| {
            let title = replacing_name
                .as_ref()
                .map_or_else(|| "Add to strip".to_string(), |n| format!("Replace {n} with…"));
            ui.label(RichText::new(title).text_style(text::headline()).strong());
            ui.add_space(8.0);
            ui.allocate_ui(vec2(170.0, 28.0), |ui| {
                if let Some(t) = ui::segmented(ui, &["Buttons", "Widgets"], st.library_tab, &[]) {
                    st.library_tab = t;
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let clear = ui
                    .add_visible(!st.search.is_empty(), ui::icon_button(ui, "x", "").frame(false))
                    .on_hover_text("Clear search");
                if ui::named(clear, "Clear search").clicked() {
                    st.search.clear();
                }
                let search = ui.add(
                    egui::TextEdit::singleline(&mut st.search)
                        .id_salt("library-search")
                        .hint_text("Search")
                        .desired_width(180.0),
                );
                if search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    st.search.clear();
                }
            });
        });
        ui.add_space(10.0);
        let q = st.search.to_lowercase();
        let mut target = target(doc);
        let replacing = st.replace.and_then(|i| {
            let p = doc.placements().into_iter().find(|p| p.index == i)?;
            (doc.selected == Selection::Element(i))
                .then(|| (p, crate::model::element_title(&doc.screen().elements[i])))
        });
        if replacing.is_none() {
            st.replace = None;
            ui.ctx()
                .data_mut(|d| d.remove::<usize>(egui::Id::unique("replace-shown")));
        }
        if let Some((p, _)) = &replacing {
            target = Target::Replace {
                slot: p.slot,
                size: p.slots,
            };
            let mut cancel = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            let i = st.replace.unwrap_or_default();
            // Read the frame number first: asking the context inside `data_mut` locks it twice and hangs the
            // app.
            let frame = ui.ctx().cumulative_frame_nr();
            ui.ctx()
                .data_mut(|d| d.insert_temp(super::canvas::replacing_id(), (frame, i)));
            let started = ui
                .ctx()
                .data(|d| d.get_temp::<usize>(egui::Id::unique("replace-shown")))
                != Some(i);
            let banner_top = ui.cursor().min.y;
            ui::notice(ui, "info", |ui| {
                ui.horizontal(|ui| {
                    ui.label("Click a tile, or Tab to it and press Enter.");
                    cancel |= ui.link("Cancel").clicked();
                });
            });
            // No alignment: scrolls only as far as needed, so the element being replaced stays in view.
            if started {
                let r = egui::Rect::from_min_max(
                    pos2(ui.min_rect().left(), banner_top),
                    ui.cursor().min + vec2(0.0, 120.0),
                );
                ui.scroll_to_rect(r, None);
                ui.ctx()
                    .data_mut(|d| d.insert_temp(egui::Id::unique("replace-shown"), i));
            }
            ui.add_space(8.0);
            if cancel {
                st.replace = None;
                target = self::target(doc);
            }
        }
        let matches = |name: &str| q.is_empty() || name.to_lowercase().contains(&q);
        let widgets = manifests.iter().filter(|(m, _)| matches(&m.name)).count();
        let buttons = usize::from("blank button".contains(&q))
            + preset_buttons()
                .iter()
                .chain(&doc.saved_buttons)
                .filter(|el| matches(&crate::model::element_title(el)))
                .count();
        let (here, there) = if st.library_tab == 1 {
            (widgets, buttons)
        } else {
            (buttons, widgets)
        };
        if here == 0 {
            ui.horizontal(|ui| {
                let (this, other) = if st.library_tab == 1 {
                    ("widgets", "button")
                } else {
                    ("buttons", "widget")
                };
                ui::caption(ui, format!("No {this} match “{}”", st.search.trim()));
                if there > 0 {
                    ui::caption(
                        ui,
                        format!(
                            "· {} {}",
                            ui::plural(there, other),
                            if there == 1 { "does" } else { "do" }
                        ),
                    );
                    if ui.link(format!("Show {other}s")).clicked() {
                        st.library_tab = 1 - st.library_tab;
                    }
                }
                if ui.link("Clear search").clicked() {
                    st.search.clear();
                }
            });
            return;
        }
        if target == Target::Full {
            ui::caption(ui, "Screen full · drag a tile onto an element to replace it")
                .on_hover_text("Or delete an element, or add a new screen");
            ui.add_space(4.0);
        }
        if st.library_tab == 1 {
            ui.horizontal_wrapped(|ui| {
                for (m, _) in manifests
                    .iter()
                    .filter(|(m, _)| q.is_empty() || m.name.to_lowercase().contains(&q))
                {
                    let el = Element {
                        slot: None,
                        size: m.min_slots.max(1),
                        kind: ElementKind::Widget {
                            plugin: m.id.clone(),
                            settings: Default::default(),
                        },
                        on_tap: None,
                        on_hold: None,
                    };
                    let tex = preview.widget(ui.ctx(), &m.id, el.size);
                    let img = (tex.id(), tex.size_vec2());
                    let line = tile_description(&m.description);
                    let (r, at) = tile(ui, &m.name, &line, target, img, WIDGET_TILE_W);
                    let r = if m.description.is_empty() {
                        r
                    } else {
                        r.on_hover_text(&m.description)
                    };
                    drag_source(&r, at, img.0, &el, ImagesIn::Profile);
                    if r.clicked()
                        && place(doc, target, el, ImagesIn::Profile)
                        && matches!(target, Target::Replace { .. })
                    {
                        st.replace = None;
                    }
                }
            });
        } else {
            let mut all = vec![blank_button()];
            all.extend(preset_buttons());
            let mut all: Vec<_> = all.into_iter().map(|el| (ImagesIn::Profile, el)).collect();
            all.extend(doc.saved_buttons.iter().map(|el| (ImagesIn::Library, el.clone())));
            all.retain(|(_, el)| q.is_empty() || crate::model::element_title(el).to_lowercase().contains(&q));
            let library_dir = doc.library_dir();
            for (group, members) in button_groups(&all) {
                if members.is_empty() {
                    continue;
                }
                ui::section(ui, group);
                ui.horizontal_wrapped(|ui| {
                    for (images, el) in members {
                        let name = crate::model::element_title(&el);
                        let (title, sub) = match el.on_tap.as_ref() {
                            Some(a) => {
                                let sub = actions::tile_summary(a);
                                let sub = if sub.eq_ignore_ascii_case(&name) {
                                    Kind::of(a).about().to_string()
                                } else {
                                    sub
                                };
                                (name.clone(), sub)
                            }
                            None => ("Blank button".to_string(), "Your label and action".to_string()),
                        };
                        let dir = match images {
                            ImagesIn::Profile => &dir,
                            ImagesIn::Library => &library_dir,
                        };
                        let tex = preview.element(ui.ctx(), &el, dir);
                        let img = (tex.id(), tex.size_vec2());
                        let (r, at) = tile(ui, &title, &sub, target, img, BUTTON_TILE_W);
                        drag_source(&r, at, img.0, &el, images);
                        if r.clicked()
                            && place(doc, target, el, images)
                            && matches!(target, Target::Replace { .. })
                        {
                            st.replace = None;
                        }
                    }
                });
                ui.add_space(6.0);
            }
        }
    }
}

const BUTTON_TILE_W: f32 = 150.0;
const WIDGET_TILE_W: f32 = 205.0;

fn tile_description(d: &str) -> String {
    if d.is_empty() {
        return "Widget".into();
    }
    let cut = [d.find(": "), d.find(". ")].into_iter().flatten().min();
    cut.map_or(d.trim_end_matches('.'), |i| &d[..i]).to_string()
}

fn button_groups(all: &[(ImagesIn, Element)]) -> Vec<(&'static str, Vec<(ImagesIn, Element)>)> {
    Shelf::ALL
        .into_iter()
        .map(|shelf| {
            let on_it = |(_, el): &&(ImagesIn, Element)| Shelf::of(el.on_tap.as_ref()) == shelf;
            (shelf.title(), all.iter().filter(on_it).cloned().collect())
        })
        .collect()
}

pub(super) fn drag_source(
    r: &egui::Response,
    at: Rect,
    image: egui::TextureId,
    el: &Element,
    images: ImagesIn,
) {
    if r.drag_started() {
        let pos = r.interact_pointer_pos().unwrap_or(at.center());
        DragPayload {
            item: Item::New { size: el.size.max(1) },
            element: el.clone(),
            images,
            image,
            uv: Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            grab: ((pos - at.min) / at.size()).clamp(Vec2::ZERO, Vec2::splat(1.0)),
            source: at,
        }
        .start(&r.ctx);
    }
}

pub(super) fn tile(
    ui: &mut Ui,
    title: &str,
    line: &str,
    click: Target,
    img: (egui::TextureId, Vec2),
    width: f32,
) -> (egui::Response, Rect) {
    let enabled = click != Target::Full;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 110.0), Sense::click_and_drag());
    ui::a11y(ui, &resp, egui::Role::Button, &format!("{title}: {line}"), None);
    let t = ui::press(ui, &resp);
    let rect = ui::pressed_rect(ui, rect, t);
    let fill = if resp.hovered() && enabled {
        col(ui, "bg-control-hover")
    } else {
        col(ui, "bg-control")
    };
    let fill = ui::pressed_fill(ui, fill, t);
    ui.painter().rect_filled(rect, es::radius("md"), fill);
    let well = Rect::from_min_size(rect.min + vec2(6.0, 6.0), vec2(rect.width() - 12.0, 48.0));
    ui.painter()
        .rect_filled(well, es::radius("sm"), col(ui, "strip-bg"));
    let (tex, size) = img;
    let scale = ((well.width() - 8.0) / size.x).min((well.height() - 6.0) / size.y);
    let at = Rect::from_center_size(well.center(), size * scale);
    // Not dimmed on a full screen: tiles can still be dragged onto an element to replace it.
    let tint = Color32::WHITE;
    ui.painter()
        .image(tex, at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
    let text_w = rect.width() - 20.0;
    let clip = |t: &str, font: &egui::FontId| -> String {
        let fits = |t: &str| {
            ui.fonts_mut(|f| {
                f.layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE)
                    .size()
                    .x
            }) <= text_w
        };
        if fits(t) {
            return t.to_string();
        }
        let mut c: Vec<char> = t.chars().collect();
        while !c.is_empty() && !fits(&format!("{}…", c.iter().collect::<String>())) {
            c.pop();
        }
        format!("{}…", c.iter().collect::<String>())
    };
    let name_font = egui::FontId::new(12.0, es::semibold());
    let line_font = egui::FontId::proportional(11.0);
    ui.painter().text(
        rect.min + vec2(10.0, 68.0),
        egui::Align2::LEFT_CENTER,
        clip(title, &name_font),
        name_font,
        col(ui, "text-primary"),
    );
    let mut job =
        egui::text::LayoutJob::simple(line.to_string(), line_font, col(ui, "text-secondary"), text_w);
    job.wrap = egui::text::TextWrapping {
        max_width: text_w,
        max_rows: 2,
        break_anywhere: false,
        overflow_character: Some('…'),
    };
    let galley = ui.painter().layout_job(job);
    ui.painter()
        .galley(rect.min + vec2(10.0, 77.0), galley, col(ui, "text-secondary"));
    let resp = resp.on_hover_text(match click {
        Target::Add(_) => "Click to add to the strip, or drag onto a slot or an element",
        Target::Replace { .. } => "Click to put this in place of the element you chose",
        Target::Full => "No free slot: drag onto an element to replace it",
    });
    (resp, at)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    Add(u8),
    Full,
    Replace { slot: u8, size: u8 },
}

pub(super) fn blank_button() -> Element {
    Element {
        slot: None,
        size: 1,
        kind: ElementKind::Button {
            label: Some(TextSpec {
                text: "Button".into(),
                color: Color::WHITE,
                size: TextSize::M,
            }),
            icon: None,
            background: None,
            accent: None,
            state: None,
        },
        on_tap: None,
        on_hold: None,
    }
}

pub(super) fn target(doc: &Doc) -> Target {
    match doc.selected {
        Selection::Empty(s) => Target::Add(s),
        _ => first_free(doc, 1).map_or(Target::Full, Target::Add),
    }
}

/// False when the screen is full or an image can't be copied; the person is told which.
pub(super) fn place(doc: &mut Doc, target: Target, mut el: Element, images: ImagesIn) -> bool {
    if target != Target::Full && !doc.bring_images(&mut el, images) {
        return false;
    }
    match target {
        Target::Add(slot) => {
            add_element(doc, slot, el);
            true
        }
        Target::Full => {
            doc.tell("Screen full: drag the tile onto an element");
            false
        }
        Target::Replace { slot, size } => {
            let old = doc
                .placements()
                .into_iter()
                .find(|p| p.slot == slot)
                .map(|p| crate::model::element_title(&doc.screen().elements[p.index]));
            replace_element(doc, slot, size, el);
            if let Some(old) = old {
                doc.notify(format!("Replaced {old}"));
            }
            true
        }
    }
}

pub(super) fn first_free(doc: &Doc, n: u8) -> Option<u8> {
    let p = doc.placements();
    (0..=6 - n).find(|&s| (s..s + n).all(|k| !p.iter().any(|p| (p.slot..p.slot + p.slots).contains(&k))))
}

/// Slots from `slot` to the next element or the strip's end. Doesn't check that `slot` is free.
pub(super) fn free_span(doc: &Doc, slot: u8, ignore: Option<usize>) -> u8 {
    let p = doc.placements();
    let next = p
        .iter()
        .filter(|p| Some(p.index) != ignore && p.slot > slot)
        .map(|p| p.slot)
        .min()
        .unwrap_or(6);
    next - slot
}

pub(super) fn replace_element(doc: &mut Doc, slot: u8, size: u8, mut el: Element) {
    el.size = size;
    el.slot = Some(slot);
    doc.edit_screen(|s| {
        Doc::pin_slots(s);
        s.elements.retain(|e| e.slot != Some(slot));
        s.elements.push(el);
        s.elements.sort_by_key(|e| e.slot.unwrap_or(u8::MAX));
    });
    let idx = doc.screen().elements.iter().position(|e| e.slot == Some(slot));
    doc.selected = idx.map_or(Selection::None, Selection::Element);
}

pub(super) fn add_element(doc: &mut Doc, slot: u8, mut el: Element) {
    el.size = el.size.clamp(1, free_span(doc, slot, None).max(1));
    el.slot = Some(slot);
    doc.edit_screen(|s| {
        Doc::pin_slots(s);
        s.elements.push(el);
        s.elements.sort_by_key(|e| e.slot.unwrap_or(u8::MAX));
    });
    let idx = doc.screen().elements.iter().position(|e| e.slot == Some(slot));
    doc.selected = idx.map_or(Selection::None, Selection::Element);
}

pub(super) fn duplicate_element(doc: &mut Doc, i: usize) -> bool {
    let Some(p) = doc.placements().into_iter().find(|p| p.index == i) else {
        return false;
    };
    let name = crate::model::element_title(&doc.screen().elements[i]);
    let fits =
        |doc: &Doc, s: u8| s + p.slots <= 6 && free_span(doc, s, None) >= p.slots && first_free_at(doc, s);
    let after = (p.slot + p.slots..6).find(|&s| fits(doc, s));
    let Some(slot) = after.or_else(|| (0..p.slot).find(|&s| fits(doc, s))) else {
        doc.tell(format!(
            "No room for a copy of {name}: free {} first",
            ui::plural(p.slots, "slot")
        ));
        return false;
    };
    let mut el = doc.screen().elements[i].clone();
    el.size = p.slots;
    add_element(doc, slot, el);
    doc.notify(format!("Duplicated {name}"));
    true
}

fn first_free_at(doc: &Doc, s: u8) -> bool {
    !doc.placements()
        .iter()
        .any(|p| (p.slot..p.slot + p.slots).contains(&s))
}

#[cfg(test)]
mod group_tests {
    use super::*;

    #[test]
    fn buttons_are_shelved_by_what_their_tap_does() {
        let element =
            |action: &str| -> Element { toml::from_str(&format!("kind = \"button\"\n{action}")).unwrap() };
        let all = [
            "",
            "on_tap = { action = \"media\", key = \"mute\" }",
            "on_tap = { action = \"screen\" }",
            "on_tap = { action = \"profile\" }",
            "on_tap = { action = \"brightness\", value = 1 }",
            "on_tap = { action = \"keys\", keys = \"a\" }",
            "on_tap = { action = \"url\", url = \"x\" }",
            "on_tap = { action = \"launch\", command = \"x\" }",
            "on_tap = { action = \"http\", url = \"x\" }",
            "on_tap = { action = \"websocket\", connection = \"c\", message = \"m\" }",
        ]
        .map(|a| (ImagesIn::Profile, element(a)));
        let groups: Vec<(&str, usize)> = button_groups(&all)
            .into_iter()
            .map(|(name, members)| (name, members.len()))
            .collect();
        assert_eq!(
            groups,
            [
                ("Start from", 1),
                ("Media", 1),
                ("On the strip", 3),
                ("On the computer", 3),
                ("With a connection", 2),
            ]
        );
    }
}
