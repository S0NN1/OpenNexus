use egui::{RichText, Ui};
use opennexus_core::{Appearance, AutoSwitchRule, ReduceMotion};
use opennexus_ipc::Request;

use crate::app::App;
use crate::ui;

const THEME_DOCS: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/blob/main/docs/themes.md");

fn theme_picker(ui: &mut Ui, root: &std::path::Path, current: &Appearance) -> Option<Appearance> {
    let themes = opennexus_theme::custom::list(root);
    let label = |a: &Appearance| match a {
        Appearance::System => "Follow system".to_string(),
        Appearance::Light => "Light".to_string(),
        Appearance::Dark => "Dark".to_string(),
        Appearance::Theme(id) => themes
            .iter()
            .find(|t| &t.id == id)
            .map_or_else(|| format!("{id} (missing)"), |t| t.name.clone()),
    };
    let mut chosen = None;
    egui::ComboBox::from_id_salt("theme")
        .width(200.0)
        .selected_text(label(current))
        .show_ui(ui, |ui| {
            for a in [Appearance::System, Appearance::Light, Appearance::Dark] {
                if ui.selectable_label(*current == a, label(&a)).clicked() {
                    chosen = Some(a);
                }
            }
            ui.separator();
            ui::caption(ui, "Custom themes");
            for t in &themes {
                let a = Appearance::Theme(t.id.clone());
                let mut name = t.name.clone();
                if !t.builtin {
                    name.push_str(" · yours");
                }
                let item = ui.add_enabled(t.error.is_none(), egui::Button::selectable(*current == a, name));
                let item = match &t.error {
                    Some(e) => item.on_disabled_hover_text(e),
                    None => item,
                };
                if item.clicked() {
                    chosen = Some(a);
                }
            }
        });
    chosen.filter(|a| a != current)
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let App {
        doc, daemon, preview, ..
    } = app;
    let Ok(doc) = doc.as_mut() else { return };
    ui::page_title(
        ui,
        "Device",
        "The iCUE Nexus display, startup, profile switching and how the studio looks",
        "tape-graphite",
    );
    ui.add_space(14.0);

    egui::ScrollArea::vertical().show(ui, |ui| {
        let st = daemon.state();
        if let Some(s) = st.status.as_ref().filter(|s| s.device.is_none())
            && let Some(err) = s.device_error.clone()
        {
            let (title, advice, known) = crate::app::device_problem(s);
            ui::notice(ui, "warning", |ui| {
                ui.label(RichText::new(title).strong());
                ui::caption(ui, advice);
                if !known {
                    ui::caption(ui, err.clone());
                }
                if ui.button("Check again").clicked() {
                    daemon.send(Request::Reload);
                }
            });
            ui.add_space(12.0);
        }

        ui::section(ui, "Display");
        ui::card(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut b = doc.app().brightness;
            ui::row(ui, "Brightness", "Changes apply immediately", |ui| {
                // Laid out right to left: "66 %", bright sun, slider, dim sun.
                let dim = ui::col(ui, "text-secondary");
                // A fixed width, so the icons and slider don't shift as the number changes.
                ui.allocate_ui_with_layout(
                    egui::vec2(40.0, 18.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| ui.label(format!("{b} %")),
                );
                ui::pack_icon(ui, "sun-high", 16.0, dim);
                if ui.add(ui::Neutral(egui::Slider::new(&mut b, 0..=100).show_value(false))).changed() {
                    doc.edit_app(|a| a.brightness = b);
                    daemon.send(Request::Brightness { value: b });
                }
                ui::pack_icon(ui, "sun-low", 14.0, dim);
            });
            ui.separator();
            ui::row(ui, "Animation frame rate", "30 fps keeps CPU and USB load low; 60 fps is smoother but uses more while something moves", |ui| {
                let sel = usize::from(doc.app().max_fps > 30);
                if let Some(k) = ui::segmented_sized(ui, 200.0, &["30 fps", "60 fps"], sel, &[]) {
                    doc.edit_app(|a| a.max_fps = if k == 1 { 60 } else { 30 });
                }
            });
            ui.separator();
            let system = if opennexus_platform::system_reduced_motion() { "on" } else { "off" };
            let sub = format!(
                "Titles stop scrolling and new tracks appear in place. System follows the OS animation setting (now {system})"
            );
            ui::row(ui, "Reduce motion", &sub, |ui| {
                const CHOICES: [ReduceMotion; 3] = [ReduceMotion::System, ReduceMotion::On, ReduceMotion::Off];
                let sel = CHOICES.iter().position(|c| *c == doc.app().reduce_motion).unwrap_or(0);
                if let Some(k) = ui::segmented_sized(ui, 200.0, &["System", "On", "Off"], sel, &[]) {
                    doc.edit_app(|a| a.reduce_motion = CHOICES[k]);
                    if let Some(p) = preview.as_mut() {
                        p.apply(doc.app());
                    }
                }
            });
        });

        ui.add_space(12.0);
        ui::section(ui, "Studio");
        ui::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui::row(
                ui,
                "Theme",
                "The studio's colours. Light, Dark and custom themes also restyle the strip",
                |ui| {
                    if let Some(a) = theme_picker(ui, &doc.root, &doc.app().appearance) {
                        crate::theme::apply(ui.ctx(), &doc.root, &a);
                        doc.edit_app(|app| app.appearance = a);
                        if let Some(p) = preview.as_mut() {
                            p.restyle();
                        }
                        daemon.send(Request::Reload);
                    }
                },
            );
            if let Some(e) = crate::theme::error(ui.ctx()) {
                ui::notice(ui, "warning", |ui| {
                    ui.label(RichText::new("This theme can't be used").strong());
                    ui::caption(ui, "The studio and the strip use the standard colours until it's fixed.");
                    ui::caption(ui, e);
                });
            }
            ui.horizontal(|ui| {
                if ui.button("Open themes folder").clicked() {
                    ui::reveal_folder(&opennexus_theme::custom::themes_dir(&doc.root));
                }
                if ui.button("How to make a theme").clicked() {
                    ui::open_link(THEME_DOCS);
                }
            });
        });

        ui.add_space(12.0);
        ui::section(ui, "Startup");
        ui::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui::row(ui, "Start OpenNexus at login", "Runs the OpenNexus service in the background", |ui| {
                let mut on = autostart_enabled();
                if ui::switch(ui, &mut on, "Start OpenNexus at login").changed() {
                    set_autostart(on);
                }
            });
            ui.separator();
            let tray = if cfg!(target_os = "macos") {
                "Show icon in the menu bar"
            } else {
                "Show icon in the tray"
            };
            ui::row(
                ui,
                tray,
                if cfg!(windows) {
                    "Off: the service keeps running without an icon; open the studio from the Start menu"
                } else {
                    "Off: the service keeps running without an icon; open the studio from the app menu"
                },
                |ui| {
                    let mut on = doc.app().tray_icon;
                    if ui::switch(ui, &mut on, tray).changed() {
                        doc.edit_app(|a| a.tray_icon = on);
                    }
                },
            );
        });

        ui.add_space(12.0);
        ui::section(ui, "Profiles");
        ui::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label("Switch profile with the foreground app");
            ui::caption(ui, "First match wins; when no rule matches, the profile you picked comes back.");
            ui.add_space(6.0);
            let profiles: Vec<String> = doc.lib.profiles.iter().map(|p| p.name.clone()).collect();
            let mut rules = doc.app().auto_switch.clone();
            let mut changed = false;
            let mut remove = None;
            for (k, r) in rules.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    changed |= ui.add(egui::TextEdit::singleline(&mut r.app).hint_text("game.exe").desired_width(180.0)).changed();
                    ui.label("→");
                    egui::ComboBox::from_id_salt(("rule", k)).selected_text(&r.profile).show_ui(ui, |ui| {
                        for p in &profiles {
                            changed |= ui.selectable_value(&mut r.profile, p.clone(), p).changed();
                        }
                    });
                    if ui::named(ui.add(ui::icon_button(ui, "trash", "")).on_hover_text("Remove rule"), "Remove rule").clicked() {
                        remove = Some(k);
                    }
                });
            }
            if let Some(k) = remove {
                rules.remove(k);
                changed = true;
            }
            if ui.button("+ Add rule").clicked() {
                rules.push(AutoSwitchRule { app: String::new(), profile: profiles.first().cloned().unwrap_or_default() });
                changed = true;
            }
            if changed {
                doc.edit_app(|a| a.auto_switch = rules);
            }
        });

        ui.add_space(12.0);
        ui::section(ui, "Connections");
        ui::card(ui, |ui| {
            ui.set_width(ui.available_width());
            let states = st.status.as_ref().map(|s| s.connections.clone()).unwrap_or_default();
            let manifests = preview.as_ref().map(|p| p.manifests()).unwrap_or_default();
            let settings = crate::connections::connection_settings(&manifests);
            crate::connections::device_section(ui, doc, &states, &settings);
            let names: Vec<String> = doc.app().connections.keys().cloned().collect();
            for p in crate::connections::secret_problems(ui.ctx(), names.into_iter()) {
                ui::caption(ui, p);
            }
        });

        ui.add_space(12.0);
        ui::section(ui, "Help");
        ui::card(ui, |ui| {
            ui.set_width(ui.available_width());
            report_problem(ui, doc, &st, preview.as_ref());
        });

        ui.add_space(12.0);
        ui::section(ui, "About");
        ui::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui::row(ui, &format!("OpenNexus {}", env!("CARGO_PKG_VERSION")), "MIT · not affiliated with Corsair", |ui| {
                if ui.button("Open config folder").clicked() {
                    ui::reveal_folder(&doc.root);
                }
            });
        });
    });
}

