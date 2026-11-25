use std::path::Path;

use egui::{RichText, Ui};
use opennexus_ipc::Request;
use opennexus_pack as install;
use opennexus_plugin_host::{Capability, FUEL_PER_CALL, MEMORY_LIMIT};
use opennexus_theme::egui_style::text;

use crate::app::App;
use crate::daemon::Daemon;
use crate::doc::Doc;
use crate::preview::Preview;
use crate::ui::{self, col};

#[derive(Debug, Default)]
pub struct State {
    selected: Option<String>,
    confirm_remove: Option<String>,
    /// (colour token, text).
    msg: Option<(&'static str, String)>,
}

fn install_from(st: &mut State, doc: &Doc, preview: &mut Preview, daemon: &Daemon, src: &Path) {
    let bundled: Vec<String> = preview
        .manifests()
        .into_iter()
        .filter(|(_, b)| *b)
        .map(|(m, _)| m.id)
        .collect();
    let reserved: Vec<&str> = bundled.iter().map(String::as_str).collect();
    st.msg = Some(
        match install::install(src, &doc.root.join("plugins"), &reserved) {
            Ok(i) => {
                preview.rescan_plugins();
                daemon.send(Request::Reload);
                st.selected = Some(i.manifest.id.clone());
                let what = match i.replaced {
                    Some(old) if old != i.manifest.version => {
                        format!("Updated {} from {old} to {}", i.manifest.name, i.manifest.version)
                    }
                    Some(_) => format!("Reinstalled {} {}", i.manifest.name, i.manifest.version),
                    None => format!("Installed {} {}", i.manifest.name, i.manifest.version),
                };
                let note = if i.manifest.capabilities.is_empty() {
                    String::new()
                } else {
                    ". It has no access until you grant its capabilities below".into()
                };
                ("success", format!("{what}{note}."))
            }
            Err(e) => (
                "danger",
                format!(
                    "Couldn't install {}: {e}. Check that it is an OpenNexus plugin (.onx file or a folder with plugin.toml).",
                    src.file_name()
                        .map_or_else(|| src.display().to_string(), |n| n.to_string_lossy().into_owned())
                ),
            ),
        },
    );
}

fn cap_description(c: Capability) -> &'static str {
    match c {
        Capability::Clock => "Read the local date and time",
        Capability::Sensors => "CPU, memory and GPU usage and temperatures",
        Capability::Media => "Now-playing info and play/pause/next/previous",
        Capability::Http => "Web requests to the hosts it lists, and on connections you pick for it",
        Capability::Actions => "Reserved: trigger OpenNexus actions",
        Capability::Mqtt => "MQTT messages on connections you pick, within the topics it lists",
        Capability::Websocket => {
            "WebSockets to the hosts it lists, and to connections you pick (WebSocket, OBS, Home Assistant)"
        }
    }
}

fn plugin_row(
    ui: &mut Ui,
    m: &opennexus_plugin_host::Manifest,
    bundled: bool,
    selected: bool,
    status: Option<(&str, &str)>,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), egui::Sense::click());
    ui::a11y(ui, &resp, egui::Role::Tab, &m.name, Some(selected));
    let fill = if selected {
        col(ui, "bg-selected")
    } else if resp.hovered() {
        col(ui, "bg-control-hover")
    } else {
        egui::Color32::TRANSPARENT
    };
    let r = opennexus_theme::egui_style::radius("md");
    ui.painter().rect_filled(rect, r, fill);
    let p = ui.painter();
    p.text(
        rect.min + egui::vec2(12.0, 15.0),
        egui::Align2::LEFT_CENTER,
        &m.name,
        egui::FontId::new(13.0, opennexus_theme::egui_style::semibold()),
        col(ui, "text-primary"),
    );
    p.text(
        rect.min + egui::vec2(12.0, 32.0),
        egui::Align2::LEFT_CENTER,
        format!(
            "{} · {}{}",
            m.version,
            if bundled { "built-in" } else { "third-party" },
            match (m.is_widget(), m.is_background()) {
                (true, true) => " · widget and background",
                (false, true) => " · background",
                _ => "",
            }
        ),
        egui::FontId::proportional(11.0),
        col(ui, "text-secondary"),
    );
    if let Some((label, kind)) = status {
        let c = col(ui, kind);
        let galley = p.layout_no_wrap(label.to_string(), egui::FontId::proportional(11.0), c);
        let w = galley.size().x + 22.0;
        let pill = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 12.0 - w / 2.0, rect.center().y),
            egui::vec2(w, 20.0),
        );
        p.rect_filled(pill, 10.0, c.gamma_multiply(0.14));
        p.circle_filled(egui::pos2(pill.left() + 9.0, pill.center().y), 3.0, c);
        p.galley(
            egui::pos2(pill.left() + 15.0, pill.center().y - galley.size().y / 2.0),
            galley,
            c,
        );
    }
    resp
}

