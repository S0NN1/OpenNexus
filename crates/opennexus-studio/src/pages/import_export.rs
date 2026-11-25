use std::collections::BTreeSet;
use std::path::Path;

use egui::{RichText, Ui, Vec2};
use opennexus_theme::egui_style::text;

use crate::app::App;
use crate::bundle::{self, Bundle, Clash, ExportOptions, ExportSummary};
use crate::doc::Doc;
use crate::preview::Preview;
use crate::ui::{self, col};

/// (doc version, ticked screens, background images, saved buttons).
type SummaryKey = (u64, BTreeSet<(usize, usize)>, bool, bool);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Profile(usize),
    New,
}

#[derive(Debug)]
pub struct State {
    /// (profile, screen) pairs; `None` until first shown, which ticks the current profile's.
    checked: Option<BTreeSet<(usize, usize)>>,
    background_images: bool,
    saved_buttons: bool,
    summary: Option<(SummaryKey, ExportSummary)>,
    /// (doc version, image count per screen per profile).
    image_counts: Option<(u64, Vec<Vec<usize>>)>,
    bundle: Option<Bundle>,
    risky: Vec<String>,
    untapped: Vec<String>,
    trusted: bool,
    bundle_id: u64,
    clash: Clash,
    target: Target,
    new_name: String,
    /// (colour token, text).
    export_msg: Option<(&'static str, String)>,
    import_msg: Option<(&'static str, String)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            checked: None,
            background_images: true,
            saved_buttons: false,
            summary: None,
            image_counts: None,
            bundle: None,
            risky: Vec::new(),
            untapped: Vec::new(),
            trusted: false,
            bundle_id: 0,
            clash: Clash::KeepBoth,
            target: Target::Profile(0),
            new_name: String::new(),
            export_msg: None,
            import_msg: None,
        }
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let App {
        doc,
        preview,
        import_export: st,
        ..
    } = app;
    let (Ok(doc), Some(preview)) = (doc.as_mut(), preview.as_mut()) else {
        return;
    };
    ui::page_title(
        ui,
        "Import & Export",
        "Move screens between machines as a .zip file",
        "tape-indigo",
    );
    ui.add_space(14.0);

    if let Some(p) = ui::dropped_files(ui.ctx()).into_iter().next() {
        open_bundle(st, doc, preview, &p);
    }

    let h = ui.available_height();
    ui.columns(2, |cols| {
        export_card(&mut cols[0], st, doc, h);
        import_card(&mut cols[1], st, doc, preview);
    });
}

fn card_header(ui: &mut Ui, icon: &'static str, title: &str) {
    ui.horizontal(|ui| {
        ui::pack_icon(ui, icon, 16.0, col(ui, "accent"));
        ui.label(RichText::new(title).text_style(text::headline()).strong());
    });
}

fn image_counts<'a>(st: &'a mut State, doc: &Doc) -> &'a Vec<Vec<usize>> {
    if st.image_counts.as_ref().is_none_or(|(v, _)| *v != doc.version) {
        let counts = doc
            .lib
            .profiles
            .iter()
            .map(|p| {
                p.screens
                    .iter()
                    .map(|s| {
                        s.images()
                            .map(|img| p.dir.join(img))
                            .filter(|f| f.is_file())
                            .collect::<BTreeSet<_>>()
                            .len()
                    })
                    .collect()
            })
            .collect();
        st.image_counts = Some((doc.version, counts));
    }
    &st.image_counts.as_ref().expect("set above").1
}

