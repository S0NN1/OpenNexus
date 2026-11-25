use super::*;
use crate::action_drafts::{ActionAt, Draft, Drafts};
use crate::actions::{
    Group, Kind, URL_PROMPT, chord_problem, key_combo, media_name, summary, unfinished, url_problem,
};

fn typed_value(s: String) -> toml::Value {
    if let Ok(n) = s.parse() {
        return toml::Value::Integer(n);
    }
    if let Ok(b) = s.parse() {
        return toml::Value::Boolean(b);
    }
    match s.parse::<f64>().map(toml::Value::Float) {
        // Only if it reads back as typed: "1." must not turn into "1.0" under the cursor.
        Ok(f) if f.to_string() == s && s.contains('.') => f,
        _ => toml::Value::String(s),
    }
}

#[cfg(test)]
#[test]
fn typed_settings_keep_their_toml_type() {
    use toml::Value::{Boolean, Float, Integer, String as Text};
    for (typed, want) in [
        ("3", Integer(3)),
        ("true", Boolean(true)),
        ("1.5", Float(1.5)),
        ("-0.25", Float(-0.25)),
        ("1.", Text("1.".into())),
        ("nan", Text("nan".into())),
        ("1.2.3", Text("1.2.3".into())),
    ] {
        assert_eq!(typed_value(typed.into()), want, "{typed}");
    }
}

fn raw_settings(ui: &mut Ui, table: &mut toml::Table) -> bool {
    let mut changed = false;
    let mut remove = None;
    for (k, v) in table.iter_mut() {
        ui.horizontal(|ui| {
            ui.label(k);
            let mut s = match &*v {
                toml::Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            if ui
                .add(egui::TextEdit::singleline(&mut s).desired_width(150.0))
                .changed()
            {
                *v = typed_value(s);
                changed = true;
            }
            if ui::named(
                ui.add(ui::icon_button(ui, "trash", ""))
                    .on_hover_text("Remove setting"),
                "Remove setting",
            )
            .clicked()
            {
                remove = Some(k.clone());
            }
        });
    }
    if let Some(k) = remove {
        table.remove(&k);
        changed = true;
    }
    if ui.button("+ Add setting").clicked() {
        table.insert(
            format!("key{}", table.len() + 1),
            toml::Value::String(String::new()),
        );
        changed = true;
    }
    changed
}

/// A value equal to the plugin's default isn't stored, so the profile keeps only what the
/// person changed.
fn store(table: &mut toml::Table, s: &opennexus_plugin_host::Setting, value: toml::Value) {
    if s.default.as_ref() == Some(&value) {
        table.remove(&s.key);
    } else {
        table.insert(s.key.clone(), value);
    }
}

fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([b(0)?, b(2)?, b(4)?])
}

fn setting_control(
    ui: &mut Ui,
    s: &opennexus_plugin_host::Setting,
    table: &mut toml::Table,
    conns: &std::collections::BTreeMap<String, opennexus_core::Connection>,
) -> bool {
    use opennexus_plugin_host::SettingKind as K;
    let cur = table.get(&s.key).cloned().or_else(|| s.default.clone());
    let mut new: Option<toml::Value> = None;
    let row = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
        ui.horizontal(|ui| {
            ui.label(&s.label);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| add(ui));
        });
    };
    match s.kind {
        K::Switch => {
            let mut on = cur.as_ref().and_then(toml::Value::as_bool).unwrap_or(false);
            row(ui, &mut |ui| {
                if ui::switch(ui, &mut on, &s.label).changed() {
                    new = Some(toml::Value::Boolean(on));
                }
            });
        }
        K::Choice => {
            let value = cur
                .as_ref()
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let shown = s
                .choices
                .iter()
                .find(|c| c.value == value)
                .map_or_else(|| format!("Custom: {value}"), |c| c.label.clone());
            ui.label(&s.label);
            egui::ComboBox::from_id_salt(("setting", &s.key))
                .width(ui.available_width())
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for c in &s.choices {
                        if ui.selectable_label(c.value == value, &c.label).clicked() {
                            new = Some(toml::Value::String(c.value.clone()));
                        }
                    }
                });
        }
        K::Number => {
            let integer = matches!(s.default, Some(toml::Value::Integer(_)));
            let per = if s.unit == "ms" { 1000.0 } else { 1.0 };
            let mut v = match &cur {
                Some(toml::Value::Integer(n)) => *n as f64,
                Some(toml::Value::Float(f)) => *f,
                _ => s.min.unwrap_or(0.0),
            } / per;
            row(ui, &mut |ui| {
                let mut drag = egui::DragValue::new(&mut v)
                    .speed(s.step.unwrap_or(1.0) / per)
                    .range(s.min.unwrap_or(f64::MIN) / per..=s.max.unwrap_or(f64::MAX) / per);
                let unit = if per > 1.0 { "s" } else { s.unit.as_str() };
                if !unit.is_empty() {
                    drag = drag.suffix(format!(" {unit}"));
                }
                if integer && per == 1.0 {
                    drag = drag.fixed_decimals(0);
                }
                if ui.add(drag).changed() {
                    let raw = v * per;
                    new = Some(if integer {
                        toml::Value::Integer(raw.round() as i64)
                    } else {
                        toml::Value::Float(raw)
                    });
                }
            });
        }
        K::Text => {
            let mut text = cur
                .as_ref()
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            ui.label(&s.label);
            if ui
                .add(egui::TextEdit::singleline(&mut text).desired_width(f32::INFINITY))
                .changed()
            {
                new = Some(toml::Value::String(text));
            }
        }
        K::Connection => {
            let value = cur
                .as_ref()
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let kinds: Vec<opennexus_core::ConnectionKind> = opennexus_core::ConnectionKind::ALL
                .into_iter()
                .filter(|k| s.connections.is_empty() || s.connections.iter().any(|x| x == k.as_str()))
                .collect();
            ui.label(&s.label);
            if let Some(c) =
                crate::connections::connection_picker(ui, ("setting", &s.key), conns, &kinds, &value)
            {
                new = Some(toml::Value::String(c));
            }
        }
        K::Color => {
            let value = cur
                .as_ref()
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let is_auto = value == "auto";
            let rgb = parse_hex(&value).unwrap_or([0x0a, 0x84, 0xff]);
            ui.label(&s.label);
            if !is_auto && let Some(Some(c)) = ui::colour_choice(ui, Some(rgb), None) {
                new = Some(toml::Value::String(format!(
                    "#{:02x}{:02x}{:02x}",
                    c[0], c[1], c[2]
                )));
            }
            if let Some(auto_label) = &s.auto {
                let mut on = is_auto;
                ui.horizontal(|ui| {
                    ui::caption(ui, auto_label);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui::switch(ui, &mut on, auto_label).changed() {
                            new = Some(toml::Value::String(if on {
                                "auto".into()
                            } else {
                                format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
                            }));
                        }
                    });
                });
            }
        }
    }
    if !s.help.is_empty() {
        ui::caption(ui, &s.help);
    }
    match new {
        Some(v) => {
            store(table, s, v);
            true
        }
        None => false,
    }
}