type CapMap = std::collections::BTreeMap<String, Vec<String>>;

struct Overview {
    manifests: Vec<(opennexus_plugin_host::Manifest, bool)>,
    grants: CapMap,
    denied: CapMap,
    uses: std::collections::HashMap<String, usize>,
}

impl Overview {
    fn new(doc: &Doc, preview: &Preview) -> Self {
        let manifests = preview.manifests();
        let uses = manifests
            .iter()
            .map(|(m, _)| (m.id.clone(), crate::model::widget_uses(&doc.lib, &m.id)))
            .collect();
        Self {
            manifests,
            grants: doc.app().grants.clone(),
            denied: doc.app().denied.clone(),
            uses,
        }
    }

    fn uses(&self, id: &str) -> usize {
        self.uses.get(id).copied().unwrap_or(0)
    }

    fn pending(&self, m: &opennexus_plugin_host::Manifest, bundled: bool) -> Vec<&'static str> {
        if bundled {
            return Vec::new();
        }
        let listed = |map: &CapMap, cap: &str| map.get(&m.id).is_some_and(|v| v.iter().any(|c| c == cap));
        m.capabilities
            .iter()
            .map(|c| c.name())
            .filter(|c| !listed(&self.grants, c) && !listed(&self.denied, c))
            .collect()
    }

    fn status(
        &self,
        m: &opennexus_plugin_host::Manifest,
        bundled: bool,
    ) -> Option<(&'static str, &'static str)> {
        if !self.pending(m, bundled).is_empty() {
            Some(("Needs access", "warning"))
        } else if self.uses(&m.id) > 0 {
            Some(("In use", "success"))
        } else {
            None
        }
    }
}

#[derive(Default)]
struct DetailOutcome {
    remove: Option<String>,
    /// New (granted, denied) capability lists.
    access: Option<(Vec<String>, Vec<String>)>,
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let App {
        doc,
        preview,
        daemon,
        plugins: st,
        ..
    } = app;
    let (Ok(doc), Some(preview)) = (doc.as_mut(), preview.as_mut()) else {
        return;
    };
    if let Some(p) = page_header(ui) {
        install_from(st, doc, preview, daemon, &p);
    }
    ui.add_space(14.0);
    for p in ui::dropped_files(ui.ctx()) {
        install_from(st, doc, preview, daemon, &p);
    }

    let overview = Overview::new(doc, preview);
    let sel = st
        .selected
        .as_ref()
        .and_then(|id| overview.manifests.iter().position(|(m, _)| &m.id == id))
        .unwrap_or(0);
    let h = ui.available_height();

    let area = ui.available_rect_before_wrap();
    let list_w = (area.width() * 0.36).clamp(240.0, 340.0);
    let mut left = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(
        area.min,
        egui::vec2(list_w, area.height()),
    )));
    let mut right = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_max(
        egui::pos2(area.min.x + list_w + 16.0, area.min.y),
        area.max,
    )));
    let folder = list_column(&mut left, st, &overview, sel, &doc.root.join("plugins"));
    if let Some(p) = folder {
        install_from(st, doc, preview, daemon, &p);
    }
    let outcome = match overview.manifests.get(sel) {
        Some((m, bundled)) => detail_card(&mut right, st, &overview, m, *bundled, h),
        None => {
            ui::caption(&mut right, "No plugins installed.");
            DetailOutcome::default()
        }
    };
    ui.allocate_rect(area, egui::Sense::hover());
    if let (Some((new_grants, new_denied)), Some((m, _))) = (outcome.access, overview.manifests.get(sel)) {
        save_access(doc, preview, &m.id, new_grants, new_denied);
    }
    if let Some(id) = outcome.remove {
        uninstall(st, doc, preview, daemon, &id);
    }
}

fn page_header(ui: &mut Ui) -> Option<std::path::PathBuf> {
    ui.horizontal(|ui| {
        ui::page_title(
            ui,
            "Plugins",
            "Sandboxed WebAssembly widgets. Each one only gets the capabilities you grant.",
            "tape-brick",
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui::primary(ui, "Install plugin…")
                .on_hover_text("Choose a .onx file, or drop one on this window")
                .clicked()
            {
                crate::dialog::open(ui.ctx(), egui::Id::unique("install plugin file dialog"), || {
                    rfd::FileDialog::new()
                        .add_filter("OpenNexus plugin", &["onx"])
                        .pick_file()
                });
            }
        });
    });
    crate::dialog::take(egui::Id::unique("install plugin file dialog"))
}