fn export_card(ui: &mut Ui, st: &mut State, doc: &mut Doc, h: f32) {
    let checked = st.checked.get_or_insert_with(|| {
        (0..doc.profile().screens.len())
            .map(|s| (doc.profile, s))
            .collect()
    });
    checked.retain(|&(p, s)| doc.lib.profiles.get(p).is_some_and(|pr| s < pr.screens.len()));

    ui::card(ui, |ui| {
        ui.set_width(ui.available_width());
        card_header(ui, "upload", "Export screens");
        ui::caption(ui, "Choose what to include. Images are copied into the archive.");
        ui.add_space(10.0);

        let counts = image_counts(st, doc).clone();
        let checked = st.checked.as_mut().expect("set above");
        egui::Frame::new()
            .stroke(egui::Stroke::new(1.0, col(ui, "separator")))
            .corner_radius(opennexus_theme::egui_style::radius("md"))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .max_height((h - 330.0).max(120.0))
                    .show(ui, |ui| {
                        for (pi, p) in doc.lib.profiles.iter().enumerate() {
                            let n = p.screens.len();
                            let ticked = (0..n).filter(|s| checked.contains(&(pi, *s))).count();
                            let mut all = ticked == n;
                            ui.horizontal(|ui| {
                                let r = ui.add(
                                    egui::Checkbox::new(&mut all, RichText::new(&p.name).strong())
                                        .indeterminate(ticked > 0 && ticked < n),
                                );
                                if r.changed() {
                                    for s in 0..n {
                                        if all {
                                            checked.insert((pi, s));
                                        } else {
                                            checked.remove(&(pi, s));
                                        }
                                    }
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui::caption(ui, ui::plural(n, "screen"));
                                });
                            });
                            for (si, s) in p.screens.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.add_space(20.0);
                                    let mut on = checked.contains(&(pi, si));
                                    if ui::checkbox(ui, &mut on, &s.name).changed() {
                                        if on {
                                            checked.insert((pi, si));
                                        } else {
                                            checked.remove(&(pi, si));
                                        }
                                    }
                                    let imgs = counts.get(pi).and_then(|c| c.get(si)).copied().unwrap_or(0);
                                    if imgs > 0 {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui::caption(ui, ui::plural(imgs, "image"));
                                            },
                                        );
                                    }
                                });
                            }
                        }
                    });
            });
        ui.add_space(10.0);
        ui::row(ui, "Include background images", "", |ui| {
            ui::switch(ui, &mut st.background_images, "Include background images")
        });
        ui.add_space(4.0);
        ui::row(
            ui,
            "Include saved buttons",
            &format!("{} in your library", doc.saved_buttons.len()),
            |ui| ui::switch(ui, &mut st.saved_buttons, "Include saved buttons"),
        );

        let items: Vec<(&opennexus_core::Profile, usize)> = st
            .checked
            .as_ref()
            .expect("set above")
            .iter()
            .map(|&(p, s)| (&doc.lib.profiles[p], s))
            .collect();
        let opts = ExportOptions {
            background_images: st.background_images,
            buttons: if st.saved_buttons {
                doc.saved_buttons.clone()
            } else {
                Vec::new()
            },
            library: doc.library_dir(),
        };
        let key = (
            doc.version,
            st.checked.clone().unwrap_or_default(),
            st.background_images,
            st.saved_buttons,
        );
        if st.summary.as_ref().is_none_or(|(k, _)| *k != key) {
            st.summary = Some((key, bundle::summarize(&items, &opts)));
        }
        let sum = &st.summary.as_ref().expect("set above").1;
        if let Some((kind, msg)) = &st.export_msg {
            ui.add_space(10.0);
            ui::notice(ui, kind, |ui| {
                ui.label(msg.as_str());
            });
        }
        if !sum.missing.is_empty() {
            ui.add_space(10.0);
            let names: Vec<String> = sum.missing.iter().map(|p| p.display().to_string()).collect();
            ui::notice(ui, "warning", |ui| {
                ui.label(format!("Not found, left out: {}", names.join(", ")));
            });
        }
        ui.add_space(14.0);
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            let empty = sum.screens == 0 && sum.buttons == 0;
            let mut export_clicked = false;
            ui.horizontal(|ui| {
                let mut parts = vec![ui::plural(sum.screens, "screen")];
                if sum.buttons > 0 {
                    parts.push(ui::plural(sum.buttons, "button"));
                }
                parts.push(ui::plural(sum.images, "image"));
                parts.push(format!("about {}", ui::human_size(sum.bytes)));
                ui::caption(ui, parts.join(" · "));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    export_clicked = ui
                        .add_enabled_ui(!empty, |ui| ui::primary(ui, "Export…"))
                        .inner
                        .clicked();
                });
            });
            if export_clicked {
                let default_name = match st
                    .checked
                    .as_ref()
                    .map(|c| c.iter().map(|&(p, _)| p).collect::<BTreeSet<_>>())
                {
                    Some(ps) if ps.len() == 1 => {
                        let p = &doc.lib.profiles[*ps.first().expect("one")];
                        let n = sum.screens;
                        if n == 1 {
                            let s = st
                                .checked
                                .as_ref()
                                .and_then(|c| c.first())
                                .map(|x| x.1)
                                .unwrap_or(0);
                            format!("{}-{}.zip", p.name, p.screens[s].name)
                        } else {
                            format!("{}.zip", p.name)
                        }
                    }
                    _ => "opennexus-screens.zip".into(),
                };
                let name = sanitize(&default_name);
                crate::dialog::open(ui.ctx(), export_dialog(), move || {
                    rfd::FileDialog::new()
                        .add_filter("OpenNexus screens", &["zip"])
                        .set_file_name(name)
                        .save_file()
                });
            }
            if let Some(dest) = crate::dialog::take(export_dialog()) {
                st.export_msg = Some(match bundle::export(&items, &opts, &dest) {
                    Ok(s) => (
                        "success",
                        format!(
                            "Exported {} and {} to {} ({})",
                            ui::plural(s.screens, "screen"),
                            ui::plural(s.images, "image"),
                            dest.file_name()
                                .map_or_else(String::new, |f| f.to_string_lossy().into_owned()),
                            ui::human_size(s.bytes)
                        ),
                    ),
                    Err(e) => ("danger", format!("Export failed: {e}")),
                });
            }
        });
    });
}

