use std::path::PathBuf;
use std::time::Duration;

use egui::{Margin, RichText, Stroke, Ui};
use opennexus_ipc::{DeviceProblem, Status};
use opennexus_theme::egui_style::{self as es, text};

use crate::daemon::Daemon;
use crate::doc::Doc;
use crate::pages::{self, Page};
use crate::preview::Preview;
use crate::ui::{self, col};

pub struct App {
    pub doc: Result<Doc, String>,
    pub root: PathBuf,
    pub page: Page,
    pub daemon: Daemon,
    pub preview: Option<Preview>,
    pub live_on_device: bool,
    pub new_profile_name: Option<String>,
    rename_profile: Option<String>,
    confirm_delete: bool,
    /// The unsaved action edit that held a quit back.
    confirm_quit: Option<crate::action_drafts::Draft>,
    quit_anyway: bool,
    start_error: Option<String>,
    pub editor: pages::editor::EditorState,
    pub import_export: pages::import_export::State,
    pub plugins: pages::plugins::State,
    pub libraries: pages::libraries::State,
    theme_watch: crate::theme::Watch,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, root: PathBuf) -> Self {
        es::apply(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        let daemon = Daemon::spawn(move || ctx.request_repaint());
        // The studio can start before the daemon ever ran (the macOS app does).
        let doc = opennexus_core::config::ensure_seeded(&root)
            .map_err(|e| format!("cannot create the config in {}: {e}", root.display()))
            .and_then(|()| Doc::load(&root));
        let preview = doc.as_ref().ok().map(Preview::new);
        crate::theme::apply(
            &cc.egui_ctx,
            &root,
            &doc.as_ref()
                .map(|d| d.app().appearance.clone())
                .unwrap_or_default(),
        );
        Self {
            doc,
            root,
            page: Page::Editor,
            daemon,
            preview,
            live_on_device: true,
            new_profile_name: None,
            rename_profile: None,
            confirm_delete: false,
            confirm_quit: None,
            quit_anyway: false,
            start_error: None,
            editor: Default::default(),
            import_export: Default::default(),
            plugins: Default::default(),
            libraries: Default::default(),
            theme_watch: Default::default(),
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            brand_mark(ui, 18.0);
            ui.label(RichText::new("OpenNexus").text_style(text::headline()).strong());
        });
        ui.add_space(10.0);
        if !self.all_connected() {
            self.status_card(ui);
        }
        ui.add_space(12.0);

        if let Ok(doc) = &mut self.doc {
            ui::caption(ui, "Profile");
            let names: Vec<String> = doc.lib.profiles.iter().map(|p| p.name.clone()).collect();
            let mut chosen = None;
            let mut dup = false;
            ui.horizontal(|ui| {
                // Room for the overflow button, so it ends on the sidebar's inset.
                let s = ui.spacing();
                let menu_w = 16.0 + 2.0 * s.button_padding.x + s.item_spacing.x;
                egui::ComboBox::from_id_salt("profile")
                    .width(ui.available_width() - menu_w)
                    .selected_text(&names[doc.profile])
                    .show_ui(ui, |ui| {
                        for (i, n) in names.iter().enumerate() {
                            if ui.selectable_label(i == doc.profile, n).clicked() {
                                chosen = Some(i);
                            }
                        }
                        ui.separator();
                        if ui.button("New profile…").clicked() {
                            self.new_profile_name = Some(String::new());
                        }
                    });
                let menu = ui.menu_image_button(ui::overflow_icon(ui), |ui| {
                    if ui.button("Rename…").clicked() {
                        self.rename_profile = Some(names[doc.profile].clone());
                        ui.close();
                    }
                    if ui.button("Duplicate").clicked() {
                        dup = true;
                        ui.close();
                    }
                    ui.separator();
                    let last = names.len() <= 1;
                    let del = ui
                        .add_enabled(
                            !last,
                            egui::Button::new(RichText::new("Delete…").color(col(ui, "danger"))),
                        )
                        .on_disabled_hover_text("The last profile can't be deleted");
                    if last {
                        ui::caption(ui, "The only profile can't be deleted");
                    }
                    if del.clicked() {
                        self.confirm_delete = true;
                        ui.close();
                    }
                });
                ui::named(menu.response, "Profile actions");
            });
            if let Some(i) = chosen {
                doc.select_profile(i);
            }
            if dup && let Err(e) = doc.duplicate_profile(doc.profile) {
                doc.last_error = Some(e);
            }
        }
        ui.add_space(12.0);

        for p in Page::ALL {
            if ui::nav_item(ui, p.icon(), p.tape(), p.label(), self.page == p).clicked() {
                // An old search would greet the person with "No buttons match".
                if p == Page::Editor && self.page != Page::Editor {
                    self.editor.search.clear();
                }
                self.page = p;
            }
        }

        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            let st = self.daemon.state();
            if let Some(s) = st.status.as_ref().filter(|s| s.device.is_some()) {
                ui.horizontal(|ui| {
                    ui::dot(ui, col(ui, "success"));
                    ui::caption(ui, "Nexus connected").on_hover_text(format!(
                        "OpenNexus service {} · brightness {} %",
                        s.version, s.brightness
                    ));
                });
            }
            let draft = self
                .doc
                .as_ref()
                .ok()
                .and_then(|doc| self.editor.drafts.unsaved(doc));
            if let (Some(d), Ok(doc)) = (draft, &mut self.doc) {
                let go = ui
                    .add(
                        egui::Label::new(
                            RichText::new(format!("Not saved: {}", d.what))
                                .text_style(text::caption())
                                .color(col(ui, "warning")),
                        )
                        .wrap()
                        .sense(egui::Sense::click()),
                    )
                    .on_hover_text("Show it")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if go.clicked() {
                    crate::pages::editor::show_draft(ui.ctx(), doc, &d);
                    self.page = Page::Editor;
                }
            } else if let Ok(doc) = &self.doc {
                let focused = crate::pages::editor::focused(ui.ctx());
                let saved = if self.editor.drafts.editing(focused).is_some() {
                    "Editing: saves when you leave the field".to_string()
                } else if let Some(e) = &doc.last_error {
                    // Before "Saving…": an edit that couldn't be written stays unsaved.
                    e.clone()
                } else if doc.has_unsaved() {
                    "Saving…".to_string()
                } else {
                    "All changes saved".to_string()
                };
                ui::caption(ui, saved);
            }
        });
    }

    fn all_connected(&self) -> bool {
        self.daemon.state().status.is_some_and(|s| s.device.is_some())
    }

    fn status_card(&mut self, ui: &mut Ui) {
        let st = self.daemon.state();
        let (dot, title, sub) = match &st.status {
            Some(s) if s.device.is_some() => (
                "success",
                "Nexus connected".to_string(),
                format!("Brightness {} %", s.brightness),
            ),
            Some(s) => {
                let (title, sub, _) = device_problem(s);
                ("warning", title.to_string(), sub.to_string())
            }
            None => (
                "danger",
                "The OpenNexus service isn't running".into(),
                "Your strip won't update until it does.".into(),
            ),
        };
        let raw = st
            .status
            .as_ref()
            .and_then(|s| s.device_error.clone())
            .or(st.error.clone())
            .unwrap_or_default();
        egui::Frame::new()
            .fill(col(ui, "bg-surface"))
            .stroke(Stroke::new(1.0, col(ui, "separator")))
            .corner_radius(es::radius("md"))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    ui::dot(ui, col(ui, dot));
                    ui.add(
                        egui::Label::new(RichText::new(title).text_style(text::callout()).strong()).wrap(),
                    );
                });
                let sub = ui::caption(ui, sub);
                if !raw.is_empty() {
                    sub.on_hover_text(raw);
                }
                if st.status.is_some() {
                    self.start_error = None;
                    return;
                }
                if crate::daemon::command().is_none() {
                    ui::caption(
                        ui,
                        "The service program isn't next to the studio. Reinstall OpenNexus to restore it.",
                    );
                    return;
                }
                ui.add_space(4.0);
                // The Editor's own banner has the primary "Start service"; a page keeps one primary action.
                let start = if self.page == Page::Editor {
                    ui.button("Start service")
                } else {
                    ui::primary(ui, "Start service")
                };
                if start.clicked() {
                    self.start_error = crate::daemon::start(&self.root).err();
                }
                if let Some(e) = &self.start_error {
                    ui.label(
                        RichText::new(format!("It didn't start: {e}. Try reinstalling OpenNexus."))
                            .text_style(text::caption())
                            .color(col(ui, "danger")),
                    );
                }
            });
    }

    fn new_profile_dialog(&mut self, ctx: &egui::Context) {
        let Some(name) = &mut self.new_profile_name else {
            return;
        };
        let mut open = true;
        let (mut create, mut cancel) = (false, false);
        egui::Window::new("New profile")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label("Name");
                let r = ui.text_edit_singleline(name);
                r.request_focus();
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    create = true;
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui::primary(ui, "Create").clicked() {
                        create = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if create && let Ok(doc) = &mut self.doc {
            match doc.new_profile(name) {
                Ok(()) => self.new_profile_name = None,
                Err(e) => doc.last_error = Some(e),
            }
            return;
        }
        if !open || cancel || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.new_profile_name = None;
        }
    }
}