fn list_column(
    ui: &mut Ui,
    st: &mut State,
    overview: &Overview,
    sel: usize,
    dir: &Path,
) -> Option<std::path::PathBuf> {
    ui::section(ui, "Installed");
    ui.add_space(4.0);
    for (k, (m, bundled)) in overview.manifests.iter().enumerate() {
        if plugin_row(ui, m, *bundled, k == sel, overview.status(m, *bundled)).clicked() {
            st.selected = Some(m.id.clone());
            st.confirm_remove = None;
        }
    }
    if let Some((kind, msg)) = &st.msg {
        ui.add_space(8.0);
        ui::notice(ui, kind, |ui| {
            ui.label(msg.as_str());
        });
    }
    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        install_drop_zone(ui, dir)
    })
    .inner
}

fn install_drop_zone(ui: &mut Ui, dir: &Path) -> Option<std::path::PathBuf> {
    ui::drop_zone(ui, 84.0, false, |ui, _| {
        ui.add_space(4.0);
        ui::caption(ui, "Drop a .onx file or a plugin folder here");
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 40.0),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                if ui
                    .link("Install an unpacked plugin folder…")
                    .on_hover_text("A folder with plugin.toml and plugin.wasm (for plugin developers)")
                    .clicked()
                {
                    crate::dialog::open(ui.ctx(), egui::Id::unique("install plugin folder dialog"), || {
                        rfd::FileDialog::new().pick_folder()
                    });
                }
                if ui
                    .link("Open the plugins folder")
                    .on_hover_text(format!("Third-party plugins live in {}", dir.display()))
                    .clicked()
                {
                    ui::reveal_folder(dir);
                }
            },
        );
    });
    crate::dialog::take(egui::Id::unique("install plugin folder dialog"))
}

fn detail_card(
    ui: &mut Ui,
    st: &mut State,
    overview: &Overview,
    m: &opennexus_plugin_host::Manifest,
    bundled: bool,
    h: f32,
) -> DetailOutcome {
    let mut outcome = DetailOutcome::default();
    ui::card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(h - 40.0);
        detail_header(ui, st, m, bundled);
        if !m.description.is_empty() {
            ui.add_space(4.0);
            ui.label(&m.description);
        }
        if st.confirm_remove.as_deref() == Some(m.id.as_str()) {
            ui.add_space(8.0);
            outcome.remove = confirm_remove(ui, st, m, overview.uses(&m.id));
        }
        let waiting = overview.pending(m, bundled);
        if !waiting.is_empty() {
            ui.add_space(8.0);
            pending_notice(ui, &m.name, waiting.len());
        }
        ui.add_space(10.0);
        ui::section(ui, "Capabilities");
        if m.capabilities.is_empty() {
            ui::caption(ui, "Uses no capabilities.");
        }
        let granted = overview.grants.get(&m.id).cloned().unwrap_or_default();
        let refused = overview.denied.get(&m.id).cloned().unwrap_or_default();
        outcome.access = capability_rows(ui, m, bundled, &granted, &refused);
        ui.add_space(10.0);
        limits_row(ui, m);
    });
    outcome
}

fn detail_header(ui: &mut Ui, st: &mut State, m: &opennexus_plugin_host::Manifest, bundled: bool) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(&m.name).text_style(text::title()).strong());
            let origin = if bundled { "built-in" } else { "third-party" };
            ui::caption(ui, format!("{} {} · {origin}", m.id, m.version));
        });
        if !bundled {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                if ui
                    .button(RichText::new("Uninstall").color(col(ui, "danger")))
                    .clicked()
                {
                    st.confirm_remove = Some(m.id.clone());
                }
            });
        }
    });
}

fn confirm_remove(
    ui: &mut Ui,
    st: &mut State,
    m: &opennexus_plugin_host::Manifest,
    used: usize,
) -> Option<String> {
    let mut remove = None;
    ui::notice(ui, "warning", |ui| {
        ui.label(format!("Uninstall {}? Its folder is deleted.", m.name));
        if used > 0 {
            ui.label(format!(
                "{} on your screens will show a placeholder.",
                ui::plural(used, "widget")
            ));
        }
        ui.horizontal(|ui| {
            if ui.button("Cancel").clicked() {
                st.confirm_remove = None;
            }
            let danger = col(ui, "danger");
            if ui
                .add(
                    egui::Button::new(RichText::new("Uninstall").color(col(ui, "text-on-accent")))
                        .fill(danger),
                )
                .clicked()
            {
                remove = Some(m.id.clone());
            }
        });
    });
    remove
}