pub(super) fn delete_element(doc: &mut Doc, i: usize) {
    let name = crate::model::element_title(&doc.screen().elements[i]);
    doc.edit_screen(|s| {
        Doc::pin_slots(s);
        s.elements.remove(i);
    });
    doc.selected = Selection::None;
    doc.notify(format!("Deleted {name}"));
}

fn change_kind(
    doc: &mut Doc,
    i: usize,
    to_widget: bool,
    manifests: &[(opennexus_plugin_host::Manifest, bool)],
) {
    let first_plugin = manifests
        .first()
        .map(|m| m.0.id.clone())
        .unwrap_or_else(|| "clock".into());
    doc.edit_screen(|s| {
        s.elements[i].kind = if to_widget {
            ElementKind::Widget {
                plugin: first_plugin,
                settings: Default::default(),
            }
        } else {
            ElementKind::Button {
                label: Some(TextSpec {
                    text: "Button".into(),
                    color: Color::WHITE,
                    size: TextSize::M,
                }),
                icon: None,
                background: None,
                accent: None,
                state: None,
            }
        };
        s.elements[i].on_tap = None;
        s.elements[i].on_hold = None;
    });
    doc.notify(if to_widget {
        "Changed to a widget"
    } else {
        "Changed to a button"
    });
}

fn focus_text_id() -> egui::Id {
    egui::Id::unique("inspector-focus-label")
}

type Manifests = [(opennexus_plugin_host::Manifest, bool)];

pub(super) fn inspector(
    ui: &mut Ui,
    drafts: &mut Drafts,
    doc: &mut Doc,
    manifests: Vec<(opennexus_plugin_host::Manifest, bool)>,
    icon_picker: &mut Option<usize>,
    replace: &mut Option<usize>,
) {
    let (backgrounds, widgets): (Vec<_>, Vec<_>) = (
        manifests
            .iter()
            .filter(|(m, _)| m.is_background())
            .cloned()
            .collect(),
        manifests.into_iter().filter(|(m, _)| m.is_widget()).collect(),
    );
    match doc.selected {
        Selection::Element(i) if i < doc.screen().elements.len() => {
            let el = doc.screen().elements[i].clone();
            let selected = Selected {
                i,
                place: doc.placements().iter().find(|p| p.index == i).copied(),
                el: &el,
                manifests: &widgets,
            };
            element_editor(ui, drafts, doc, &selected, icon_picker, replace);
        }
        Selection::Empty(s) => empty_slot(ui, doc, s, &widgets),
        _ => overview(ui, doc, &backgrounds),
    }
}

struct Selected<'a> {
    i: usize,
    el: &'a Element,
    /// `None` when it does not fit on the strip.
    place: Option<opennexus_core::layout::Placement>,
    manifests: &'a Manifests,
}

fn empty_slot(ui: &mut Ui, doc: &mut Doc, s: u8, manifests: &Manifests) {
    ui.label(
        RichText::new(format!("Empty slot {:02}", s + 1))
            .text_style(text::headline())
            .strong(),
    );
    ui.add_space(8.0);
    if ui::primary(ui, "New button").clicked() {
        add_element(doc, s, blank_button());
        ui.ctx().data_mut(|d| d.insert_temp(focus_text_id(), true));
    }
    ui.add_space(8.0);
    ui::caption(ui, "Or add a widget");
    for (m, _) in manifests {
        let fits = m.min_slots <= free_span(doc, s, None);
        let b = ui
            .add_enabled(fits, egui::Button::new(&m.name))
            .on_disabled_hover_text(format!("Needs {} here", ui::plural(m.min_slots, "free slot")));
        if b.clicked() {
            add_element(doc, s, blank_widget(m));
        }
    }
    ui.add_space(8.0);
    ui::caption(
        ui,
        "Or pick a ready-made button from the library below the strip.",
    );
}

fn blank_widget(m: &opennexus_plugin_host::Manifest) -> Element {
    Element {
        slot: None,
        size: m.min_slots.max(1),
        kind: ElementKind::Widget {
            plugin: m.id.clone(),
            settings: Default::default(),
        },
        on_tap: None,
        on_hold: None,
    }
}

fn element_editor(
    ui: &mut Ui,
    drafts: &mut Drafts,
    doc: &mut Doc,
    selected: &Selected,
    icon_picker: &mut Option<usize>,
    replace: &mut Option<usize>,
) {
    let i = selected.i;
    ui.horizontal(|ui| {
        element_title(ui, selected);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            element_menu(ui, doc, selected, replace);
        });
    });
    ui.add_space(8.0);
    if look_or_actions(ui, drafts, doc, i) == 1 {
        actions_fields(ui, drafts, doc, i, selected.el);
        return;
    }
    if let Some(p) = selected.place {
        size_fields(ui, doc, i, p);
    }
    match &selected.el.kind {
        ElementKind::Button {
            label,
            icon,
            background,
            accent,
            state,
        } => {
            button_fields(
                ui,
                doc,
                i,
                label.clone(),
                icon.clone(),
                background.clone(),
                *accent,
                icon_picker,
            );
            live_state_fields(ui, doc, i, state.as_ref());
        }
        ElementKind::Widget { plugin, settings } => widget_fields(ui, doc, selected, plugin, settings),
    }
}