impl App {
    fn rename_profile_dialog(&mut self, ctx: &egui::Context) {
        let (Some(name), Ok(doc)) = (&mut self.rename_profile, &mut self.doc) else {
            return;
        };
        let mut open = true;
        let (mut save, mut cancel) = (false, false);
        let mut error = None;
        egui::Window::new("Rename profile")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                let r = ui.text_edit_singleline(name);
                r.request_focus();
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    save = true;
                }
                ui::caption(
                    ui,
                    "Buttons and foreground-app rules for this profile follow the new name.",
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui::primary(ui, "Rename").clicked() {
                        save = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if save {
            match doc.rename_profile(doc.profile, name) {
                Ok(()) => self.rename_profile = None,
                Err(e) => error = Some(e),
            }
        }
        if let Some(e) = error {
            doc.last_error = Some(e);
        }
        if !open || cancel || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.rename_profile = None;
        }
    }

    /// Asks first: an action edit that isn't valid yet can't be saved, so quitting loses it.
    fn quit_dialog(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested())
            && !self.quit_anyway
            && let Ok(doc) = &self.doc
            && let Some(d) = self.editor.drafts.unsaved(doc)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm_quit = Some(d);
        }
        let Some(d) = self.confirm_quit.clone() else {
            return;
        };
        let (mut go, mut quit) = (false, false);
        let modal = egui::Modal::new(egui::Id::unique("quit-with-draft"))
            .frame(
                egui::Frame::popup(&ctx.global_style())
                    .inner_margin(Margin::same(18))
                    .corner_radius(es::radius("lg")),
            )
            .show(ctx, |ui| {
                ui.set_max_width(360.0);
                ui.label(
                    RichText::new(format!("Quit without {}?", d.what))
                        .text_style(text::headline())
                        .strong(),
                );
                ui.add_space(6.0);
                ui.label("It isn't valid yet, so it hasn't been saved. The button keeps its saved action.");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui::primary(ui, "Show it").clicked() {
                        go = true;
                    }
                    if ui.button("Quit anyway").clicked() {
                        quit = true;
                    }
                });
            });
        if go || modal.should_close() {
            if let Ok(doc) = &mut self.doc {
                crate::pages::editor::show_draft(ctx, doc, &d);
            }
            self.page = Page::Editor;
            self.confirm_quit = None;
        }
        if quit {
            self.quit_anyway = true;
            self.confirm_quit = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Asks first: deleting a profile can't be undone in the app.
    fn delete_profile_dialog(&mut self, ctx: &egui::Context) {
        if !self.confirm_delete {
            return;
        }
        let Ok(doc) = &mut self.doc else { return };
        let p = doc.profile();
        let (name, screens) = (p.name.clone(), p.screens.len());
        let rules = doc.profile_uses(doc.profile).rules;
        let left = doc.profile_still_used(doc.profile);
        let mut open = true;
        let (mut delete, mut cancel) = (false, false);
        let modal = egui::Modal::new(egui::Id::unique("delete-profile"))
            .frame(
                egui::Frame::popup(&ctx.global_style())
                    .inner_margin(Margin::same(18))
                    .corner_radius(es::radius("lg")),
            )
            .show(ctx, |ui| {
                ui.set_max_width(360.0);
                ui.label(
                    RichText::new(format!("Delete {name}?"))
                        .text_style(text::headline())
                        .strong(),
                );
                ui.add_space(6.0);
                let mut what = format!("Its {} will be removed", ui::plural(screens, "screen"));
                if rules > 0 {
                    what += &format!(", along with {}", ui::plural(rules, "foreground-app rule"));
                }
                ui.label(format!("{what}."));
                if let Some(left) = &left {
                    ui.label(format!("{left}."));
                }
                ui::caption(
                    ui,
                    "The folder moves to the trash folder in your config, so it can be restored by hand.",
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Delete profile").color(col(ui, "text-on-accent")),
                            )
                            .fill(col(ui, "danger")),
                        )
                        .clicked()
                    {
                        delete = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        open &= !modal.should_close();
        if delete && let Err(e) = doc.delete_profile(doc.profile) {
            doc.last_error = Some(e);
        }
        if delete || cancel || !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.confirm_delete = false;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Ok(doc) = &mut self.doc {
            crate::motion::set_reduced(
                &ctx,
                doc.app()
                    .reduce_motion
                    .resolve(opennexus_platform::system_reduced_motion),
            );
            // One undo step per focused text field, or per pointer press (a slider drag).
            let gesture = ctx.memory(|m| m.focused()).map(|id| id.value()).or_else(|| {
                ctx.input(|i| {
                    i.pointer
                        .any_down()
                        .then(|| i.pointer.press_start_time().map(f64::to_bits))
                        .flatten()
                })
            });
            doc.set_gesture(gesture);
            if self.theme_watch.changed(&self.root, &doc.app().appearance) {
                crate::theme::apply(&ctx, &self.root, &doc.app().appearance);
                if let Some(p) = &mut self.preview {
                    p.restyle();
                }
            }
            let (undo, redo) = ctx.input_mut(|i| {
                let redo = i.consume_shortcut(&egui::KeyboardShortcut::new(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::Z,
                )) || i.consume_shortcut(&egui::KeyboardShortcut::new(
                    egui::Modifiers::COMMAND,
                    egui::Key::Y,
                ));
                let undo = i.consume_shortcut(&egui::KeyboardShortcut::new(
                    egui::Modifiers::COMMAND,
                    egui::Key::Z,
                ));
                (undo, redo)
            });
            // Undo and redo restore saved actions, so drafts typed over the old ones go.
            if undo {
                doc.undo();
                self.editor.drafts.clear();
            }
            if redo {
                doc.redo();
                self.editor.drafts.clear();
            }
            let closing = ctx.input(|i| i.viewport().close_requested());
            self.editor
                .drafts
                .commit(doc, pages::editor::focused(&ctx), closing);
            doc.reload_if_changed();
            if doc.autosave() && self.live_on_device {
                self.daemon.send(opennexus_ipc::Request::Reload);
            }
            if doc.has_unsaved() {
                ctx.request_repaint_after(Duration::from_millis(450));
            }
        }

        egui::Panel::left("sidebar")
            .exact_size(232.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(col(ui, "bg-sidebar"))
                    .inner_margin(Margin::same(14)),
            )
            .show(ui, |ui| self.sidebar(ui));

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(col(ui, "bg-canvas")))
            .show(ui, |ui| match &mut self.doc {
                Err(e) => {
                    ui.add_space(40.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("Couldn't open your settings").text_style(text::title()));
                        ui::caption(
                            ui,
                            "A file in the config folder couldn't be read. Fix or remove it, then reopen the studio.",
                        );
                        ui.add_space(8.0);
                        ui::caption(ui, e.to_string());
                        ui.add_space(8.0);
                        if ui.button("Open config folder").clicked() {
                            ui::reveal_folder(&self.root);
                        }
                    });
                }
                Ok(_) => pages::show(self, ui),
            });

        self.new_profile_dialog(&ctx);
        self.rename_profile_dialog(&ctx);
        self.delete_profile_dialog(&ctx);
        self.quit_dialog(&ctx);
    }

    fn on_exit(&mut self) {
        if let Ok(doc) = &mut self.doc {
            doc.flush();
        }
    }
}