fn export_dialog() -> egui::Id {
    egui::Id::unique("export screens dialog")
}

fn import_dialog() -> egui::Id {
    egui::Id::unique("import screens dialog")
}

/// Replaces the characters Windows refuses in file names.
fn sanitize(name: &str) -> String {
    name.chars()
        .map(|c| {
            if r#"<>:"/\|?*"#.contains(c) || c.is_control() {
                '-'
            } else {
                c
            }
        })
        .collect()
}

fn open_bundle(st: &mut State, doc: &Doc, preview: &Preview, path: &Path) {
    match bundle::open(path) {
        Ok(b) => {
            st.bundle_id += 1;
            st.clash = Clash::KeepBoth;
            st.target = Target::Profile(doc.profile);
            let base = if b.source_profile.is_empty() {
                path.file_stem()
                    .map_or("Imported".into(), |s| s.to_string_lossy().into_owned())
            } else {
                b.source_profile.clone()
            };
            st.new_name = bundle::unique_label(&base, doc.lib.profiles.iter().map(|p| p.name.as_str()));
            st.risky = b.risky_actions();
            let manifests = preview.manifests();
            let picks = crate::connections::picks_connection(&manifests, &doc.app().connections);
            st.untapped = b.without_a_tap(picks);
            st.trusted = false;
            st.bundle = Some(b);
            st.import_msg = None;
        }
        Err(e) => st.import_msg = Some(("danger", format!("Could not open {}: {e}", path.display()))),
    }
}

fn import_card(ui: &mut Ui, st: &mut State, doc: &mut Doc, preview: &mut Preview) {
    ui::card(ui, |ui| {
        ui.set_width(ui.available_width());
        card_header(ui, "download", "Import screens");
        ui.add_space(10.0);
        drop_zone(ui, st, doc, preview);
        ui.add_space(12.0);

        if let Some((kind, msg)) = &st.import_msg {
            ui::notice(ui, kind, |ui| {
                ui.label(msg.as_str());
            });
            ui.add_space(8.0);
        }

        if st.bundle.is_some() {
            bundle_card(ui, st, doc, preview);
        }
    });
}

