//! A typed password or token goes to the service, which keeps it in the OS keychain; the studio never
//! stores or reads secrets.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use egui::{RichText, Ui};
use opennexus_core::{
    Action, Auth, Connection, ConnectionKind, ConnectionSettings, DEFAULT_POLL, HttpMethod, LiveState,
    ObsCommand,
};
use opennexus_ipc::{Client, ConnectionState, Request, Response};
use opennexus_plugin_host::{Manifest, SettingKind};
use opennexus_theme::egui_style::text;

use crate::actions::{obs_name, unfinished};
use crate::doc::Doc;
use crate::ui::{self, col};

/// Each request gets its own connection and thread, since tests and lists take seconds.
#[derive(Debug, Default)]
struct Asked {
    running: bool,
    answer: Option<Result<Response, String>>,
}

type Slot = Arc<Mutex<Asked>>;

fn slot(ctx: &egui::Context, key: egui::Id) -> Slot {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Slot>(key).clone())
}

pub fn ask(ctx: &egui::Context, key: egui::Id, req: Request) {
    let s = slot(ctx, key);
    {
        let mut a = s.lock().unwrap_or_else(|p| p.into_inner());
        a.running = true;
        a.answer = None;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = Client::connect()
            .map_err(|_| "Start the OpenNexus service first".to_string())
            .and_then(|mut c| c.request(&req).map_err(|e| e.to_string()));
        let mut a = s.lock().unwrap_or_else(|p| p.into_inner());
        a.running = false;
        a.answer = Some(r);
        drop(a);
        ctx.request_repaint();
    });
}

pub fn answer(ctx: &egui::Context, key: egui::Id) -> Option<Result<Response, String>> {
    slot(ctx, key).lock().ok()?.answer.clone()
}

pub fn running(ctx: &egui::Context, key: egui::Id) -> bool {
    slot(ctx, key).lock().is_ok_and(|a| a.running)
}

fn forget(ctx: &egui::Context, key: egui::Id) {
    ctx.data_mut(|d| d.remove::<Slot>(key));
}

fn outcome(r: &Result<Response, String>) -> Result<String, String> {
    match r {
        Ok(Response::Message { message }) => Ok(message.clone()),
        Ok(Response::Ok) => Ok("Saved".into()),
        Ok(Response::Error { message }) => Err(message.clone()),
        Ok(_) => Err("unexpected answer from the service".into()),
        Err(e) => Err(e.clone()),
    }
}

/// Returns the new text once the field is left, so each keystroke isn't an edit.
pub fn text_field(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    value: &str,
    hint: &str,
) -> Option<String> {
    let key = egui::Id::unique(("text-field", id));
    let mut t: String = ui
        .ctx()
        .data(|d| d.get_temp::<(String, String)>(key))
        .filter(|(base, _)| base == value)
        .map_or_else(|| value.to_string(), |(_, t)| t);
    let r = ui.add(
        egui::TextEdit::singleline(&mut t)
            .hint_text(hint)
            .desired_width(f32::INFINITY),
    );
    if r.changed() {
        ui.ctx()
            .data_mut(|d| d.insert_temp(key, (value.to_string(), t.clone())));
    }
    if r.lost_focus() {
        ui.ctx().data_mut(|d| d.remove::<(String, String)>(key));
        if t != value {
            return Some(t);
        }
    }
    None
}

/// Offers every connection if `kinds` is empty. Returns the new choice.
pub fn connection_picker(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    conns: &BTreeMap<String, Connection>,
    kinds: &[ConnectionKind],
    current: &str,
) -> Option<String> {
    let fits: Vec<&String> = conns
        .iter()
        .filter(|(_, c)| kinds.is_empty() || kinds.contains(&c.kind))
        .map(|(n, _)| n)
        .collect();
    if fits.is_empty() {
        let what = match kinds {
            [k] => format!("No {} connection yet", k.label()),
            _ => "No connection yet".to_string(),
        };
        ui::caption(ui, format!("{what}: add one on the Device page."));
        return None;
    }
    let mut choice = current.to_string();
    let shown = if current.is_empty() {
        "Choose a connection".to_string()
    } else if conns.contains_key(current) {
        current.to_string()
    } else {
        format!("{current} (missing)")
    };
    egui::ComboBox::from_id_salt(("connection", id))
        .width(ui.available_width())
        .selected_text(shown)
        .show_ui(ui, |ui| {
            for n in fits {
                let k = conns[n].kind.label();
                ui.selectable_value(&mut choice, n.clone(), format!("{n}  ·  {k}"));
            }
        });
    (choice != current).then_some(choice)
}

