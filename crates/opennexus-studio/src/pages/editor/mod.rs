mod canvas;
mod icon_picker;
mod inspector;
mod library;
mod screens;

use egui::{Align, Color32, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, Vec2, pos2, vec2};
use opennexus_core::{
    Action, Background, Color, Direction, Element, ElementKind, IconSpec, MediaKey, Screen, TextSize,
    TextSpec,
};
use opennexus_ipc::Request;
use opennexus_theme::egui_style::{self as es, text};

use crate::action_drafts::Drafts;
use crate::app::App;
use crate::doc::{Doc, NoticeLink, Selection};
use crate::images::ImagesIn;
use crate::motion;
use crate::placement::{self, Drop, Item};
use crate::preview::{STRIP_H, STRIP_W};
use crate::ui::{self, col};
use opennexus_core::layout::{slot_at, slot_x, span_width};

use canvas::{DragPayload, drag_ghost, strip_canvas};
use icon_picker::{IconTextures, icon_picker};
pub(crate) use inspector::{focused, show_draft};
use inspector::{inspector, open_image_dialog, take_into_profile};
use library::{add_element, blank_button, duplicate_element, free_span, library, replace_element};
use screens::screens_row;

#[derive(Debug, Default)]
pub struct EditorState {
    pub rename: Option<(usize, String)>,
    pub screen_drag: Option<usize>,
    /// Library tab: 0 = buttons, 1 = widgets.
    pub library_tab: usize,
    pub replace: Option<usize>,
    pub start_error: Option<String>,
    pub live_shown: Option<(usize, usize)>,
    pub search: String,
    pub icon_picker: Option<usize>,
    pub icon_search: String,
    pub drafts: Drafts,
    /// 0 = all, then `opennexus_icons::GROUPS[k - 1]`.
    pub icon_group: usize,
    icon_tex: IconTextures,
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let App {
        doc,
        daemon,
        preview,
        live_on_device,
        editor,
        ..
    } = app;
    let (Ok(doc), Some(preview)) = (doc.as_mut(), preview.as_mut()) else {
        return;
    };

    keyboard(ui, doc);
    let connected = daemon.state().status.is_some_and(|s| s.device.is_some());
    let shown = (doc.profile, doc.screen);
    if *live_on_device && connected {
        if editor.live_shown != Some(shown) {
            send_to_strip(doc, daemon);
            editor.live_shown = Some(shown);
        }
    } else {
        editor.live_shown = None;
    }

    ui.horizontal(|ui| {
        ui::page_title(ui, "Editor", "", "tape-saffron");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui::switch(ui, live_on_device, "Live on device").on_hover_text(
                "The strip shows the screen you are editing and follows you as you switch screens. Turn off to pause.",
            );
            ui.label("Live on device");
            ui.add_space(12.0);
            let redo = ui
                .add_enabled(doc.can_redo(), ui::icon_button(ui, "arrow-forward-up", ""))
                .on_hover_text(format!("Redo ({})", ui::shortcut("Z", true)));
            if ui::named(redo, "Redo").clicked() {
                doc.redo();
                editor.drafts.clear();
            }
            let undo = ui
                .add_enabled(doc.can_undo(), ui::icon_button(ui, "arrow-back-up", ""))
                .on_hover_text(format!("Undo ({})", ui::shortcut("Z", false)));
            if ui::named(undo, "Undo").clicked() {
                doc.undo();
                editor.drafts.clear();
            }
        });
    });
    ui.add_space(12.0);

    egui::Panel::right("inspector")
        .exact_size(300.0)
        .resizable(false)
        // egui's straight separator line would cut across the frame's rounded corners.
        .show_separator_line(false)
        .frame(
            egui::Frame::new()
                .fill(col(ui, "bg-surface"))
                .stroke(Stroke::new(1.0, col(ui, "separator")))
                .corner_radius(es::radius("lg"))
                .inner_margin(Margin::same(16)),
        )
        .show(ui, |ui| {
            if matches!(doc.selected, Selection::Element(_)) {
                egui::Panel::bottom("inspector-footer")
                    .frame(egui::Frame::new().inner_margin(Margin {
                        top: 10,
                        ..Default::default()
                    }))
                    .show(ui, |ui| {
                        inspector::inspector_footer(ui, &editor.drafts, doc, daemon)
                    });
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                // egui's floating scroll bar reserves no width, so leave room for it.
                let bar = ui.spacing().scroll;
                ui.set_max_width(
                    ui.available_width()
                        - (bar.bar_width + bar.bar_inner_margin + bar.bar_outer_margin + 4.0),
                );
                inspector(
                    ui,
                    &mut editor.drafts,
                    doc,
                    preview.manifests(),
                    &mut editor.icon_picker,
                    &mut editor.replace,
                )
            });
        });

    egui::CentralPanel::default()
        .frame(egui::Frame::new().inner_margin(Margin {
            right: 16,
            ..Default::default()
        }))
        .show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                // egui's floating scroll bar reserves no width: without this it can cover the Undo link.
                let bar = ui.spacing().scroll;
                ui.set_max_width(
                    ui.available_width()
                        - (bar.bar_width + bar.bar_inner_margin + bar.bar_outer_margin + 4.0),
                );
                connection_banner(ui, doc, daemon, editor);
                let tex = preview.strip(ui.ctx(), doc).id();
                let outgoing = preview.take_outgoing();
                strip_canvas(ui, doc, tex, outgoing);
                strip_status(ui, doc, &mut editor.drafts, daemon, *live_on_device);
                ui.add_space(16.0);
                screens_row(ui, doc, editor, preview);
                ui.add_space(24.0);
                library(ui, doc, editor, preview);
            });
        });
    drag_ghost(ui);
    icon_picker(ui.ctx(), doc, editor);
}