fn element_title(ui: &mut Ui, selected: &Selected) {
    let el = selected.el;
    let kind_name = if matches!(el.kind, ElementKind::Widget { .. }) {
        "Widget"
    } else {
        "Button"
    };
    ui.vertical(|ui| {
        let title = match &el.kind {
            ElementKind::Widget { plugin, .. } => selected
                .manifests
                .iter()
                .find(|(m, _)| &m.id == plugin)
                .map_or_else(|| crate::model::element_title(el), |(m, _)| m.name.clone()),
            _ => crate::model::element_title(el),
        };
        let tape = ui::Tape {
            hue: "tape-neutral",
            size: 16.0,
        };
        let title = tape.fit(ui, &title, 200.0);
        tape.show(ui, &title);
        ui.add_space(2.0);
        match selected.place {
            Some(p) => ui::caption(
                ui,
                format!(
                    "{kind_name} · slot {:02} · {} wide",
                    p.slot + 1,
                    ui::plural(p.slots, "slot")
                ),
            ),
            None => ui::caption(ui, format!("{kind_name} · does not fit on the strip")),
        };
    });
}

fn element_menu(ui: &mut Ui, doc: &mut Doc, selected: &Selected, replace: &mut Option<usize>) {
    let (i, el) = (selected.i, selected.el);
    let menu = ui.menu_image_button(ui::overflow_icon(ui), |ui| {
        if ui
            .add(egui::Button::new("Duplicate").shortcut_text(ui::shortcut("D", false)))
            .on_hover_text("Put a copy in the next free slot")
            .clicked()
        {
            super::duplicate_element(doc, i);
            ui.close();
        }
        if ui
            .button("Replace with…")
            .on_hover_text("Pick a library tile to put here")
            .clicked()
        {
            *replace = Some(i);
            ui.close();
        }
        if matches!(el.kind, ElementKind::Button { .. }) && ui.button("Save to library").clicked() {
            doc.save_button(el.clone());
            ui.close();
        }
        let to_widget = !matches!(el.kind, ElementKind::Widget { .. });
        if ui
            .button(if to_widget {
                "Change to widget"
            } else {
                "Change to button"
            })
            .on_hover_text(if to_widget {
                "Make this slot a blank widget, keeping its place and size"
            } else {
                "Make this slot a blank button, keeping its place and size"
            })
            .clicked()
        {
            change_kind(doc, i, to_widget, selected.manifests);
            ui.close();
        }
        ui.separator();
        let delete_key = if cfg!(target_os = "macos") {
            "⌫"
        } else {
            "Delete"
        };
        if ui
            .add(
                egui::Button::new(RichText::new("Delete").color(col(ui, "danger"))).shortcut_text(delete_key),
            )
            .clicked()
        {
            delete_element(doc, i);
            ui.close();
        }
    });
    ui::named(menu.response, "Element actions");
}

/// Returns the tab shown (0 Look, 1 Actions). An element with an unsaved action edit opens on
/// Actions, where the edit is.
fn look_or_actions(ui: &mut Ui, drafts: &Drafts, doc: &Doc, i: usize) -> usize {
    let tab_id = tab_id();
    let has_draft =
        invalid_draft(drafts, doc, i, false).is_some() || invalid_draft(drafts, doc, i, true).is_some();
    let (tab_for, tab) = ui
        .ctx()
        .data(|d| d.get_temp::<(usize, usize)>(tab_id))
        .unwrap_or((usize::MAX, 0));
    let tab = if tab_for == i { tab } else { usize::from(has_draft) };
    ui.ctx().data_mut(|d| d.insert_temp(tab_id, (i, tab)));
    if let Some(t) = ui::segmented(ui, &["Look", "Actions"], tab, &[]) {
        ui.ctx().data_mut(|d| d.insert_temp(tab_id, (i, t)));
    }
    ui.add_space(6.0);
    tab
}

fn size_fields(ui: &mut Ui, doc: &mut Doc, i: usize, p: opennexus_core::layout::Placement) {
    ui::section(ui, "Size (slots)");
    let max = free_span(doc, p.slot, Some(i));
    let enabled: Vec<bool> = (1..=6).map(|n| n <= max).collect();
    if let Some(k) = ui::segmented(
        ui,
        &["1", "2", "3", "4", "5", "6"],
        usize::from(p.slots) - 1,
        &enabled,
    ) {
        doc.edit_screen(|s| {
            Doc::pin_slots(s);
            s.elements[i].size = k as u8 + 1;
        });
    }
    if max < 6 - p.slot {
        ui::caption(ui, format!("{}–6 would overlap the next element", max + 1));
    }
}

fn live_state_fields(ui: &mut Ui, doc: &mut Doc, i: usize, state: Option<&opennexus_core::LiveState>) {
    ui::section(ui, "Live state");
    let conns = doc.app().connections.clone();
    let id = format!("live-{}-{}-{i}", doc.profile, doc.screen);
    if let Some(new) = crate::connections::live_state(ui, &id, state, &conns) {
        doc.edit_screen(|s| {
            if let ElementKind::Button { state, .. } = &mut s.elements[i].kind {
                *state = new;
            }
        });
    }
}

fn widget_fields(ui: &mut Ui, doc: &mut Doc, selected: &Selected, plugin: &str, settings: &toml::Table) {
    let i = selected.i;
    ui::section(ui, "Widget");
    let manifest = selected
        .manifests
        .iter()
        .find(|(m, _)| m.id == plugin)
        .map(|(m, _)| m);
    let mut chosen = plugin.to_string();
    egui::ComboBox::from_id_salt("plugin")
        .width(ui.available_width())
        .selected_text(manifest.map_or(plugin, |m| m.name.as_str()))
        .show_ui(ui, |ui| {
            for (m, _) in selected.manifests {
                ui.selectable_value(&mut chosen, m.id.clone(), &m.name);
            }
        });
    if chosen != plugin {
        doc.edit_screen(|s| {
            s.elements[i].kind = ElementKind::Widget {
                plugin: chosen,
                settings: Default::default(),
            }
        });
        return;
    }
    let mut table = settings.clone();
    let conns = doc.app().connections.clone();
    let schema = manifest.map(|m| m.settings.as_slice()).unwrap_or_default();
    ui::section(ui, "Settings");
    let changed = if schema.is_empty() {
        raw_settings(ui, &mut table)
    } else {
        schema_settings(ui, i, schema, &mut table, &conns)
    };
    if changed {
        let plugin = plugin.to_string();
        doc.edit_screen(|s| {
            s.elements[i].kind = ElementKind::Widget {
                plugin,
                settings: table,
            }
        });
    }
}