pub fn browse_field(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug + Clone,
    connection: &str,
    what: &str,
    value: &str,
    hint: &str,
) -> Option<String> {
    let mut out = None;
    let key = egui::Id::unique(("browse", id.clone(), what));
    ui.horizontal(|ui| {
        let w = ui.available_width() - 34.0;
        ui.allocate_ui(egui::vec2(w.max(60.0), 22.0), |ui| {
            out = text_field(ui, (id.clone(), what), value, hint);
        });
        let list = ui
            .add_enabled(!connection.is_empty(), ui::icon_button(ui, "list-search", ""))
            .on_hover_text("Choose from the server");
        if ui::named(list, "Choose from the server").clicked() {
            ask(
                ui.ctx(),
                key,
                Request::Browse {
                    connection: connection.to_string(),
                    what: what.to_string(),
                },
            );
            ui.ctx().data_mut(|d| d.insert_temp(key.with("open"), true));
        }
    });
    let open = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(key.with("open")))
        .unwrap_or(false);
    if !open {
        return out;
    }
    let close = |ui: &Ui| ui.ctx().data_mut(|d| d.remove::<bool>(key.with("open")));
    ui::card(ui, |ui| {
        ui.set_width(ui.available_width());
        if running(ui.ctx(), key) {
            ui.horizontal(|ui| {
                ui.spinner();
                ui::caption(ui, "Asking the server…");
            });
            return;
        }
        match answer(ui.ctx(), key) {
            Some(Ok(Response::Items { items })) => {
                let fkey = key.with("filter");
                let mut filter: String = ui.ctx().data(|d| d.get_temp(fkey)).unwrap_or_default();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut filter)
                            .hint_text("Search")
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    ui.ctx().data_mut(|d| d.insert_temp(fkey, filter.clone()));
                }
                let f = filter.to_lowercase();
                egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                    let mut shown = 0;
                    for (v, label) in items.iter().filter(|(v, l)| {
                        f.is_empty() || v.to_lowercase().contains(&f) || l.to_lowercase().contains(&f)
                    }) {
                        shown += 1;
                        if ui.selectable_label(v == value, label).clicked() {
                            out = Some(v.clone());
                            close(ui);
                        }
                    }
                    if shown == 0 {
                        ui::caption(ui, "Nothing matches");
                    }
                });
            }
            Some(r) => {
                if let Err(e) = outcome(&r) {
                    danger(ui, e);
                }
            }
            None => {}
        }
        if ui.button("Close").clicked() {
            close(ui);
            forget(ui.ctx(), key);
        }
    });
    out
}

fn danger(ui: &mut Ui, msg: impl Into<String>) {
    ui.label(
        RichText::new(msg.into())
            .text_style(text::caption())
            .color(col(ui, "danger")),
    );
}

fn field(ui: &mut Ui, label: &str) {
    ui.label(
        RichText::new(label)
            .text_style(text::caption())
            .color(col(ui, "text-secondary")),
    );
}