fn keyboard(ui: &mut Ui, doc: &mut Doc) {
    // Only while a strip slot has focus, so Esc or Delete after closing a menu doesn't clear or
    // delete the selection.
    let focused = ui.ctx().memory(|m| m.focused());
    let on_strip = focused.is_some_and(|f| (0..6u8).any(|s| canvas::slot_stop_id(s) == f));
    if !on_strip {
        return;
    }
    use egui::{Key, Modifiers as M};
    let (move_by, grow_by) = ui.input_mut(|i| {
        let step = |i: &mut egui::InputState, m: M| {
            if i.consume_key(m, Key::ArrowLeft) {
                -1
            } else if i.consume_key(m, Key::ArrowRight) {
                1
            } else {
                0
            }
        };
        (step(i, M::COMMAND), step(i, M::SHIFT))
    });
    let duplicate = ui.input_mut(|i| i.consume_key(M::COMMAND, Key::D));
    if duplicate && let Selection::Element(i) = doc.selected {
        library::duplicate_element(doc, i);
        ui.ctx()
            .data_mut(|d| d.insert_temp(canvas::keys_moved_id(), true));
    }
    if let Selection::Element(i) = doc.selected
        && let Some(p) = doc.placements().into_iter().find(|p| p.index == i)
    {
        if move_by != 0 {
            move_element(doc, i, p.slot, p.slots, move_by);
        }
        if grow_by != 0 {
            resize_element(doc, i, p.slot, p.slots, grow_by);
        }
        if move_by != 0 || grow_by != 0 {
            ui.ctx()
                .data_mut(|d| d.insert_temp(canvas::keys_moved_id(), true));
        }
    }
    let (delete, left, right, esc) = ui.input_mut(|i| {
        (
            i.consume_key(M::NONE, Key::Delete) || i.consume_key(M::NONE, Key::Backspace),
            i.consume_key(M::NONE, Key::ArrowLeft),
            i.consume_key(M::NONE, Key::ArrowRight),
            i.consume_key(M::NONE, Key::Escape),
        )
    });
    if delete && let Selection::Element(i) = doc.selected {
        let slot = doc
            .placements()
            .into_iter()
            .find(|p| p.index == i)
            .map(|p| p.slot);
        inspector::delete_element(doc, i);
        if let Some(s) = slot {
            doc.selected = Selection::Empty(s);
            ui.ctx()
                .data_mut(|d| d.insert_temp(canvas::keys_moved_id(), true));
        }
    }
    if esc {
        doc.selected = Selection::None;
    }
    if left || right {
        let placements = doc.placements();
        let stops: Vec<Selection> = (0..6u8)
            .filter_map(|s| {
                match placements
                    .iter()
                    .find(|p| (p.slot..p.slot + p.slots).contains(&s))
                {
                    Some(p) if p.slot == s => Some(Selection::Element(p.index)),
                    Some(_) => None,
                    None => Some(Selection::Empty(s)),
                }
            })
            .collect();
        let at = stops.iter().position(|s| *s == doc.selected);
        let next = match (at, right) {
            (None, true) => 0,
            (None, false) => stops.len().saturating_sub(1),
            (Some(k), true) => (k + 1).min(stops.len() - 1),
            (Some(k), false) => k.saturating_sub(1),
        };
        if let Some(s) = stops.get(next) {
            doc.selected = *s;
            ui.ctx()
                .data_mut(|d| d.insert_temp(canvas::keys_moved_id(), true));
        }
    }
}