fn schema_settings(
    ui: &mut Ui,
    i: usize,
    schema: &[opennexus_plugin_host::Setting],
    table: &mut toml::Table,
    conns: &std::collections::BTreeMap<String, opennexus_core::Connection>,
) -> bool {
    let mut changed = false;
    for setting in schema {
        changed |= setting_control(ui, setting, table, conns);
        ui.add_space(4.0);
    }
    egui::CollapsingHeader::new(RichText::new("Advanced").text_style(text::caption()))
        .id_salt(("advanced-settings", i))
        .show(ui, |ui| {
            ui::caption(ui, "Every key as stored in the profile.");
            changed |= raw_settings(ui, table);
        });
    changed
}

fn actions_fields(ui: &mut Ui, drafts: &mut Drafts, doc: &mut Doc, i: usize, el: &Element) {
    let names: Vec<String> = doc.profile().screens.iter().map(|s| s.name.clone()).collect();
    let profiles: Vec<String> = doc.lib.profiles.iter().map(|p| p.name.clone()).collect();
    for (title, hold) in [("On tap", false), ("On hold (about 1 s)", true)] {
        let cur = if hold {
            el.on_hold.clone()
        } else {
            el.on_tap.clone()
        };
        ui::caption(ui, title);
        let at = ActionAt {
            profile: doc.profile,
            screen: doc.screen,
            element: i,
            hold,
        };
        let conns = doc.app().connections.clone();
        if let Some(new) = action_editor(ui, drafts, at, cur.clone(), &names, &profiles, &conns)
            && new != cur
        {
            doc.edit_screen(|s| {
                if hold {
                    s.elements[i].on_hold = new;
                } else {
                    s.elements[i].on_tap = new;
                }
            });
        }
        ui.add_space(4.0);
    }
}

pub(super) fn inspector_footer(ui: &mut Ui, drafts: &Drafts, doc: &Doc, daemon: &crate::daemon::Daemon) {
    let Selection::Element(i) = doc.selected else {
        return;
    };
    let draft = invalid_draft(drafts, doc, i, false);
    if let Some(why) = &draft {
        ui.label(
            RichText::new(format!("Not saved yet: {why}"))
                .text_style(text::caption())
                .color(col(ui, "warning")),
        );
    }
    let Some(a) = doc.screen().elements.get(i).and_then(|e| e.on_tap.clone()) else {
        if draft.is_some() {
            ui.add_enabled(false, ui::icon_button(ui, "player-play", "Run tap action"));
            return;
        }
        let on_actions = ui
            .ctx()
            .data(|d| d.get_temp::<(usize, usize)>(tab_id()))
            .is_some_and(|(e, t)| e == i && t == 1);
        ui::caption(
            ui,
            if on_actions {
                "Pick an action under On tap to try it here."
            } else {
                "Give it a tap action under Actions to try it here."
            },
        );
        return;
    };
    // The service runs the action on this computer, so only the service has to be running, not a strip.
    if let Some(why) = unfinished(&a) {
        ui::caption(ui, format!("The tap action isn't finished: {why}"));
        ui.add_enabled(false, ui::icon_button(ui, "player-play", "Run tap action"));
        return;
    }
    let running = daemon.state().status.is_some();
    let at = ActionAt {
        profile: doc.profile,
        screen: doc.screen,
        element: i,
        hold: false,
    };
    let typing = drafts.editing(focused(ui.ctx())) == Some(at);
    ui::caption(
        ui,
        if typing && draft.is_none() {
            format!(
                "Saves when you press Enter or leave the field · now: {}",
                summary(&a)
            )
        } else if draft.is_some() {
            format!("Run uses the saved one: {}", summary(&a))
        } else {
            format!("Tap: {}", summary(&a))
        },
    );
    let test = if running {
        ui.add(ui::primary_icon_button(ui, "player-play", "Run tap action"))
    } else {
        ui.add_enabled(false, ui::icon_button(ui, "player-play", "Run tap action"))
    };
    let test = if running {
        test.on_hover_text("Runs it now on this computer, as if the strip button were tapped")
    } else {
        test.on_disabled_hover_text("Start the OpenNexus service to run actions")
    };
    if test.clicked() {
        daemon.send(Request::TestAction { action: a.clone() });
        // Read the time first: `ui.input` inside `data_mut` locks the context twice and hangs the app.
        let now = ui.input(|t| t.time);
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::unique("ran-tap"), (i, now)));
    }
    if let Some((j, at)) = ui
        .ctx()
        .data(|d| d.get_temp::<(usize, f64)>(egui::Id::unique("ran-tap")))
        && j == i
        && ui.input(|t| t.time) - at < 3.0
    {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(500));
        // The service answers before it runs the action, so this can't say that it worked.
        match daemon.state().error {
            Some(e) => problem(ui, format!("The OpenNexus service said: {e}")),
            None => {
                ui::caption(ui, format!("Sent to OpenNexus: {}", summary(&a)));
            }
        }
    } else {
        // Keeps the button from moving when this line fills.
        ui::caption(ui, " ");
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn button_fields(
    ui: &mut Ui,
    doc: &mut Doc,
    i: usize,
    label: Option<TextSpec>,
    icon: Option<IconSpec>,
    background: Option<Background>,
    accent: Option<Color>,
    icon_picker: &mut Option<usize>,
) {
    ui::section(ui, "Text");
    let mut l = label.clone().unwrap_or(TextSpec {
        text: String::new(),
        color: Color::WHITE,
        size: TextSize::M,
    });
    let text = ui.add(egui::TextEdit::singleline(&mut l.text).desired_width(f32::INFINITY));
    if ui
        .ctx()
        .data_mut(|d| d.remove_temp::<bool>(focus_text_id()))
        .unwrap_or(false)
    {
        text.request_focus();
    }
    let mut changed = text.changed();
    const SIZES: [TextSize; 5] = [TextSize::Xs, TextSize::S, TextSize::M, TextSize::L, TextSize::Xl];
    let mut si = SIZES.iter().position(|s| *s == l.size).unwrap_or(2);
    ui.horizontal(|ui| {
        ui.label("Text size");
        if ui
            .add(ui::Neutral(egui::Slider::new(&mut si, 0..=4).show_value(false)))
            .changed()
        {
            l.size = SIZES[si];
            changed = true;
        }
        ui.label(format!("{} px", l.size.text_px()));
    });
    if changed {
        let new = (!l.text.is_empty()).then_some(l);
        doc.edit_screen(|s| {
            if let ElementKind::Button { label, .. } = &mut s.elements[i].kind {
                *label = new;
            }
        });
    }

    ui::section(ui, "Icon");
    ui.horizontal(|ui| {
        let name = icon.as_ref().map_or_else(
            || "None".to_string(),
            |ic| match opennexus_icons::pack_id(&ic.image) {
                Some(id) => opennexus_icons::ICONS
                    .iter()
                    .find(|x| x.0 == id)
                    .map_or(id.to_string(), |x| x.1.to_string()),
                None => ic.image.display().to_string(),
            },
        );
        ui.label(name);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon.is_some() && ui.button("Remove").clicked() {
                doc.edit_screen(|s| {
                    if let ElementKind::Button { icon, .. } = &mut s.elements[i].kind {
                        *icon = None;
                    }
                });
            }
            if ui.button("Change…").clicked() {
                *icon_picker = Some(i);
            }
        });
    });
    if let Some(ic) = &icon {
        let mut si = SIZES.iter().position(|s| *s == ic.size).unwrap_or(2);
        ui.horizontal(|ui| {
            ui.label("Icon size");
            if ui
                .add(ui::Neutral(egui::Slider::new(&mut si, 0..=4).show_value(false)))
                .changed()
            {
                doc.edit_screen(|s| {
                    if let ElementKind::Button { icon: Some(ic), .. } = &mut s.elements[i].kind {
                        ic.size = SIZES[si];
                    }
                });
            }
            ui.label(format!("{} px", SIZES[si].icon_px()));
        });
    }

    ui::section(ui, "Accent colour");
    ui::caption(ui, "The outline on the strip, and the fill while pressed");
    let current = accent.map(|c| [c.0[0], c.0[1], c.0[2]]);
    if let Some(choice) = ui::colour_choice(ui, current, Some("No colour")) {
        doc.edit_screen(|s| {
            if let ElementKind::Button { accent, .. } = &mut s.elements[i].kind {
                *accent = choice.map(|[r, g, b]| Color::rgb(r, g, b));
            }
        });
    }
    ui.horizontal(|ui| {
        let has_img = background.as_ref().and_then(|b| b.image.as_ref()).is_some();
        if ui
            .button(if has_img { "Change image…" } else { "Image…" })
            .clicked()
        {
            open_image_dialog(ui.ctx(), egui::Id::unique(("button image dialog", i)));
        }
        if let Some(rel) = take_into_profile(doc, egui::Id::unique(("button image dialog", i))) {
            doc.edit_screen(|s| {
                if let ElementKind::Button { background, .. } = &mut s.elements[i].kind {
                    background.get_or_insert_with(Background::default).image = Some(rel);
                }
            });
        }
        if has_img && ui.button("Remove image").clicked() {
            doc.edit_screen(|s| {
                if let ElementKind::Button { background, .. } = &mut s.elements[i].kind
                    && let Some(b) = background
                {
                    b.image = None;
                }
            });
        }
    });

    ui::section(ui, "Opacity");
    let own = background.as_ref().and_then(|b| b.opacity);
    let screen_default = doc.screen().button_opacity;
    if let Some(new) = opacity_slider(ui, own.or(screen_default)) {
        doc.edit_screen(|s| {
            if let ElementKind::Button { background, .. } = &mut s.elements[i].kind {
                background.get_or_insert_with(Background::default).opacity = Some(new);
            }
        });
    }
    if own.is_some() {
        ui.horizontal(|ui| {
            ui::caption(ui, "Set on this button");
            if ui.button("Use the screen's").clicked() {
                doc.edit_screen(|s| {
                    if let ElementKind::Button { background, .. } = &mut s.elements[i].kind
                        && let Some(b) = background
                    {
                        b.opacity = None;
                    }
                });
            }
        });
    } else {
        ui::caption(ui, "The screen's default; the outline, text and icon stay solid");
    }
}