pub fn action_fields(
    ui: &mut Ui,
    id: &str,
    a: &Action,
    conns: &BTreeMap<String, Connection>,
) -> Option<Action> {
    let mut out: Option<Action> = None;
    match a.clone() {
        Action::Http {
            connection,
            url,
            method,
            headers,
            body,
        } => {
            field(ui, "Connection");
            let mut choice = connection.clone().unwrap_or_default();
            let any = conns
                .values()
                .any(|c| matches!(c.kind, ConnectionKind::Http | ConnectionKind::HomeAssistant));
            if any {
                egui::ComboBox::from_id_salt((id, "http-conn"))
                    .width(ui.available_width())
                    .selected_text(if choice.is_empty() {
                        "None: a full address"
                    } else {
                        &choice
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut choice, String::new(), "None: a full address");
                        for (n, c) in conns {
                            if matches!(c.kind, ConnectionKind::Http | ConnectionKind::HomeAssistant) {
                                ui.selectable_value(&mut choice, n.clone(), n);
                            }
                        }
                    });
            }
            let new_conn = (!choice.is_empty()).then_some(choice);
            let mut m = method;
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt((id, "method"))
                    .width(84.0)
                    .selected_text(m.as_str())
                    .show_ui(ui, |ui| {
                        for x in HttpMethod::ALL {
                            ui.selectable_value(&mut m, x, x.as_str());
                        }
                    });
                let hint = if new_conn.is_some() {
                    "/path?query"
                } else {
                    "https://example.com/api"
                };
                if let Some(u) = text_field(ui, (id, "url"), &url, hint) {
                    out = Some(Action::Http {
                        connection: new_conn.clone(),
                        url: u.trim().to_string(),
                        method: m,
                        headers: headers.clone(),
                        body: body.clone(),
                    });
                }
            });
            if new_conn != connection || m != method {
                out = Some(Action::Http {
                    connection: new_conn.clone(),
                    url: url.clone(),
                    method: m,
                    headers: headers.clone(),
                    body: body.clone(),
                });
            }
            if m != HttpMethod::Get {
                field(ui, "Body");
                if let Some(b) = text_field(ui, (id, "body"), &body, r#"{"on": true}"#) {
                    let mut h = headers.clone();
                    if b.trim_start().starts_with(['{', '[']) {
                        h.entry("Content-Type".into())
                            .or_insert("application/json".into());
                    }
                    out = Some(Action::Http {
                        connection: new_conn.clone(),
                        url: url.clone(),
                        method: m,
                        headers: h,
                        body: b,
                    });
                }
            }
            ui::caption(
                ui,
                "The button flashes green when the server answers 2xx, red otherwise.",
            );
        }
        Action::Mqtt {
            connection,
            topic,
            payload,
            retain,
        } => {
            field(ui, "Connection");
            let c = connection_picker(ui, (id, "mqtt"), conns, &[ConnectionKind::Mqtt], &connection);
            field(ui, "Topic");
            let t = text_field(ui, (id, "topic"), &topic, "home/lamp/set");
            field(ui, "Message");
            let p = text_field(ui, (id, "payload"), &payload, "ON");
            let mut r = retain;
            let rc = ui::checkbox(ui, &mut r, "Retain (the broker keeps it for new subscribers)").changed();
            if c.is_some() || t.is_some() || p.is_some() || rc {
                out = Some(Action::Mqtt {
                    connection: c.unwrap_or(connection),
                    topic: t.map_or(topic, |t| t.trim().to_string()),
                    payload: p.unwrap_or(payload),
                    retain: r,
                });
            }
        }
        Action::Websocket { connection, message } => {
            field(ui, "Connection");
            let c = connection_picker(ui, (id, "ws"), conns, &[ConnectionKind::Websocket], &connection);
            field(ui, "Message");
            let m = text_field(ui, (id, "msg"), &message, r#"{"type": "next"}"#);
            if c.is_some() || m.is_some() {
                out = Some(Action::Websocket {
                    connection: c.unwrap_or(connection),
                    message: m.unwrap_or(message),
                });
            }
        }
        Action::Obs {
            connection,
            command,
            target,
        } => {
            field(ui, "Connection");
            let c = connection_picker(ui, (id, "obs"), conns, &[ConnectionKind::Obs], &connection);
            let mut cmd = command;
            egui::ComboBox::from_id_salt((id, "obs-cmd"))
                .width(ui.available_width())
                .selected_text(obs_name(cmd))
                .show_ui(ui, |ui| {
                    for x in ObsCommand::ALL {
                        ui.selectable_value(&mut cmd, x, obs_name(x));
                    }
                });
            let mut t = None;
            match cmd {
                ObsCommand::Scene => {
                    field(ui, "Scene");
                    t = browse_field(
                        ui,
                        id.to_string(),
                        &connection,
                        "obs-scenes",
                        &target,
                        "Scene name",
                    );
                }
                ObsCommand::ToggleMute => {
                    field(ui, "Input");
                    t = browse_field(ui, id.to_string(), &connection, "obs-inputs", &target, "Mic/Aux");
                }
                _ => {}
            }
            if c.is_some() || t.is_some() || cmd != command {
                out = Some(Action::Obs {
                    connection: c.unwrap_or(connection),
                    command: cmd,
                    target: t.unwrap_or(target),
                });
            }
        }
        Action::HomeAssistant {
            connection,
            service,
            entity,
            data,
        } => {
            field(ui, "Connection");
            let c = connection_picker(
                ui,
                (id, "ha"),
                conns,
                &[ConnectionKind::HomeAssistant],
                &connection,
            );
            field(ui, "Service");
            let s = browse_field(
                ui,
                id.to_string(),
                &connection,
                "ha-services",
                &service,
                "light.toggle",
            );
            field(ui, "Entity");
            let e = browse_field(
                ui,
                id.to_string(),
                &connection,
                "ha-entities",
                &entity,
                "light.desk",
            );
            field(ui, "Service data (JSON, optional)");
            let d = text_field(ui, (id, "data"), &data, r#"{"brightness_pct": 40}"#);
            if c.is_some() || s.is_some() || e.is_some() || d.is_some() {
                out = Some(Action::HomeAssistant {
                    connection: c.unwrap_or(connection),
                    service: s.map_or(service, |s| s.trim().to_string()),
                    entity: e.map_or(entity, |e| e.trim().to_string()),
                    data: d.unwrap_or(data),
                });
            }
        }
        _ => {}
    }
    if let Some(why) = out.as_ref().or(Some(a)).and_then(unfinished) {
        ui::caption(ui, format!("Not ready: {why}"));
    }
    out
}