pub(super) fn keys_hint() -> String {
    let (cmd, del) = if cfg!(target_os = "macos") {
        ("⌘", "⌫")
    } else {
        ("Ctrl+", "Delete")
    };
    let dup = ui::shortcut("D", false);
    format!("← → select · {cmd}← → move · ⇧← → resize · {dup} duplicate · {del} delete · Esc deselect")
}

fn move_element(doc: &mut Doc, i: usize, slot: u8, slots: u8, by: i8) {
    let to = slot as i8 + by;
    if to < 0 || to as u8 + slots > 6 {
        doc.tell("Already at the end of the strip");
        return;
    }
    let entering = if by > 0 { slot + slots } else { slot - 1 };
    if let Some(why) = taken(doc, i, entering) {
        doc.tell(why);
        return;
    }
    doc.edit_screen(|s| {
        Doc::pin_slots(s);
        s.elements[i].slot = Some(to as u8);
        s.elements.sort_by_key(|e| e.slot.unwrap_or(u8::MAX));
    });
    if let Some(idx) = doc
        .screen()
        .elements
        .iter()
        .position(|e| e.slot == Some(to as u8))
    {
        doc.selected = Selection::Element(idx);
    }
}

fn resize_element(doc: &mut Doc, i: usize, slot: u8, slots: u8, by: i8) {
    let size = slots as i8 + by;
    if size < 1 {
        doc.tell("Already 1 slot wide");
        return;
    }
    if size as u8 > free_span(doc, slot, Some(i)) {
        let why = taken(doc, i, slot + slots).unwrap_or_else(|| "Already at the end of the strip".into());
        doc.tell(why);
        return;
    }
    doc.edit_screen(|s| {
        Doc::pin_slots(s);
        s.elements[i].size = size as u8;
    });
}

fn taken(doc: &Doc, i: usize, s: u8) -> Option<String> {
    let p = doc
        .placements()
        .into_iter()
        .find(|p| p.index != i && (p.slot..p.slot + p.slots).contains(&s))?;
    let name = crate::model::element_title(&doc.screen().elements[p.index]);
    Some(format!("Slot {:02} is taken by {name}", s + 1))
}

const NOTICE_SECS: f32 = 12.0;

fn notice_width(ui: &Ui, doc: &Doc) -> f32 {
    let Some((msg, _, link)) = &doc.notice else {
        return 0.0;
    };
    let w = |t: &str, font: egui::FontId| {
        ui.fonts_mut(|f| f.layout_no_wrap(t.to_string(), font, Color32::WHITE).size().x)
    };
    let text = w(msg, ui.style().text_styles[&text::callout()].clone());
    let link_w = if *link == NoticeLink::None {
        0.0
    } else {
        w("Undo", egui::TextStyle::Body.resolve(ui.style())) + ui.spacing().item_spacing.x
    };
    text + link_w
}

fn notice(ui: &mut Ui, doc: &mut Doc, drafts: &mut Drafts) {
    let Some((msg, at, link)) = doc.notice.clone() else {
        return;
    };
    let left = NOTICE_SECS - at.elapsed().as_secs_f32();
    if left <= 0.0 {
        doc.notice = None;
        return;
    }
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs_f32(left));
    let mut hovered = false;
    let label = match link {
        NoticeLink::Undo => Some("Undo"),
        NoticeLink::Redo => Some("Redo"),
        NoticeLink::None => None,
    };
    hovered |= ui.label(RichText::new(msg).text_style(text::callout())).hovered();
    if let Some(label) = label {
        let l = ui.link(label);
        hovered |= l.hovered();
        if l.clicked() {
            if link == NoticeLink::Undo {
                doc.undo();
            } else {
                doc.redo();
            }
            drafts.clear();
            return;
        }
    }
    // While the pointer is on it at least 4 s remain, so reaching for Undo is never a race.
    if hovered && left < 4.0 {
        let elapsed = std::time::Duration::from_secs_f32(NOTICE_SECS - 4.0);
        if let Some(n) = &mut doc.notice
            && let Some(t) = std::time::Instant::now().checked_sub(elapsed)
        {
            n.1 = t;
        }
    }
}