/// Takes and returns an opacity from 0 to 1, shown in percent; `None` shows as 100 %.
pub(super) fn opacity_slider(ui: &mut Ui, current: Option<f32>) -> Option<f32> {
    let mut pct = (opennexus_core::config::opacity(current) * 100.0).round() as u8;
    let changed = ui
        .add(ui::Neutral(
            egui::Slider::new(&mut pct, 0..=100).suffix(" %").step_by(5.0),
        ))
        .changed();
    changed.then(|| f32::from(pct) / 100.0)
}

pub(super) fn open_image_dialog(ctx: &egui::Context, key: egui::Id) {
    open_file_dialog(ctx, key, "PNG image", &["png"]);
}

fn open_file_dialog(ctx: &egui::Context, key: egui::Id, kind: &str, exts: &[&str]) {
    let kind = kind.to_owned();
    let exts: Vec<String> = exts.iter().map(|e| e.to_string()).collect();
    crate::dialog::open(ctx, key, move || {
        rfd::FileDialog::new().add_filter(kind, &exts).pick_file()
    });
}

/// The picked file's copy, as a path relative to the profile folder. `None` until one is
/// picked, or if it can't be copied (`last_error` says why).
pub(super) fn take_into_profile(doc: &mut Doc, key: egui::Id) -> Option<std::path::PathBuf> {
    let src = crate::dialog::take(key)?;
    doc.add_image(&src)
}

