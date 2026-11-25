//! Edits to the active theme's file are picked up when the studio is next drawn; nothing polls
//! while it is idle.

use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use opennexus_core::Appearance;
use opennexus_theme::Mode;
use opennexus_theme::custom;
use opennexus_theme::egui_style as es;

const CHECK_EVERY: Duration = Duration::from_millis(500);

fn error_id() -> egui::Id {
    egui::Id::unique("theme-error")
}

pub fn error(ctx: &egui::Context) -> Option<String> {
    ctx.data(|d| d.get_temp::<Option<String>>(error_id())).flatten()
}

/// A broken theme falls back to following the system; [`error`] then says why.
pub fn apply(ctx: &egui::Context, root: &Path, appearance: &Appearance) {
    let result = custom::apply_appearance(root, appearance);
    if let Err(e) = &result {
        log::warn!("theme {:?} not used: {e}", appearance.as_str());
    }
    es::restyle(ctx);
    let pref = match (appearance, custom::active()) {
        (Appearance::Theme(_), Some(t)) => match t.base {
            Mode::Dark => egui::ThemePreference::Dark,
            Mode::Light => egui::ThemePreference::Light,
        },
        (Appearance::Light, _) => egui::ThemePreference::Light,
        (Appearance::Dark, _) => egui::ThemePreference::Dark,
        _ => egui::ThemePreference::System,
    };
    ctx.set_theme(pref);
    ctx.data_mut(|d| d.insert_temp(error_id(), result.err()));
}

#[derive(Debug)]
pub struct Watch {
    checked: Instant,
    stamp: Option<(String, Option<SystemTime>)>,
}

impl Default for Watch {
    fn default() -> Self {
        Self {
            checked: Instant::now(),
            stamp: None,
        }
    }
}

impl Watch {
    pub fn changed(&mut self, root: &Path, appearance: &Appearance) -> bool {
        let Appearance::Theme(id) = appearance else {
            self.stamp = None;
            return false;
        };
        if self.checked.elapsed() < CHECK_EVERY {
            return false;
        }
        self.checked = Instant::now();
        let mtime = std::fs::metadata(custom::user_path(root, id))
            .and_then(|m| m.modified())
            .ok();
        let now = Some((id.clone(), mtime));
        match &self.stamp {
            Some((was, _)) if was != id => {
                // Another theme was chosen; `apply` already ran for it.
                self.stamp = now;
                false
            }
            Some(old) if now.as_ref() != Some(old) => {
                self.stamp = now;
                true
            }
            Some(_) => false,
            None => {
                self.stamp = now;
                false
            }
        }
    }
}