fn connection_banner(ui: &mut Ui, doc: &Doc, daemon: &crate::daemon::Daemon, st: &mut EditorState) {
    let state = daemon.state();
    match &state.status {
        Some(s) if s.device.is_some() => {
            st.start_error = None;
        }
        Some(s) => {
            let (title, advice, known) = crate::app::device_problem(s);
            ui::notice(ui, "warning", |ui| {
                ui.label(RichText::new(title).strong());
                ui::caption(
                    ui,
                    format!("{advice} Your edits are saved and appear on the strip once it connects."),
                );
                if !known && let Some(e) = &s.device_error {
                    ui::caption(ui, e.clone());
                }
            });
            ui.add_space(12.0);
        }
        None => {
            ui::notice(ui, "warning", |ui| {
                ui.label(RichText::new("The OpenNexus service isn't running").strong());
                ui::caption(
                    ui,
                    "Your edits are saved, but the strip won't update until the service runs.",
                );
                if crate::daemon::command().is_some() {
                    ui.add_space(4.0);
                    if ui::primary(ui, "Start service").clicked() {
                        st.start_error = crate::daemon::start(&doc.root).err();
                    }
                    if let Some(e) = &st.start_error {
                        ui::caption(ui, format!("It didn't start: {e}. Try reinstalling OpenNexus."));
                    }
                } else {
                    ui::caption(
                        ui,
                        "The service program isn't next to the studio. Reinstall OpenNexus to restore it.",
                    );
                }
            });
            ui.add_space(12.0);
        }
    }
}

fn strip_status(ui: &mut Ui, doc: &mut Doc, drafts: &mut Drafts, daemon: &crate::daemon::Daemon, live: bool) {
    let connected = daemon.state().status.is_some_and(|s| s.device.is_some());
    let mut fits = true;
    ui.horizontal(|ui| {
        let service = daemon.state().status.is_some();
        let (dot, msg) = match (service, connected, live) {
            (_, true, true) => ("success", format!("The strip is showing {}", doc.screen().name)),
            (_, true, false) => ("text-tertiary", "Live on device is paused".to_string()),
            (true, false, _) => (
                "warning",
                "Live on device is paused: no strip connected".to_string(),
            ),
            (false, ..) => (
                "danger",
                "The strip isn't updating: the service isn't running".to_string(),
            ),
        };
        ui::dot(ui, col(ui, dot));
        ui::caption(ui, msg);
        // Follows the status text, not the right edge, which the scroll area can put out of sight; on
        // its own line when it doesn't fit, so Undo is never cut off.
        fits = notice_width(ui, doc) + 24.0 <= ui.available_width();
        if fits && doc.notice.is_some() {
            ui.add_space(16.0);
            notice(ui, doc, drafts);
        }
    });
    if !fits {
        ui.horizontal_wrapped(|ui| notice(ui, doc, drafts));
    }
    // Always shown, so nothing below moves when focus comes and goes.
    let focused = ui.ctx().memory(|m| m.focused());
    if focused.is_some_and(|f| (0..6u8).any(|s| canvas::slot_stop_id(s) == f)) {
        ui::caption(ui, keys_hint());
    } else {
        ui.label(
            RichText::new(format!("Click the strip for keys: {}", keys_hint()))
                .text_style(text::caption())
                .color(col(ui, "text-secondary")),
        );
    }
}