/// Title, advice, and whether they say enough without the raw error.
pub(crate) fn device_problem(status: &Status) -> (&'static str, &'static str, bool) {
    // The daemon is on this machine, so its platform is ours.
    advice(status, cfg!(target_os = "linux"))
}

fn advice(status: &Status, linux: bool) -> (&'static str, &'static str, bool) {
    let problem = status
        .device_problem
        .or_else(|| status.device_error.as_deref().and_then(problem_from_text));
    match problem {
        Some(DeviceProblem::InUse) => (
            "Nexus in use by iCUE",
            "Quit iCUE, including its tray icon. OpenNexus connects by itself once the strip is free.",
            true,
        ),
        Some(DeviceProblem::NotFound) if linux => (
            "Nexus not found",
            "Is it plugged in? On Linux, the udev rule from the package must be installed.",
            true,
        ),
        Some(DeviceProblem::NotFound) => (
            "Nexus not found",
            "Is it plugged in? OpenNexus connects by itself when it is.",
            true,
        ),
        Some(DeviceProblem::CantOpen) => (
            "Can't open the Nexus",
            "Another program may be using it. Unplug it and plug it back in.",
            true,
        ),
        None => (
            "Looking for your Nexus…",
            "It connects by itself once it's plugged in.",
            true,
        ),
        Some(DeviceProblem::Other | DeviceProblem::Unknown) => (
            "The Nexus reported a problem",
            "OpenNexus keeps retrying. If this stays, unplug the strip and plug it back in.",
            false,
        ),
    }
}