fn drop_zone(ui: &mut Ui, st: &mut State, doc: &Doc, preview: &Preview) {
    ui::drop_zone(ui, 140.0, true, |ui, hovering| {
        ui.add_space(10.0);
        ui::pack_icon(ui, "download", 22.0, col(ui, "accent"));
        ui.label(if hovering {
            "Release to open"
        } else {
            "Drop an OpenNexus .zip here"
        });
        ui::caption(ui, "or");
        if ui.button("Choose file…").clicked() {
            crate::dialog::open(ui.ctx(), import_dialog(), || {
                rfd::FileDialog::new()
                    .add_filter("OpenNexus screens", &["zip"])
                    .pick_file()
            });
        }
        if let Some(p) = crate::dialog::take(import_dialog()) {
            open_bundle(st, doc, preview, &p);
        }
    });
}

fn bundle_card(ui: &mut Ui, st: &mut State, doc: &mut Doc, preview: &mut Preview) {
    let installed: BTreeSet<String> = preview.manifests().into_iter().map(|(m, _)| m.id).collect();
    let mut cancel = false;
    let mut import = false;
    let b = st.bundle.as_ref().expect("checked by caller");
    egui::Frame::new()
        .fill(col(ui, "bg-surface-raised"))
        .stroke(egui::Stroke::new(1.0, col(ui, "separator")))
        .corner_radius(opennexus_theme::egui_style::radius("md"))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("▤").color(col(ui, "text-secondary")));
                ui.vertical(|ui| {
                    ui.label(RichText::new(&b.file_name).strong());
                    let mut parts = vec![ui::plural(b.preview.screens.len(), "screen")];
                    if !b.buttons.is_empty() {
                        parts.push(ui::plural(b.buttons.len(), "saved button"));
                    }
                    parts.push(ui::plural(b.images, "image"));
                    if !b.made_with.is_empty() {
                        parts.push(format!("made with {}", b.made_with));
                    }
                    ui::caption(ui, parts.join(" · "));
                });
            });
            ui.add_space(6.0);
            for (k, s) in b.preview.screens.iter().enumerate().take(6) {
                let tex = preview.thumbnail(ui.ctx(), usize::MAX - 1, &b.preview, k, st.bundle_id);
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 90.0).min(320.0);
                    ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::new(w, w * 48.0 / 640.0)).corner_radius(4));
                    ui::caption(ui, &s.name);
                });
            }
            if b.preview.screens.len() > 6 {
                ui::caption(ui, format!("and {} more", b.preview.screens.len() - 6));
            }

            let missing: Vec<&str> = b
                .plugins
                .iter()
                .filter(|p| !installed.contains(*p))
                .map(String::as_str)
                .collect();
            if !missing.is_empty() {
                ui.add_space(6.0);
                ui::notice(ui, "warning", |ui| {
                    ui.label(format!(
                        "Uses plugins that are not installed: {}. Those widgets show a placeholder until you install them.",
                        missing.join(", ")
                    ));
                });
            }

            if let Target::Profile(pi) = st.target {
                let clashes = b.clashes(&doc.lib.profiles[pi]);
                if !clashes.is_empty() {
                    ui.add_space(6.0);
                    let pname = doc.lib.profiles[pi].name.clone();
                    ui::notice(ui, "warning", |ui| {
                        ui.label(match clashes.as_slice() {
                            [one] => format!("A screen named \"{one}\" already exists in {pname}."),
                            many => format!(
                                "Screens named {} already exist in {pname}.",
                                many.iter().map(|n| format!("\"{n}\"")).collect::<Vec<_>>().join(", ")
                            ),
                        });
                        ui.add_space(4.0);
                        ui.scope(|ui| {
                            ui.set_max_width(240.0);
                            let opts = [Clash::KeepBoth, Clash::Replace, Clash::Skip];
                            let sel = opts.iter().position(|c| *c == st.clash).unwrap_or(0);
                            if let Some(i) = ui::segmented(ui, &["Keep both", "Replace", "Skip"], sel, &[]) {
                                st.clash = opts[i];
                            }
                        });
                    });
                }
            }

            let asks = !st.risky.is_empty() || !st.untapped.is_empty();
            if asks {
                ui.add_space(6.0);
                risky_notice(ui, &st.risky, &st.untapped, &mut st.trusted);
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui::caption(ui, "Import into");
                let label = match st.target {
                    Target::Profile(i) => doc.lib.profiles[i].name.clone(),
                    Target::New => "New profile".into(),
                };
                egui::ComboBox::from_id_salt("import-into")
                    .selected_text(label)
                    .width(150.0)
                    .show_ui(ui, |ui| {
                        for (i, p) in doc.lib.profiles.iter().enumerate() {
                            ui.selectable_value(&mut st.target, Target::Profile(i), &p.name);
                        }
                        ui.separator();
                        ui.selectable_value(&mut st.target, Target::New, "New profile");
                    });
                if st.target == Target::New {
                    ui.add(egui::TextEdit::singleline(&mut st.new_name).desired_width(120.0));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let allowed = !asks || st.trusted;
                    import = ui
                        .add_enabled_ui(allowed, |ui| ui::primary(ui, "Import"))
                        .inner
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        });
    if cancel {
        st.bundle = None;
    }
    if import {
        let b = st.bundle.take().expect("shown above");
        st.import_msg = Some(match do_import(&b, st, doc) {
            Ok(msg) => ("success", msg),
            Err(e) => {
                st.bundle = Some(b);
                ("danger", format!("Import failed: {e}"))
            }
        });
    }
}