pub fn report_facts(
    st: &crate::daemon::DaemonState,
    preview: Option<&crate::preview::Preview>,
) -> opennexus_report::Facts {
    let status = st.status.as_ref();
    opennexus_report::Facts {
        from: "studio".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        daemon_version: status.map(|s| s.version.clone()),
        device: status.and_then(|s| s.device.clone()),
        device_error: match status {
            Some(s) => s.device_error.clone(),
            None => st
                .error
                .clone()
                .map(|e| format!("OpenNexus service not reachable: {e}")),
        },
        plugins: preview
            .map(|p| p.manifests())
            .unwrap_or_default()
            .iter()
            .map(|(m, bundled)| {
                let kinds: Vec<&str> = [(m.is_widget(), "widget"), (m.is_background(), "background")]
                    .into_iter()
                    .filter_map(|(on, k)| on.then_some(k))
                    .collect();
                format!(
                    "{} {} ({}, {})",
                    m.id,
                    m.version,
                    if *bundled { "built-in" } else { "third-party" },
                    kinds.join(" + ")
                )
            })
            .collect(),
    }
}

pub fn report_stamp() -> String {
    let t = opennexus_providers::now();
    format!(
        "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

fn report_problem(
    ui: &mut Ui,
    doc: &crate::doc::Doc,
    st: &crate::daemon::DaemonState,
    preview: Option<&crate::preview::Preview>,
) {
    type Last = Result<opennexus_report::Report, String>;
    let (include_id, last_id) = (
        egui::Id::unique("report-include-profiles"),
        egui::Id::unique("report-last"),
    );
    let mut include = ui.ctx().data(|d| d.get_temp::<bool>(include_id)).unwrap_or(false);
    ui::row(
        ui,
        "Report a problem",
        "Saves a zip of the logs and opens a GitHub issue to fill in",
        |ui| {
            if ui.button("Create report…").clicked() {
                let facts = report_facts(st, preview);
                let r = opennexus_report::create(
                    &doc.root,
                    &facts,
                    opennexus_report::Options {
                        include_profiles: include,
                    },
                    &report_stamp(),
                );
                match &r {
                    Ok(rep) => {
                        log::info!("problem report saved: {}", rep.zip.display());
                        if let Some(dir) = rep.zip.parent() {
                            ui::reveal_folder(dir);
                        }
                        ui::open_link(&rep.issue_url);
                    }
                    Err(e) => log::warn!("problem report failed: {e}"),
                }
                ui.ctx().data_mut(|d| d.insert_temp::<Last>(last_id, r));
            }
        },
    );
    if ui
        .checkbox(
            &mut include,
            "Include my profiles (screens, labels, actions; no images)",
        )
        .changed()
    {
        ui.ctx().data_mut(|d| d.insert_temp(include_id, include));
    }
    ui::caption(
        ui,
        "The report has the logs, versions, your OS, the strip and the installed plugins. Your home folder and account name are taken out. Nothing is sent: you choose what to attach.",
    );
    match ui.ctx().data(|d| d.get_temp::<Last>(last_id)) {
        Some(Ok(rep)) => {
            let name = rep
                .zip
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            ui::notice(ui, "info", |ui| {
                ui.label(RichText::new(format!("Saved {name}")).strong());
                ui::caption(
                    ui,
                    "Your browser opened a new issue with the details filled in. Describe what happened and drag the zip into it.",
                );
                ui.horizontal(|ui| {
                    if ui.button("Show file").clicked()
                        && let Some(dir) = rep.zip.parent()
                    {
                        ui::reveal_folder(dir);
                    }
                    if ui.button("Open the issue again").clicked() {
                        ui::open_link(&rep.issue_url);
                    }
                });
            });
        }
        Some(Err(e)) => ui::notice(ui, "warning", |ui| {
            ui.label(RichText::new("The report could not be saved").strong());
            ui::caption(ui, e);
        }),
        None => {}
    }
}

thread_local! {
    // Kept for 5 s: every check starts the service program.
    static AUTOSTART: std::cell::Cell<Option<(std::time::Instant, bool)>> = const { std::cell::Cell::new(None) };
}

fn autostart_enabled() -> bool {
    AUTOSTART.with(|c| {
        if let Some((t, v)) = c.get()
            && t.elapsed().as_secs() < 5
        {
            return v;
        }
        let v = crate::daemon::command()
            .and_then(|mut cmd| cmd.args(["--autostart", "status"]).output().ok())
            .is_some_and(|o| String::from_utf8_lossy(&o.stdout).contains(": on"));
        c.set(Some((std::time::Instant::now(), v)));
        v
    })
}

fn set_autostart(on: bool) {
    if let Some(mut cmd) = crate::daemon::command() {
        let _ = cmd.args(["--autostart", if on { "on" } else { "off" }]).status();
    }
    AUTOSTART.set(None);
}