fn source_hint(kind: ConnectionKind) -> (&'static str, &'static str) {
    match kind {
        ConnectionKind::Mqtt => ("Topic", "home/lamp/state"),
        ConnectionKind::HomeAssistant => ("Entity", "light.desk"),
        ConnectionKind::Obs => ("Status", "recording"),
        ConnectionKind::Http => ("Path to poll", "/api/status"),
        ConnectionKind::Websocket => ("Message to send once connected", "optional"),
    }
}

const OBS_SOURCES: [(&str, &str); 3] = [
    ("recording", "Recording"),
    ("streaming", "Streaming"),
    ("scene", "Current scene is…"),
];

pub fn live_state(
    ui: &mut Ui,
    id: &str,
    state: Option<&LiveState>,
    conns: &BTreeMap<String, Connection>,
) -> Option<Option<LiveState>> {
    let mut on = state.is_some();
    let mut out = None;
    ui::row(
        ui,
        "Light up from a live value",
        "Looks pressed while the value is on",
        |ui| {
            if ui::switch(ui, &mut on, "Light up from a live value").changed() {
                out = Some(on.then(|| LiveState {
                    connection: conns.keys().next().cloned().unwrap_or_default(),
                    source: String::new(),
                    pointer: String::new(),
                    interval: None,
                    on: String::new(),
                }));
            }
        },
    );
    let Some(s) = state else { return out };
    if conns.is_empty() {
        ui::caption(ui, "Add a connection on the Device page first.");
        return out;
    }
    let mut new = s.clone();
    let mut changed = false;
    field(ui, "Connection");
    if let Some(c) = connection_picker(ui, (id, "live"), conns, &[], &s.connection) {
        new.connection = c;
        new.source.clear();
        changed = true;
    }
    let kind = conns.get(&new.connection).map(|c| c.kind);
    if let Some(kind) = kind {
        let (label, hint) = source_hint(kind);
        field(ui, label);
        match kind {
            ConnectionKind::Obs => {
                let mut src = new.source.clone();
                let base = if src.starts_with("muted:") {
                    "muted"
                } else {
                    src.as_str()
                };
                let shown = OBS_SOURCES.iter().find(|(v, _)| *v == base).map_or(
                    if base == "muted" {
                        "An input is muted"
                    } else {
                        "Choose"
                    },
                    |(_, l)| *l,
                );
                egui::ComboBox::from_id_salt((id, "obs-src"))
                    .width(ui.available_width())
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        for (v, l) in OBS_SOURCES {
                            ui.selectable_value(&mut src, v.to_string(), l);
                        }
                        ui.selectable_value(&mut src, "muted:".to_string(), "An input is muted");
                    });
                if src != new.source && !(src == "muted:" && new.source.starts_with("muted:")) {
                    new.source = src;
                    new.on = if new.source == "scene" {
                        String::new()
                    } else {
                        "true".into()
                    };
                    changed = true;
                }
                if let Some(input) = new.source.strip_prefix("muted:").map(str::to_string) {
                    field(ui, "Input");
                    if let Some(i) = browse_field(
                        ui,
                        id.to_string(),
                        &new.connection,
                        "obs-inputs",
                        &input,
                        "Mic/Aux",
                    ) {
                        new.source = format!("muted:{i}");
                        changed = true;
                    }
                }
                if new.source == "scene" {
                    field(ui, "Scene");
                    if let Some(v) =
                        browse_field(ui, (id, "on"), &new.connection, "obs-scenes", &new.on, "Live")
                    {
                        new.on = v;
                        changed = true;
                    }
                }
            }
            ConnectionKind::HomeAssistant => {
                if let Some(v) = browse_field(
                    ui,
                    id.to_string(),
                    &new.connection,
                    "ha-entities",
                    &new.source,
                    hint,
                ) {
                    new.source = v;
                    changed = true;
                }
            }
            _ => {
                if let Some(v) = text_field(ui, (id, "src"), &new.source, hint) {
                    new.source = v.trim().to_string();
                    changed = true;
                }
            }
        }
        if kind != ConnectionKind::Obs {
            field(ui, "Part of the value (JSON pointer, optional)");
            let hint = if kind == ConnectionKind::HomeAssistant {
                "/state"
            } else {
                "/state/on"
            };
            if let Some(v) = text_field(ui, (id, "ptr"), &new.pointer, hint) {
                new.pointer = v.trim().to_string();
                changed = true;
            }
            field(ui, "On when it is");
            if let Some(v) = text_field(ui, (id, "on"), &new.on, "on, true, 1, yes or open") {
                new.on = v.trim().to_string();
                changed = true;
            }
        }
        if kind == ConnectionKind::Http {
            let mut secs = new.interval.unwrap_or(DEFAULT_POLL);
            ui.horizontal(|ui| {
                ui.label("Check every");
                if ui
                    .add(egui::DragValue::new(&mut secs).range(1..=3600).suffix(" s"))
                    .changed()
                {
                    new.interval = Some(secs);
                    changed = true;
                }
            });
        }
    }
    if changed {
        out = Some(Some(new));
    }
    out
}