fn send_to_strip(doc: &mut Doc, daemon: &crate::daemon::Daemon) {
    doc.flush();
    daemon.send(Request::Reload);
    daemon.send(Request::ShowScreen {
        profile: doc.profile().name.clone(),
        screen: doc.screen().name.clone(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_move_and_resize_stay_in_free_slots() {
        let t = opennexus_pack::TempDir::new(&std::env::temp_dir(), "editor-keys").unwrap();
        let p = t.0.join("profiles/Default");
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(
            p.join("profile.toml"),
            "name = \"Default\"\n[[screen]]\nname = \"Home\"\n\
             [[screen.element]]\nkind = \"button\"\nslot = 0\nlabel = { text = \"A\" }\n\
             [[screen.element]]\nkind = \"button\"\nslot = 3\nlabel = { text = \"B\" }\n",
        )
        .unwrap();
        let mut doc = Doc::load(&t.0).unwrap();
        let place = |d: &Doc, name: &str| {
            d.placements()
                .into_iter()
                .find(|p| crate::model::element_title(&d.screen().elements[p.index]) == name)
                .map(|p| (p.slot, p.slots))
                .unwrap()
        };
        for _ in 0..3 {
            let (slot, slots) = place(&doc, "A");
            let i = doc
                .placements()
                .into_iter()
                .find(|p| p.slot == slot)
                .unwrap()
                .index;
            move_element(&mut doc, i, slot, slots, 1);
        }
        assert_eq!(place(&doc, "A"), (2, 1));
        let i = doc.placements().into_iter().find(|p| p.slot == 3).unwrap().index;
        resize_element(&mut doc, i, 3, 1, 1);
        resize_element(&mut doc, i, 3, 2, 1);
        resize_element(&mut doc, i, 3, 3, 1);
        assert_eq!(
            place(&doc, "B"),
            (3, 3),
            "B grows to the strip's end and no further"
        );
        resize_element(&mut doc, i, 3, 3, -1);
        assert_eq!(place(&doc, "B"), (3, 2));
        let a = doc.placements().into_iter().find(|p| p.slot == 2).unwrap().index;
        move_element(&mut doc, a, 2, 1, 1);
        let (msg, _, link) = doc.notice.clone().unwrap();
        assert_eq!((msg.as_str(), link), ("Slot 04 is taken by B", NoticeLink::None));
    }

    #[test]
    fn strip_keys_work_while_a_slot_has_focus() {
        let t = opennexus_pack::TempDir::new(&std::env::temp_dir(), "editor-strip-keys").unwrap();
        let p = t.0.join("profiles/Default");
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(
            p.join("profile.toml"),
            "name = \"Default\"\n[[screen]]\nname = \"Home\"\n\
             [[screen.element]]\nkind = \"button\"\nslot = 0\nlabel = { text = \"A\" }\n",
        )
        .unwrap();
        let mut doc = Doc::load(&t.0).unwrap();
        doc.selected = Selection::Element(0);
        let ctx = egui::Context::default();
        let key = |k: egui::Key, modifiers: egui::Modifiers| egui::Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let frame = |doc: &mut Doc, events: Vec<egui::Event>, focus: bool| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                for s in 0..6u8 {
                    let r = Rect::from_min_size(pos2(f32::from(s) * 40.0, 0.0), vec2(36.0, 20.0));
                    let stop = canvas::slot_stop(ui, r, s);
                    if focus && s == 0 {
                        stop.request_focus();
                    }
                }
                keyboard(ui, doc);
            });
            // Nothing paints here, and epaint panics in debug builds when unapplied deltas are dropped.
            out.textures_delta.clear();
        };
        frame(&mut doc, vec![], true);
        frame(&mut doc, vec![key(egui::Key::D, egui::Modifiers::COMMAND)], false);
        assert_eq!(doc.placements().len(), 2, "duplicate");
        frame(
            &mut doc,
            vec![key(egui::Key::ArrowRight, egui::Modifiers::SHIFT)],
            false,
        );
        assert_eq!(
            doc.placements()[1].slots,
            2,
            "shift+arrow grows, before plain arrows"
        );
        frame(
            &mut doc,
            vec![key(egui::Key::ArrowRight, egui::Modifiers::NONE)],
            false,
        );
        assert_eq!(doc.selected, Selection::Empty(3), "arrow right");
        frame(
            &mut doc,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
            false,
        );
        assert_eq!(doc.selected, Selection::None, "escape");
        doc.selected = Selection::Element(0);
        ctx.memory_mut(|m| m.surrender_focus(m.focused().unwrap_or(egui::Id::NULL)));
        frame(&mut doc, vec![], false);
        frame(
            &mut doc,
            vec![key(egui::Key::Delete, egui::Modifiers::NONE)],
            false,
        );
        assert_eq!(doc.placements().len(), 2, "no delete without focus");
    }

    #[test]
    fn duplicate_goes_to_the_next_free_slot() {
        let t = opennexus_pack::TempDir::new(&std::env::temp_dir(), "editor-dup").unwrap();
        let p = t.0.join("profiles/Default");
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(
            p.join("profile.toml"),
            "name = \"Default\"\n[[screen]]\nname = \"Home\"\n\
             [[screen.element]]\nkind = \"button\"\nslot = 0\nsize = 2\nlabel = { text = \"A\" }\n\
             [[screen.element]]\nkind = \"button\"\nslot = 2\nlabel = { text = \"B\" }\n",
        )
        .unwrap();
        let mut doc = Doc::load(&t.0).unwrap();
        assert!(duplicate_element(&mut doc, 0));
        let slots: Vec<(u8, u8)> = doc.placements().iter().map(|p| (p.slot, p.slots)).collect();
        assert_eq!(slots, vec![(0, 2), (2, 1), (3, 2)]);
        assert_eq!(doc.selected, Selection::Element(2));
        assert!(!duplicate_element(&mut doc, 0));
        assert_eq!(doc.placements().len(), 3);
    }

    fn two_profiles() -> (opennexus_pack::TempDir, Doc) {
        let t = opennexus_pack::TempDir::new(&std::env::temp_dir(), "editor-images").unwrap();
        let profile = |name: &str, element: &str| {
            let p = t.0.join("profiles").join(name);
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(
                p.join("profile.toml"),
                format!("name = \"{name}\"\n[[screen]]\nname = \"Home\"\n{element}"),
            )
            .unwrap();
        };
        profile(
            "A",
            "[[screen.element]]\nkind = \"button\"\nicon = { image = \"icon.png\" }\n",
        );
        profile("B", "");
        std::fs::write(t.0.join("profiles/A/icon.png"), b"icon of A").unwrap();
        let doc = Doc::load(&t.0).unwrap();
        (t, doc)
    }

    fn icon(doc: &Doc, i: usize) -> Vec<u8> {
        let path = doc.screen().elements[i].images().next().expect("has an icon");
        std::fs::read(doc.profile().dir.join(path)).unwrap_or_default()
    }

    #[test]
    fn a_saved_button_brings_its_image_to_another_profile() {
        let (t, mut doc) = two_profiles();
        doc.save_button(doc.screen().elements[0].clone());
        doc.select_profile(1);
        let saved = doc.saved_buttons[0].clone();
        assert!(library::place(
            &mut doc,
            library::Target::Add(0),
            saved.clone(),
            ImagesIn::Library
        ));
        assert_eq!(icon(&doc, 0), b"icon of A");

        std::fs::write(t.0.join("profiles/B/icon.png"), b"icon of B").unwrap();
        let drop = Drop::Place { slot: 2, size: 1 };
        canvas::apply_strip_drop(&mut doc, drop, &saved, ImagesIn::Library);
        assert_eq!(icon(&doc, 1), b"icon of A");
        let drop = Drop::Replace { slot: 0, size: 1 };
        canvas::apply_strip_drop(&mut doc, drop, &saved, ImagesIn::Library);
        assert_eq!(icon(&doc, 0), b"icon of A");
        assert_eq!(
            std::fs::read(t.0.join("profiles/B/icon.png")).unwrap(),
            b"icon of B"
        );
        // The copies' images have other names there, but still count as this button.
        assert_eq!(crate::model::screens_with(&doc.lib, &saved), 2);
    }

    #[test]
    fn a_failed_copy_is_reported_and_places_nothing() {
        let (_t, mut doc) = two_profiles();
        doc.save_button(doc.screen().elements[0].clone());
        doc.select_profile(1);
        let dir = doc.profile().dir.clone();
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::write(&dir, b"").unwrap();
        let saved = doc.saved_buttons[0].clone();
        assert!(!library::place(
            &mut doc,
            library::Target::Add(0),
            saved.clone(),
            ImagesIn::Library
        ));
        canvas::apply_strip_drop(
            &mut doc,
            Drop::Place { slot: 1, size: 1 },
            &saved,
            ImagesIn::Library,
        );
        assert!(doc.screen().elements.is_empty());
        assert!(doc.last_error.is_some());
    }
}
