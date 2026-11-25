use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle, Vec2, Visuals};

use crate::{Color, Mode, Tokens};

pub fn c(mode: Mode, name: &str) -> Color32 {
    let Color([r, g, b, a]) = Tokens::get().color(mode, name);
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

pub fn radius(name: &str) -> CornerRadius {
    CornerRadius::same(Tokens::get().radius(name).min(255.0) as u8)
}

pub mod text {
    use egui::TextStyle;
    pub fn large_title() -> TextStyle {
        TextStyle::Name("large-title".into())
    }
    pub fn title() -> TextStyle {
        TextStyle::Name("title".into())
    }
    pub fn headline() -> TextStyle {
        TextStyle::Name("headline".into())
    }
    pub fn callout() -> TextStyle {
        TextStyle::Name("callout".into())
    }
    pub fn caption() -> TextStyle {
        TextStyle::Name("caption".into())
    }
}

pub fn semibold() -> FontFamily {
    FontFamily::Name("inter-semibold".into())
}

pub fn tape() -> FontFamily {
    FontFamily::Name("tape".into())
}

/// egui's own fonts stay as fallbacks for the symbols and emoji Inter doesn't have.
pub fn fonts() -> egui::FontDefinitions {
    use crate::fonts::{BARLOW_CONDENSED_BOLD, INTER_REGULAR, INTER_SEMIBOLD};
    use std::sync::Arc;
    let mut f = egui::FontDefinitions::default();
    f.font_data.insert(
        "inter-regular".into(),
        Arc::new(egui::FontData::from_static(INTER_REGULAR)),
    );
    f.font_data.insert(
        "inter-semibold".into(),
        Arc::new(egui::FontData::from_static(INTER_SEMIBOLD)),
    );
    f.font_data.insert(
        "barlow-condensed-bold".into(),
        Arc::new(egui::FontData::from_static(BARLOW_CONDENSED_BOLD)),
    );
    let fallbacks = f
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let with = |first: &str| {
        std::iter::once(first.to_string())
            .chain(fallbacks.iter().cloned())
            .collect()
    };
    f.families.insert(FontFamily::Proportional, with("inter-regular"));
    f.families.insert(semibold(), with("inter-semibold"));
    f.families.insert(tape(), with("barlow-condensed-bold"));
    f
}

pub fn style(mode: Mode) -> egui::Style {
    let t = Tokens::get();
    let col = |n: &str| c(mode, n);
    let mut s = egui::Style::default();

    let size = |n: &str| t.type_num(&format!("{n}-size"));
    s.text_styles = [
        (
            TextStyle::Body,
            FontId::new(size("body"), FontFamily::Proportional),
        ),
        (
            TextStyle::Button,
            FontId::new(size("body"), FontFamily::Proportional),
        ),
        (
            TextStyle::Small,
            FontId::new(size("caption"), FontFamily::Proportional),
        ),
        (
            TextStyle::Monospace,
            FontId::new(size("callout"), FontFamily::Monospace),
        ),
        (TextStyle::Heading, FontId::new(size("title"), semibold())),
        (text::large_title(), FontId::new(size("large-title"), semibold())),
        (text::title(), FontId::new(size("title"), semibold())),
        (text::headline(), FontId::new(size("headline"), semibold())),
        (
            text::callout(),
            FontId::new(size("callout"), FontFamily::Proportional),
        ),
        (
            text::caption(),
            FontId::new(size("caption"), FontFamily::Proportional),
        ),
    ]
    .into();

    let sp = |n: &str| t.space(n);
    s.spacing.item_spacing = Vec2::new(sp("sm"), sp("sm"));
    s.spacing.button_padding = Vec2::new(sp("md"), sp("xs") + 1.0);
    s.spacing.interact_size = Vec2::new(28.0, 28.0);
    s.spacing.window_margin = Margin::same(sp("lg") as i8);
    s.spacing.menu_margin = Margin::same(sp("xs") as i8);
    s.spacing.slider_rail_height = 4.0;

    let mut v = if mode == Mode::Dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.override_text_color = Some(col("text-primary"));
    v.weak_text_color = Some(col("text-secondary"));
    v.hyperlink_color = col("accent");
    v.panel_fill = col("bg-canvas");
    v.window_fill = col("bg-surface-raised");
    v.window_stroke = Stroke::new(1.0, col("separator"));
    v.window_corner_radius = radius("lg");
    v.menu_corner_radius = radius("md");
    v.faint_bg_color = col("bg-surface");
    v.extreme_bg_color = col("bg-control");
    v.text_edit_bg_color = Some(col("bg-control"));
    v.code_bg_color = col("bg-control");
    v.warn_fg_color = col("warning");
    v.error_fg_color = col("danger");
    v.selection.bg_fill = col("accent");
    v.selection.stroke = Stroke::new(1.0, col("text-on-accent"));
    v.window_shadow = Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: col("scrim").gamma_multiply(0.5),
    };
    v.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 16,
        spread: 0,
        color: col("scrim").gamma_multiply(0.4),
    };
    v.slider_trailing_fill = true;
    v.striped = false;

    let r = radius("md");
    let w = &mut v.widgets;
    for (state, bg, fg) in [
        (&mut w.noninteractive, col("bg-surface"), col("text-primary")),
        (&mut w.inactive, col("bg-control"), col("text-primary")),
        (&mut w.hovered, col("bg-control-hover"), col("text-primary")),
        (&mut w.active, col("bg-selected"), col("text-primary")),
        (&mut w.open, col("bg-control-hover"), col("text-primary")),
    ] {
        state.bg_fill = bg;
        state.weak_bg_fill = bg;
        state.corner_radius = r;
        state.fg_stroke = Stroke::new(1.0, fg);
        state.bg_stroke = Stroke::NONE;
        state.expansion = 0.0;
    }
    w.noninteractive.bg_stroke = Stroke::new(1.0, col("separator"));
    w.noninteractive.fg_stroke = Stroke::new(1.0, col("text-secondary"));
    w.hovered.bg_stroke = Stroke::new(1.0, col("separator"));
    s.visuals = v;
    s
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    restyle(ctx);
}

/// Sets both appearances, so egui can follow the OS theme.
pub fn restyle(ctx: &egui::Context) {
    ctx.set_style_of(egui::Theme::Dark, style(Mode::Dark));
    ctx.set_style_of(egui::Theme::Light, style(Mode::Light));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_build_for_both_modes() {
        let d = style(Mode::Dark);
        assert!(d.visuals.dark_mode);
        assert_eq!(d.visuals.panel_fill, Color32::from_rgb(0x18, 0x17, 0x15));
        let l = style(Mode::Light);
        assert!(!l.visuals.dark_mode);
        assert_eq!(l.visuals.panel_fill, Color32::from_rgb(0xF6, 0xF4, 0xEF));
        assert_eq!(d.text_styles[&text::title()].size, 20.0);
        assert_eq!(d.text_styles[&text::title()].family, semibold());
    }

    #[test]
    fn fonts_put_inter_first_and_keep_fallbacks() {
        let f = fonts();
        let prop = &f.families[&FontFamily::Proportional];
        assert_eq!(prop[0], "inter-regular");
        assert!(prop.len() > 1, "egui's symbol/emoji fonts stay as fallbacks");
        assert_eq!(f.families[&semibold()][0], "inter-semibold");
        assert!(
            f.families[&semibold()]
                .iter()
                .all(|n| f.font_data.contains_key(n))
        );
    }
}