pub fn connection_settings(manifests: &[(Manifest, bool)]) -> ConnectionSettings {
    manifests
        .iter()
        .flat_map(|(m, _)| {
            m.settings
                .iter()
                .filter(|s| s.kind == SettingKind::Connection)
                .map(|s| (m.id.clone(), s.key.clone()))
        })
        .collect()
}

/// A plugin that isn't installed has no manifest to ask, so there any setting that names one of the
/// person's connections counts. Takes (plugin id, key, value).
pub fn picks_connection(
    manifests: &[(Manifest, bool)],
    conns: &BTreeMap<String, Connection>,
) -> impl Fn(&str, &str, &str) -> bool {
    let settings = connection_settings(manifests);
    move |plugin, key, value| {
        if manifests.iter().any(|(m, _)| m.id == plugin) {
            settings.contains(&(plugin.to_string(), key.to_string()))
        } else {
            conns.contains_key(value)
        }
    }
}

#[derive(Debug, Clone)]
struct Editing {
    /// None for a new connection.
    original: Option<String>,
    name: String,
    conn: Connection,
    secret: String,
    secret_touched: bool,
    remove_secret: bool,
}

fn editing_id() -> egui::Id {
    egui::Id::unique("connection-editing")
}

fn dot(ui: &mut Ui, state: Option<&ConnectionState>) -> String {
    let (c, what) = match state.map(|s| s.state.as_str()) {
        Some("connected") => (col(ui, "success"), "Connected"),
        Some("connecting") => (col(ui, "warning"), "Connecting…"),
        Some("failed") => (col(ui, "danger"), "Not connected"),
        Some("ready") => (col(ui, "text-tertiary"), "Ready"),
        _ => (col(ui, "text-tertiary"), "Service not running"),
    };
    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
    ui.painter().circle_filled(r.center(), 4.0, c);
    what.to_string()
}