fn pending_notice(ui: &mut Ui, name: &str, n: usize) {
    ui::notice(ui, "warning", |ui| {
        ui.label(
            RichText::new(format!(
                "{name} is asking for {n} {} before it can use {}",
                if n == 1 { "capability" } else { "capabilities" },
                if n == 1 { "it" } else { "them" },
            ))
            .strong(),
        );
        ui::caption(
            ui,
            "Until you allow them, those calls return nothing. You can change this at any time.",
        );
    });
}

fn capability_rows(
    ui: &mut Ui,
    m: &opennexus_plugin_host::Manifest,
    bundled: bool,
    granted: &[String],
    refused: &[String],
) -> Option<(Vec<String>, Vec<String>)> {
    let mut new_grants = granted.to_vec();
    let mut new_denied = refused.to_vec();
    for cap in Capability::ALL.into_iter().filter(|c| m.capabilities.contains(c)) {
        let reach = capability_reach(cap, m);
        ui::trailing_row(
            ui,
            |ui| {
                if bundled {
                    ui.label(RichText::new("Granted (built-in)").color(col(ui, "success")));
                    return;
                }
                if let Some(allow) = capability_decision(ui, cap, granted, refused) {
                    let name = cap.name().to_string();
                    new_grants.retain(|g| *g != name);
                    new_denied.retain(|g| *g != name);
                    if allow { &mut new_grants } else { &mut new_denied }.push(name);
                }
            },
            |ui| {
                ui.vertical(|ui| {
                    ui.label(cap.name());
                    ui::caption(ui, cap_description(cap));
                    if let Some(r) = &reach {
                        ui::caption(ui, r);
                    }
                });
            },
        );
        ui.separator();
    }
    (new_grants != granted || new_denied != refused).then_some((new_grants, new_denied))
}

fn capability_decision(ui: &mut Ui, cap: Capability, granted: &[String], refused: &[String]) -> Option<bool> {
    let name = cap.name().to_string();
    let on = granted.contains(&name);
    if on || refused.contains(&name) {
        let mut v = on;
        return ui::switch(ui, &mut v, &format!("Allow {name}"))
            .changed()
            .then_some(v);
    }
    let allow = ui::primary(ui, "Allow");
    let deny = ui.button("Deny");
    if allow.clicked() {
        Some(true)
    } else {
        deny.clicked().then_some(false)
    }
}

fn capability_reach(cap: Capability, m: &opennexus_plugin_host::Manifest) -> Option<String> {
    match cap {
        Capability::Http | Capability::Websocket if !m.network.hosts.is_empty() => {
            Some(format!("Hosts: {}", m.network.hosts.join(", ")))
        }
        Capability::Mqtt => {
            let mut parts = Vec::new();
            if !m.network.subscribe.is_empty() {
                parts.push(format!("reads {}", m.network.subscribe.join(", ")));
            }
            if !m.network.publish.is_empty() {
                parts.push(format!("publishes to {}", m.network.publish.join(", ")));
            }
            (!parts.is_empty()).then(|| format!("Topics: {}", parts.join("; ")))
        }
        _ => None,
    }
}

fn limits_row(ui: &mut Ui, m: &opennexus_plugin_host::Manifest) {
    ui.horizontal(|ui| {
        let stat = |ui: &mut Ui, label: &str, value: String| {
            ui.vertical(|ui| {
                ui::caption(ui, label);
                ui.label(RichText::new(value).strong());
            });
            ui.add_space(24.0);
        };
        stat(ui, "Memory limit", format!("{} MB", MEMORY_LIMIT >> 20));
        stat(
            ui,
            "Budget per call",
            format!("{} M instructions", FUEL_PER_CALL / 1_000_000),
        );
        stat(ui, "Widths", format!("{}–{} slots", m.min_slots, m.max_slots));
    });
}

fn save_access(doc: &mut Doc, preview: &mut Preview, id: &str, grants: Vec<String>, denied: Vec<String>) {
    doc.edit_app(|a| {
        for (map, list) in [(&mut a.grants, grants), (&mut a.denied, denied)] {
            if list.is_empty() {
                map.remove(id);
            } else {
                map.insert(id.to_string(), list);
            }
        }
    });
    preview.apply(doc.app());
}

fn uninstall(st: &mut State, doc: &mut Doc, preview: &mut Preview, daemon: &Daemon, id: &str) {
    st.confirm_remove = None;
    st.msg = Some(match install::uninstall(&doc.root.join("plugins"), id) {
        Ok(()) => {
            if doc.app().grants.contains_key(id) || doc.app().denied.contains_key(id) {
                doc.edit_app(|a| {
                    a.grants.remove(id);
                    a.denied.remove(id);
                });
                preview.apply(doc.app());
            }
            preview.rescan_plugins();
            daemon.send(Request::Reload);
            st.selected = None;
            ("success", format!("Removed {id}."))
        }
        Err(e) => ("danger", format!("Could not remove {id}: {e}")),
    });
}