/// For daemons older than [`Status::device_problem`], such as one still running after an
/// upgrade: matches the phrases their errors used.
fn problem_from_text(error: &str) -> Option<DeviceProblem> {
    if error.contains("quit it first") || error.contains("iCUE is running") {
        Some(DeviceProblem::InUse)
    } else if error.contains("not found") {
        Some(DeviceProblem::NotFound)
    } else if error.contains("could not open") {
        Some(DeviceProblem::CantOpen)
    } else if error.is_empty() {
        None
    } else {
        Some(DeviceProblem::Other)
    }
}

fn brand_mark(ui: &mut Ui, size: f32) {
    const CHIP: egui::Color32 = egui::Color32::from_rgb(0xf2, 0xa9, 0x3b);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let u = size / 16.0;
    let r = |x0: f32, y0: f32, x1: f32, y1: f32| {
        egui::Rect::from_min_max(
            rect.min + egui::vec2(x0, y0) * u,
            rect.min + egui::vec2(x1, y1) * u,
        )
    };
    let p = ui.painter();
    p.rect_stroke(
        r(1.5, 7.5, 14.5, 12.5),
        1.5 * u,
        Stroke::new(u, col(ui, "text-primary")),
        egui::StrokeKind::Middle,
    );
    p.rect_filled(r(6.5, 6.5, 11.5, 8.5), 0.0, col(ui, "bg-sidebar"));
    p.rect_filled(r(7.5, 2.0, 10.5, 10.0), 0.75 * u, CHIP);
}