/// `None` when nothing changed; `Some(None)` when the action was removed.
pub(super) fn action_editor(
    ui: &mut Ui,
    drafts: &mut Drafts,
    at: ActionAt,
    cur: Option<Action>,
    screens: &[String],
    profiles: &[String],
    conns: &std::collections::BTreeMap<String, opennexus_core::Connection>,
) -> Option<Option<Action>> {
    let id = &action_id(at);
    let shown = drafts.shown(at, &cur);
    let shown_kind = shown.as_ref().map(Kind::of);
    let mut out = None;
    egui::Frame::new().inner_margin(Margin::ZERO).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let mut k = shown_kind;
        egui::ComboBox::from_id_salt(format!("{id}-kind"))
            .width(ui.available_width())
            // egui's default 200 pt list can open with the current choice scrolled out of view.
            .height(560.0)
            .selected_text(k.map_or("None", Kind::label))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut k, None, "None");
                for group in Group::ALL {
                    ui.separator();
                    ui::caption(ui, group.title());
                    for j in Kind::all().filter(|j| j.group() == group) {
                        ui.selectable_value(&mut k, Some(j), j.label());
                    }
                }
            });
        if k != shown_kind {
            out = drafts.choose(at, &cur, k, conns);
            return;
        }
        match shown.clone() {
            Some(Action::Screen { target, direction }) | Some(Action::Profile { target, direction }) => {
                let is_screen = matches!(shown, Some(Action::Screen { .. }));
                let list = if is_screen { screens } else { profiles };
                let mut choice = target.clone().unwrap_or_else(|| {
                    if direction == Some(Direction::Prev) {
                        "‹ Previous".into()
                    } else {
                        "Next ›".into()
                    }
                });
                let before = choice.clone();
                egui::ComboBox::from_id_salt(format!("{id}-target"))
                    .width(ui.available_width())
                    .selected_text(&choice)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut choice, "Next ›".to_string(), "Next ›");
                        ui.selectable_value(&mut choice, "‹ Previous".to_string(), "‹ Previous");
                        for n in list {
                            ui.selectable_value(&mut choice, n.clone(), n);
                        }
                    });
                if choice != before {
                    let (target, direction) = match choice.as_str() {
                        "Next ›" => (None, Some(Direction::Next)),
                        "‹ Previous" => (None, Some(Direction::Prev)),
                        _ => (Some(choice), None),
                    };
                    out = Some(Some(if is_screen {
                        Action::Screen { target, direction }
                    } else {
                        Action::Profile { target, direction }
                    }));
                }
            }
            Some(Action::Media { key }) => {
                let mut k2 = key;
                egui::ComboBox::from_id_salt(format!("{id}-media"))
                    .width(ui.available_width())
                    // egui's default 200 pt list cuts off the last of the six keys.
                    .height(300.0)
                    .selected_text(media_name(k2))
                    .show_ui(ui, |ui| {
                        for m in [
                            MediaKey::PlayPause,
                            MediaKey::Next,
                            MediaKey::Prev,
                            MediaKey::VolumeUp,
                            MediaKey::VolumeDown,
                            MediaKey::Mute,
                        ] {
                            ui.selectable_value(&mut k2, m, media_name(m));
                        }
                    });
                if k2 != key {
                    out = Some(Some(Action::Media { key: k2 }));
                }
            }
            Some(Action::Keys { .. }) => {
                if let Some(keys) = keys_field(ui, drafts, at, &cur) {
                    out = Some(Some(Action::Keys { keys }));
                }
            }
            Some(Action::Url { .. }) => {
                let (mut url, touched) = drafts.text(at, &cur);
                let field = ui.add(
                    egui::TextEdit::singleline(&mut url)
                        .hint_text("https://example.com")
                        .desired_width(f32::INFINITY),
                );
                if field.changed() {
                    drafts.type_text(at, &cur, &url, field.id.value());
                }
                match url_problem(&url) {
                    Some(e) if touched => {
                        field_problem(ui, field.rect);
                        problem(ui, e);
                    }
                    Some(_) => {
                        ui::caption(ui, URL_PROMPT);
                    }
                    None => {}
                }
            }
            Some(Action::Launch { args, .. }) => {
                let (mut command, _) = drafts.text(at, &cur);
                ui.horizontal(|ui| {
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut command)
                            .hint_text("spotify")
                            .desired_width(170.0),
                    );
                    if field.changed() {
                        drafts.type_text(at, &cur, &command, field.id.value());
                    }
                    let browse = ui
                        .add(ui::icon_button(ui, "folder", ""))
                        .on_hover_text("Choose a program");
                    let dialog = egui::Id::unique(("launch program dialog", id));
                    if ui::named(browse, "Choose a program").clicked() {
                        crate::dialog::open(ui.ctx(), dialog, || rfd::FileDialog::new().pick_file());
                    }
                    if let Some(p) = crate::dialog::take(dialog) {
                        out = Some(Some(Action::Launch {
                            command: p.display().to_string(),
                            args: args.clone(),
                        }));
                    }
                });
                ui::caption(
                    ui,
                    "An app's name (spotify, obs) or a program you choose with the folder.",
                );
            }
            Some(
                a @ (Action::Http { .. }
                | Action::Mqtt { .. }
                | Action::Websocket { .. }
                | Action::Obs { .. }
                | Action::HomeAssistant { .. }),
            ) => {
                if let Some(new) = crate::connections::action_fields(ui, id, &a, conns) {
                    out = Some(Some(new));
                }
            }
            Some(Action::Brightness { mut value }) => {
                if ui
                    .add(ui::Neutral(egui::Slider::new(&mut value, 0..=100).suffix(" %")))
                    .changed()
                {
                    out = Some(Some(Action::Brightness { value }));
                }
            }
            None => {}
        }
    });
    out
}

fn problem(ui: &mut Ui, msg: impl Into<String>) {
    ui.label(
        RichText::new(msg.into())
            .text_style(text::caption())
            .color(col(ui, "danger")),
    );
}

/// `None` for a key the service can't press, and for "+", which separates a chord's names.
fn chord_key(key: egui::Key) -> Option<String> {
    use egui::Key as K;
    Some(match key {
        K::ArrowUp => "up".into(),
        K::ArrowDown => "down".into(),
        K::ArrowLeft => "left".into(),
        K::ArrowRight => "right".into(),
        K::Minus => "-".into(),
        K::Plus => return None,
        k => {
            let sym = k.symbol_or_name();
            let name = if sym.chars().count() == 1 { sym } else { k.name() };
            let name = name.to_ascii_lowercase();
            chord_problem(&name).is_none().then_some(name)?
        }
    })
}

fn chord_mods(m: egui::Modifiers) -> Vec<&'static str> {
    let mut v = Vec::new();
    // egui's `command` is ⌘ on macOS but Ctrl elsewhere, which `ctrl` already covers.
    if m.ctrl {
        v.push("ctrl");
    }
    if m.alt {
        v.push("alt");
    }
    if m.shift {
        v.push("shift");
    }
    if m.mac_cmd {
        v.push("cmd");
    }
    v
}