pub fn device_section(ui: &mut Ui, doc: &mut Doc, states: &[ConnectionState], settings: &ConnectionSettings) {
    let ctx = ui.ctx().clone();
    let mut editing: Option<Editing> = ctx.data(|d| d.get_temp(editing_id()));
    let conns = doc.app().connections.clone();
    let mut remove = None;
    for (name, c) in &conns {
        let st = states.iter().find(|s| &s.name == name);
        ui.horizontal(|ui| {
            let what = dot(ui, st);
            ui.vertical(|ui| {
                ui.label(RichText::new(name).strong());
                ui::caption(ui, format!("{} · {}", c.kind.label(), c.url));
                let detail = st.map(|s| s.detail.as_str()).filter(|d| !d.is_empty());
                match (st.map(|s| s.state.as_str()), detail) {
                    (Some("failed"), Some(d)) => danger(ui, format!("{what}: {d}")),
                    (_, Some(d)) => {
                        ui::caption(ui, format!("{what} · {d}"));
                    }
                    _ => {
                        ui::caption(ui, what);
                    }
                }
                if c.uses_secret() && st.is_some_and(|s| !s.has_secret) {
                    ui::caption(ui, "No password or token saved yet");
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui::named(
                    ui.add(ui::icon_button(ui, "trash", "")).on_hover_text("Remove"),
                    "Remove connection",
                )
                .clicked()
                {
                    remove = Some(name.clone());
                }
                if ui.button("Edit").clicked() {
                    editing = Some(Editing {
                        original: Some(name.clone()),
                        name: name.clone(),
                        conn: c.clone(),
                        secret: String::new(),
                        secret_touched: false,
                        remove_secret: false,
                    });
                }
            });
        });
        ui.separator();
    }
    if conns.is_empty() {
        ui::caption(
            ui,
            "Connect buttons and widgets to a REST API, an MQTT broker, a WebSocket, OBS Studio or Home Assistant.",
        );
        ui.add_space(4.0);
    }
    if let Some(name) = remove {
        doc.remove_connection(&name, settings);
        ask(
            &ctx,
            egui::Id::unique(("secret", &name)),
            Request::SetSecret {
                connection: name.clone(),
                secret: None,
            },
        );
    }
    if editing.is_none() && ui.button("+ Add connection").clicked() {
        let mut n = 1;
        let name = loop {
            let c = if n == 1 {
                "home".to_string()
            } else {
                format!("home-{n}")
            };
            if !conns.contains_key(&c) {
                break c;
            }
            n += 1;
        };
        editing = Some(Editing {
            original: None,
            name,
            conn: Connection::new(ConnectionKind::Mqtt, ""),
            secret: String::new(),
            secret_touched: false,
            remove_secret: false,
        });
    }
    let Some(mut e) = editing else {
        ctx.data_mut(|d| d.remove::<Editing>(editing_id()));
        return;
    };
    let keep = editor(ui, doc, &mut e, &conns, states, settings);
    ctx.data_mut(|d| {
        if keep {
            d.insert_temp(editing_id(), e);
        } else {
            d.remove::<Editing>(editing_id());
        }
    });
}

/// False once it is saved or cancelled.
fn editor(
    ui: &mut Ui,
    doc: &mut Doc,
    e: &mut Editing,
    conns: &BTreeMap<String, Connection>,
    states: &[ConnectionState],
    settings: &ConnectionSettings,
) -> bool {
    let ctx = ui.ctx().clone();
    let test_key = egui::Id::unique("connection-test");
    let mut keep = true;
    ui.vertical(|ui| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new(if e.original.is_some() {
                "Edit connection"
            } else {
                "New connection"
            })
            .strong(),
        );
        ui.add_space(4.0);
        field(ui, "Name (buttons and widgets refer to it)");
        ui.add(egui::TextEdit::singleline(&mut e.name).desired_width(f32::INFINITY));
        field(ui, "Kind");
        let mut k = e.conn.kind;
        egui::ComboBox::from_id_salt("connection-kind")
            .width(ui.available_width())
            .selected_text(k.label())
            .show_ui(ui, |ui| {
                for x in ConnectionKind::ALL {
                    ui.selectable_value(&mut k, x, x.label());
                }
            });
        if k != e.conn.kind {
            let same_url =
                e.conn.url.is_empty() || ConnectionKind::ALL.iter().any(|x| x.example() == e.conn.url);
            e.conn.kind = k;
            if same_url {
                e.conn.url = k.example().to_string();
            }
            if !matches!(k, ConnectionKind::Http | ConnectionKind::Websocket) {
                e.conn.auth = Auth::None;
            }
        }
        field(ui, "Address");
        ui.add(
            egui::TextEdit::singleline(&mut e.conn.url)
                .hint_text(e.conn.kind.example())
                .desired_width(f32::INFINITY),
        );
        match e.conn.kind {
            ConnectionKind::Http | ConnectionKind::Websocket => {
                field(ui, "Sign in with");
                const AUTHS: [(Auth, &str); 4] = [
                    (Auth::None, "Nothing"),
                    (Auth::Bearer, "A token (Authorization: Bearer)"),
                    (Auth::Basic, "A user name and password"),
                    (Auth::Header, "A key in a header"),
                ];
                egui::ComboBox::from_id_salt("connection-auth")
                    .width(ui.available_width())
                    .selected_text(
                        AUTHS
                            .iter()
                            .find(|(a, _)| *a == e.conn.auth)
                            .map_or("", |(_, l)| *l),
                    )
                    .show_ui(ui, |ui| {
                        for (a, l) in AUTHS {
                            ui.selectable_value(&mut e.conn.auth, a, l);
                        }
                    });
                if e.conn.auth == Auth::Basic {
                    field(ui, "User name");
                    ui.add(egui::TextEdit::singleline(&mut e.conn.username).desired_width(f32::INFINITY));
                }
                if e.conn.auth == Auth::Header {
                    field(ui, "Header");
                    ui.add(
                        egui::TextEdit::singleline(&mut e.conn.auth_header)
                            .hint_text("X-API-Key")
                            .desired_width(f32::INFINITY),
                    );
                }
            }
            ConnectionKind::Mqtt => {
                field(ui, "User name (empty if the broker allows anyone)");
                ui.add(egui::TextEdit::singleline(&mut e.conn.username).desired_width(f32::INFINITY));
            }
            _ => {}
        }
        if e.conn.uses_secret() {
            let label = match e.conn.kind {
                ConnectionKind::HomeAssistant => {
                    "Long-lived access token (your profile in Home Assistant → Security)"
                }
                ConnectionKind::Obs => "Password (OBS → Tools → WebSocket Server Settings; empty if off)",
                ConnectionKind::Mqtt | ConnectionKind::Http
                    if e.conn.auth != Auth::Bearer && e.conn.auth != Auth::Header =>
                {
                    "Password"
                }
                _ => "Token or key",
            };
            field(ui, label);
            let saved = e
                .original
                .as_ref()
                .and_then(|n| states.iter().find(|s| &s.name == n))
                .is_some_and(|s| s.has_secret);
            let hint = if saved && !e.remove_secret {
                "Saved in the keychain (type to replace)"
            } else {
                ""
            };
            if ui
                .add(
                    egui::TextEdit::singleline(&mut e.secret)
                        .password(true)
                        .hint_text(hint)
                        .desired_width(f32::INFINITY),
                )
                .changed()
            {
                e.secret_touched = true;
                e.remove_secret = false;
            }
            if saved && !e.secret_touched && ui.button("Forget the saved one").clicked() {
                e.remove_secret = true;
            }
            ui::caption(
                ui,
                "Kept in your system's keychain by the OpenNexus service, never in a file.",
            );
        }
        let mut insecure = e.conn.insecure;
        let tls = e
            .conn
            .url
            .split_once("://")
            .is_some_and(|(s, _)| matches!(s.to_ascii_lowercase().as_str(), "https" | "wss" | "mqtts"));
        if (tls || e.conn.insecure)
            && ui::checkbox(
                ui,
                &mut insecure,
                "Accept self-signed certificates (local servers)",
            )
            .changed()
        {
            e.conn.insecure = insecure;
        }

        let name = e.name.trim().to_string();
        let problem = if name.is_empty() {
            Some("Give it a name".to_string())
        } else if e.original.as_deref() != Some(name.as_str()) && conns.contains_key(&name) {
            Some(format!("There is already a connection named {name}"))
        } else {
            e.conn.problem()
        };
        match &problem {
            Some(_) if e.conn.url.trim().is_empty() => {
                ui::caption(ui, format!("Type the address, such as {}", e.conn.kind.example()));
            }
            Some(p) => danger(ui, p.clone()),
            None => {}
        }
        let renamed = e.original.as_ref().is_some_and(|o| *o != name);
        if renamed && e.conn.uses_secret() && !e.secret_touched {
            ui::caption(
                ui,
                "Type the password or token again: it's saved under the old name.",
            );
        }

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let testing = running(&ctx, test_key);
            if ui
                .add_enabled(problem.is_none() && !testing, egui::Button::new("Test"))
                .clicked()
            {
                let secret = (e.secret_touched && !e.secret.is_empty()).then(|| e.secret.clone());
                ask(
                    &ctx,
                    test_key,
                    Request::TestConnection {
                        name: e.original.clone().unwrap_or_else(|| name.clone()),
                        connection: e.conn.clone(),
                        secret,
                    },
                );
            }
            if testing {
                ui.spinner();
            }
            if ui
                .add_enabled(
                    problem.is_none(),
                    egui::Button::new("Save").fill(col(ui, "accent")),
                )
                .clicked()
            {
                let conn = e.conn.clone();
                let original = e.original.clone();
                doc.save_connection(original.as_deref(), &name, conn, settings);
                let skey = egui::Id::unique(("secret", &name));
                if e.secret_touched {
                    ask(
                        &ctx,
                        skey,
                        Request::SetSecret {
                            connection: name.clone(),
                            secret: (!e.secret.is_empty()).then(|| e.secret.clone()),
                        },
                    );
                } else if e.remove_secret {
                    ask(
                        &ctx,
                        skey,
                        Request::SetSecret {
                            connection: name.clone(),
                            secret: None,
                        },
                    );
                }
                if let Some(o) = original.filter(|o| *o != name) {
                    ask(
                        &ctx,
                        egui::Id::unique(("secret", &o)),
                        Request::SetSecret {
                            connection: o,
                            secret: None,
                        },
                    );
                }
                doc.tell(format!("Saved {name}"));
                forget(&ctx, test_key);
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                forget(&ctx, test_key);
                keep = false;
            }
        });
        if let Some(r) = answer(&ctx, test_key) {
            match outcome(&r) {
                Ok(m) => {
                    ui.label(
                        RichText::new(format!("Works: {m}"))
                            .text_style(text::caption())
                            .color(col(ui, "success")),
                    );
                }
                Err(m) => danger(ui, format!("Didn't work: {m}")),
            }
        }
    });
    keep
}

pub fn secret_problems(ctx: &egui::Context, names: impl Iterator<Item = String>) -> Vec<String> {
    names
        .filter_map(|n| {
            let r = answer(ctx, egui::Id::unique(("secret", &n)))?;
            outcome(&r)
                .err()
                .map(|e| format!("{n}: the password or token wasn't saved ({e})"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_imported_setting_picks_a_connection_when_the_manifest_or_the_name_says_so() {
        let value: Manifest = toml::from_str(include_str!("../../../plugins/value/plugin.toml")).unwrap();
        let manifests = [(value, true)];
        let home = Connection::new(ConnectionKind::Mqtt, "mqtt://127.0.0.1");
        let conns = BTreeMap::from([("home".to_string(), home)]);
        let picks = picks_connection(&manifests, &conns);
        assert!(picks("value", "connection", "home"));
        assert!(picks("value", "connection", "added later"));
        assert!(!picks("value", "label", "home"), "only a label");
        assert!(picks("stranger", "feed", "home"));
        assert!(!picks("stranger", "feed", "blue"));
    }
}