#[cfg(test)]
mod tests {
    use super::*;

    const IN_USE: (&str, &str, bool) = (
        "Nexus in use by iCUE",
        "Quit iCUE, including its tray icon. OpenNexus connects by itself once the strip is free.",
        true,
    );
    const NOT_FOUND_LINUX: (&str, &str, bool) = (
        "Nexus not found",
        "Is it plugged in? On Linux, the udev rule from the package must be installed.",
        true,
    );
    const NOT_FOUND: (&str, &str, bool) = (
        "Nexus not found",
        "Is it plugged in? OpenNexus connects by itself when it is.",
        true,
    );
    const CANT_OPEN: (&str, &str, bool) = (
        "Can't open the Nexus",
        "Another program may be using it. Unplug it and plug it back in.",
        true,
    );
    const LOOKING: (&str, &str, bool) = (
        "Looking for your Nexus…",
        "It connects by itself once it's plugged in.",
        true,
    );
    const PROBLEM: (&str, &str, bool) = (
        "The Nexus reported a problem",
        "OpenNexus keeps retrying. If this stays, unplug the strip and plug it back in.",
        false,
    );

    fn status(problem: Option<DeviceProblem>, error: Option<&str>) -> Status {
        Status {
            device_problem: problem,
            device_error: error.map(Into::into),
            ..Status::default()
        }
    }

    #[test]
    fn each_kind_of_device_problem_has_its_advice() {
        // The text says something else on purpose: only the kind counts.
        let of = |p, linux| advice(&status(Some(p), Some("could not open: quit it first")), linux);
        for linux in [false, true] {
            assert_eq!(of(DeviceProblem::InUse, linux), IN_USE);
            assert_eq!(of(DeviceProblem::CantOpen, linux), CANT_OPEN);
            assert_eq!(of(DeviceProblem::Other, linux), PROBLEM);
            assert_eq!(of(DeviceProblem::Unknown, linux), PROBLEM);
        }
        assert_eq!(of(DeviceProblem::NotFound, true), NOT_FOUND_LINUX);
        assert_eq!(of(DeviceProblem::NotFound, false), NOT_FOUND);
        assert_eq!(advice(&status(None, None), false), LOOKING);
    }

    #[test]
    fn an_older_daemon_is_still_understood_by_its_error_text() {
        let of = |e, linux| advice(&status(None, Some(e)), linux);
        let busy = "could not open the iCUE Nexus: x. If iCUE is running, quit it first: only one program can drive the Nexus.";
        assert_eq!(of(busy, false), IN_USE);
        assert_eq!(of("iCUE Nexus not found. Is it plugged in?", false), NOT_FOUND);
        assert_eq!(
            of(
                "iCUE Nexus not found. Is it plugged in, and is packaging/udev/70-opennexus.rules installed?",
                true
            ),
            NOT_FOUND_LINUX
        );
        assert_eq!(
            of("could not open the iCUE Nexus: x. Is it plugged in?", false),
            CANT_OPEN
        );
        assert_eq!(of("HID error: x", false), PROBLEM);
        assert_eq!(of("", false), LOOKING);
    }
}