/// Shown before importing, since a shared file can label a harmful command as anything.
fn risky_notice(ui: &mut Ui, risky: &[String], untapped: &[String], trusted: &mut bool) {
    const SHOWN: usize = 8;
    ui::notice(ui, "warning", |ui| {
        let entry = |ui: &mut Ui, line: &String| ui.label(RichText::new(format!("• {line}")).monospace());
        if !risky.is_empty() {
            ui.label("Buttons in this file act beyond the strip when tapped:");
        }
        for line in risky.iter().take(SHOWN) {
            entry(ui, line);
        }
        if risky.len() > SHOWN {
            ui::caption(ui, format!("and {} more", risky.len() - SHOWN));
        }
        if !untapped.is_empty() {
            if !risky.is_empty() {
                ui.add_space(4.0);
            }
            ui.label("These use your connections without a tap:");
            egui::ScrollArea::vertical()
                .id_salt("import-untapped")
                .max_height(160.0)
                .show(ui, |ui| {
                    for line in untapped {
                        entry(ui, line);
                    }
                });
        }
        ui.add_space(4.0);
        let trust = if untapped.is_empty() {
            "I trust these actions"
        } else {
            "I trust what this file does"
        };
        ui::checkbox(ui, trusted, trust);
    });
}

fn do_import(b: &Bundle, st: &State, doc: &mut Doc) -> Result<String, String> {
    let target = match st.target {
        Target::Profile(i) => i,
        Target::New => {
            doc.new_profile(&st.new_name)?;
            doc.profile
        }
    };
    if doc.profile != target {
        doc.select_profile(target);
    }
    let skipped = if st.target != Target::New && st.clash == Clash::Skip {
        b.clashes(doc.profile()).len()
    } else {
        0
    };
    let screens = b.localize(&doc.profile().dir)?;
    // Every copy that can fail comes before the screens change.
    let added_buttons = doc.import_buttons(b.buttons.clone(), &b.preview.dir)?;
    let n = screens.len() - skipped;
    if st.target == Target::New {
        doc.fill_new_profile(screens);
    } else if n > 0 {
        doc.import_screens(screens, st.clash);
    }
    let mut msg = format!("Imported {} into {}", ui::plural(n, "screen"), doc.profile().name);
    if skipped > 0 {
        msg.push_str(&format!(" (skipped {})", ui::plural(skipped, "existing screen")));
    }
    if added_buttons > 0 {
        msg.push_str(&format!(
            " and {} into the library",
            ui::plural(added_buttons, "button")
        ));
    }
    Ok(msg)
}