fn keys_field(ui: &mut Ui, drafts: &mut Drafts, at: ActionAt, saved: &Option<Action>) -> Option<String> {
    let id = &action_id(at);
    let (mut keys, _) = drafts.text(at, saved);
    let rec_id = egui::Id::unique((id, "recording"));
    let listening = ui.ctx().data(|d| d.get_temp::<egui::Id>(rec_id));
    let mut recording = listening.is_some();
    let mut out = None;
    if let Some(button_id) = listening {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                button_id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            )
        });
        let got = ui.input_mut(|i| {
            let mut got = None;
            i.events.retain(|e| match e {
                egui::Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } => {
                    if *pressed && got.is_none() {
                        got = Some((*key, *modifiers));
                    }
                    false
                }
                _ => true,
            });
            got
        });
        match got {
            Some((egui::Key::Escape, m)) if m.is_none() => recording = false,
            Some((k, m)) => {
                if let Some(name) = chord_key(k) {
                    let mut parts = chord_mods(m);
                    parts.push(&name);
                    keys = parts.join("+");
                    out = Some(keys.clone());
                    recording = false;
                }
            }
            None => {}
        }
    }
    let (record_id, field) = ui
        .horizontal(|ui| {
            let record = if recording {
                ui::primary(ui, "Press keys…")
            } else {
                ui.add(ui::icon_button(ui, "keyboard", "Record"))
            };
            if record.clicked() {
                recording = !recording;
            }
            if recording {
                if listening.is_some() && ui.memory(|m| m.focused().is_some_and(|f| f != record.id)) {
                    recording = false;
                } else {
                    record.request_focus();
                }
            }
            let record_id = record.id;
            ui::named(record, "Record key combination");
            let field = ui.add(
                egui::TextEdit::singleline(&mut keys)
                    .hint_text("e.g. ctrl+shift+m")
                    .desired_width(f32::INFINITY),
            );
            if field.changed() {
                drafts.type_text(at, saved, &keys, field.id.value());
            }
            (record_id, field.rect)
        })
        .inner;
    // A button that keeps focus looks pressed.
    if listening.is_some() && !recording {
        ui.memory_mut(|m| m.surrender_focus(record_id));
    }
    ui.ctx().data_mut(|d| {
        if recording {
            d.insert_temp(rec_id, record_id);
        } else {
            d.remove::<egui::Id>(rec_id);
        }
    });
    if recording {
        ui::caption(ui, "Press the combination on your keyboard · Esc cancels");
    } else if keys.trim().is_empty() {
        ui::caption(ui, "Press Record, then the key combination");
    } else if let Some(e) = chord_problem(&keys) {
        field_problem(ui, field);
        problem(ui, e);
    } else {
        ui::caption(ui, format!("Presses {}", key_combo(&keys)));
    }
    out
}

fn field_problem(ui: &Ui, field: egui::Rect) {
    ui.painter().rect_stroke(
        field,
        es::radius("sm"),
        Stroke::new(1.5, col(ui, "danger")),
        egui::StrokeKind::Inside,
    );
}

fn overview(ui: &mut Ui, doc: &mut Doc, manifests: &[(opennexus_plugin_host::Manifest, bool)]) {
    let p = doc.profile();
    let screen = doc.screen();
    ui::Tape {
        hue: "tape-neutral",
        size: 16.0,
    }
    .show(ui, &screen.name);
    ui.add_space(2.0);
    ui::caption(
        ui,
        format!(
            "Screen {} of {} · {} · profile {}",
            doc.screen + 1,
            p.screens.len(),
            ui::plural(screen.elements.len(), "element"),
            p.name
        ),
    );
    let point = |ui: &mut Ui, s: &str| {
        ui.add(egui::Label::new(RichText::new(s).text_style(text::callout())).wrap());
        ui.add_space(4.0);
    };
    ui.add_space(12.0);
    ui::section(ui, "Start here");
    point(
        ui,
        "Click an element on the strip to change it, or a free slot to add one.",
    );
    point(ui, "Or drag a button or widget from the library onto the strip.");
    point(
        ui,
        "Changes save as you go, and the real strip follows while Live on device is on.",
    );
    ui.add_space(8.0);
    ui::section(ui, "How the strip works");
    point(
        ui,
        "Tap a button to run its tap action; hold it about 1 s for its hold action.",
    );
    point(
        ui,
        "Screens are the strip's pages: swipe the strip, or give a button Switch screen. The dots under the strip show which page is on.",
    );
    point(
        ui,
        "A profile is a set of screens. Pick one in the sidebar, or let an app switch it (Device page).",
    );
    ui.add_space(8.0);
    screen_look(ui, doc, manifests);
}

