pub mod device;
pub mod editor;
pub mod import_export;
pub mod libraries;
pub mod plugins;

use egui::{Margin, Ui};

use crate::app::App;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Editor,
    Libraries,
    ImportExport,
    Plugins,
    Device,
}

impl Page {
    pub const ALL: [Page; 5] = [
        Page::Editor,
        Page::Libraries,
        Page::ImportExport,
        Page::Plugins,
        Page::Device,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Page::Editor => "Editor",
            Page::Libraries => "Libraries",
            Page::ImportExport => "Import & Export",
            Page::Plugins => "Plugins",
            Page::Device => "Device",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Page::Editor => "pencil",
            Page::Libraries => "layout-grid",
            Page::ImportExport => "arrows-up-down",
            Page::Plugins => "bolt",
            Page::Device => "settings",
        }
    }

    pub fn tape(self) -> &'static str {
        match self {
            Page::Editor => "tape-saffron",
            Page::Libraries => "tape-teal",
            Page::ImportExport => "tape-indigo",
            Page::Plugins => "tape-brick",
            Page::Device => "tape-graphite",
        }
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    egui::Frame::new()
        .inner_margin(Margin::symmetric(24, 18))
        .show(ui, |ui| match app.page {
            Page::Editor => editor::show(app, ui),
            Page::Libraries => libraries::show(app, ui),
            Page::ImportExport => import_export::show(app, ui),
            Page::Plugins => plugins::show(app, ui),
            Page::Device => device::show(app, ui),
        });
}