fn screen_look(ui: &mut Ui, doc: &mut Doc, backgrounds: &[(opennexus_plugin_host::Manifest, bool)]) {
    let bg = doc.screen().background.clone();
    ui::section(ui, "Background");
    ui::caption(ui, "Behind every element of this screen");
    let current = bg.color.map(|c| [c.0[0], c.0[1], c.0[2]]);
    if let Some(choice) = ui::colour_choice(ui, current, Some("Theme default")) {
        doc.edit_screen(|s| s.background.color = choice.map(|[r, g, b]| Color::rgb(r, g, b)));
    }
    ui.horizontal(|ui| {
        let has = bg.image.is_some();
        if ui
            .button(if has {
                "Change image…"
            } else {
                "Image or animation…"
            })
            .on_hover_text("PNG, or an animated GIF, APNG or WebP")
            .clicked()
        {
            open_file_dialog(
                ui.ctx(),
                egui::Id::unique("screen background dialog"),
                "Image or animation",
                opennexus_render::backdrop::EXTENSIONS,
            );
        }
        if let Some(rel) = take_into_profile(doc, egui::Id::unique("screen background dialog")) {
            doc.edit_screen(|s| s.background.image = Some(rel));
        }
        if has && ui.button("Remove image").clicked() {
            doc.edit_screen(|s| s.background.image = None);
        }
    });
    if let Some(rel) = &bg.image {
        let path = doc.profile().dir.join(rel);
        let name = rel.display().to_string();
        match backdrop_info(ui, &path) {
            Ok(i) if i.over_limit => ui::notice(ui, "warning", |ui| {
                ui.label(RichText::new(format!("{name} is too long to animate")).strong());
                ui::caption(
                    ui,
                    format!(
                        "Only its first frame shows. An animated background can have up to {} frames (about {:.1} s at 30 fps).",
                        opennexus_render::backdrop::MAX_FRAMES,
                        opennexus_render::backdrop::MAX_FRAMES as f32 / 30.0
                    ),
                );
            }),
            Ok(i) if i.frames > 1 => {
                ui::caption(
                    ui,
                    format!(
                        "{name} · animated, {} frames, {:.1} s loop",
                        i.frames,
                        i.duration.as_secs_f32()
                    ),
                );
            }
            Ok(_) => {
                ui::caption(ui, name);
            }
            Err(e) => ui::notice(ui, "warning", |ui| {
                ui.label(RichText::new(format!("Can't read {name}")).strong());
                ui::caption(ui, e);
            }),
        }
    }

    ui::section(ui, "Background plugin");
    ui::caption(ui, "Draws over the colour and image, under the elements");
    let manifest = bg
        .plugin
        .as_ref()
        .and_then(|id| backgrounds.iter().find(|(m, _)| &m.id == id).map(|(m, _)| m));
    let shown = match (&bg.plugin, manifest) {
        (None, _) => "None".to_string(),
        (Some(_), Some(m)) => m.name.clone(),
        (Some(id), None) => format!("{id} (not installed)"),
    };
    let mut chosen = bg.plugin.clone();
    egui::ComboBox::from_id_salt("background-plugin")
        .width(ui.available_width())
        .selected_text(shown)
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut chosen, None, "None");
            for (m, _) in backgrounds {
                ui.selectable_value(&mut chosen, Some(m.id.clone()), &m.name);
            }
        });
    if chosen != bg.plugin {
        doc.edit_screen(|s| {
            s.background.plugin = chosen;
            s.background.settings = Default::default();
        });
    } else if let Some(m) = manifest {
        let mut table = bg.settings.clone();
        let mut changed = false;
        if m.settings.is_empty() {
            changed |= raw_settings(ui, &mut table);
        } else {
            for setting in &m.settings {
                changed |= setting_control(ui, setting, &mut table, &doc.app().connections);
                ui.add_space(4.0);
            }
        }
        if changed {
            doc.edit_screen(|s| s.background.settings = table);
        }
    }
    if backgrounds.is_empty() {
        ui::caption(ui, "No background plugins are installed.");
    }

    ui::section(ui, "Button opacity");
    ui::caption(
        ui,
        "How solid this screen's buttons and widget boxes are; lower lets the background show through. A button can set its own.",
    );
    if let Some(new) = opacity_slider(ui, doc.screen().button_opacity) {
        doc.edit_screen(|s| s.button_opacity = (new < 1.0).then_some(new));
    }
}

fn backdrop_info(ui: &Ui, path: &std::path::Path) -> Result<opennexus_render::backdrop::Info, String> {
    type Cached = (
        Option<std::time::SystemTime>,
        Result<opennexus_render::backdrop::Info, String>,
    );
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let id = egui::Id::unique(("backdrop-info", path));
    if let Some((t, r)) = ui.ctx().data(|d| d.get_temp::<Cached>(id))
        && t == mtime
    {
        return r;
    }
    let r = opennexus_render::backdrop::info(path);
    ui.ctx()
        .data_mut(|d| d.insert_temp::<Cached>(id, (mtime, r.clone())));
    r
}

fn action_id(at: ActionAt) -> String {
    format!("act{}-{}-{}-{}", at.profile, at.screen, at.element, at.hold)
}

fn invalid_draft(drafts: &Drafts, doc: &Doc, i: usize, hold: bool) -> Option<String> {
    let el = doc.screen().elements.get(i)?;
    let saved = if hold { &el.on_hold } else { &el.on_tap };
    let at = ActionAt {
        profile: doc.profile,
        screen: doc.screen,
        element: i,
        hold,
    };
    drafts.problem(at, saved)
}

pub(crate) fn focused(ctx: &egui::Context) -> Option<u64> {
    ctx.memory(|m| m.focused()).map(|id| id.value())
}

pub(crate) fn show_draft(ctx: &egui::Context, doc: &mut Doc, d: &Draft) {
    if doc.profile != d.at.profile {
        doc.select_profile(d.at.profile);
    }
    if doc.screen != d.at.screen {
        doc.select_screen(d.at.screen);
    }
    doc.selected = Selection::Element(d.at.element);
    ctx.data_mut(|m| m.insert_temp(tab_id(), (d.at.element, 1usize)));
}

/// Holds `(element, tab)`: a tab sticks only to the element it was chosen on.
fn tab_id() -> egui::Id {
    egui::Id::unique("inspector-tab")
}

#[cfg(test)]
mod chord_tests {
    use super::*;

    #[test]
    fn every_recorded_key_can_be_pressed() {
        let recorded: Vec<String> = egui::Key::ALL.iter().filter_map(|k| chord_key(*k)).collect();
        for name in &recorded {
            assert_eq!(
                chord_problem(&format!("ctrl+alt+shift+cmd+{name}")),
                None,
                "{name}"
            );
        }
        for (key, name) in [
            (egui::Key::ArrowUp, Some("up")),
            (egui::Key::Minus, Some("-")),
            (egui::Key::Comma, Some(",")),
            (egui::Key::OpenBracket, Some("[")),
            (egui::Key::Num7, Some("7")),
            (egui::Key::M, Some("m")),
            (egui::Key::F12, Some("f12")),
            (egui::Key::Enter, Some("enter")),
            (egui::Key::Escape, Some("escape")),
            (egui::Key::Space, Some("space")),
            (egui::Key::PageDown, Some("pagedown")),
            (egui::Key::Delete, Some("delete")),
            (egui::Key::Plus, None),
            (egui::Key::F13, None),
            (egui::Key::Insert, None),
            (egui::Key::Quote, None),
        ] {
            assert_eq!(chord_key(key).as_deref(), name, "{key:?}");
        }
        assert_eq!(recorded.len(), 78);
    }
}
