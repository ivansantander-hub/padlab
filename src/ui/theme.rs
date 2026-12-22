//! Design tokens (colors, type) and the egui style built from them.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, Visuals,
};

pub const BG: Color32 = Color32::from_rgb(11, 14, 19);
pub const PANEL: Color32 = Color32::from_rgb(20, 25, 33);
pub const PANEL_HI: Color32 = Color32::from_rgb(28, 35, 46);
pub const WELL: Color32 = Color32::from_rgb(14, 18, 24);
pub const BORDER: Color32 = Color32::from_rgb(38, 47, 60);
pub const TEXT: Color32 = Color32::from_rgb(232, 237, 243);
pub const MUTED: Color32 = Color32::from_rgb(138, 150, 166);
pub const FAINT: Color32 = Color32::from_rgb(84, 96, 112);
pub const ACCENT: Color32 = Color32::from_rgb(132, 104, 255);
pub const CYAN: Color32 = Color32::from_rgb(56, 214, 240);
pub const GREEN: Color32 = Color32::from_rgb(63, 202, 110);
pub const RED: Color32 = Color32::from_rgb(248, 95, 89);
pub const BLUE: Color32 = Color32::from_rgb(74, 150, 255);
pub const AMBER: Color32 = Color32::from_rgb(246, 186, 58);
pub const BODY: Color32 = Color32::from_rgb(35, 43, 55);
pub const BODY_EDGE: Color32 = Color32::from_rgb(48, 58, 73);

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn heavy(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("heavy".into()))
}

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts
            .font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
    };
    add(
        "inter",
        include_bytes!("../../assets/fonts/inter-5.2.5-latin-400-normal.ttf"),
    );
    add(
        "inter-semibold",
        include_bytes!("../../assets/fonts/inter-5.2.5-latin-600-normal.ttf"),
    );
    add(
        "inter-heavy",
        include_bytes!("../../assets/fonts/inter-5.2.5-latin-800-normal.ttf"),
    );
    add(
        "jetbrains",
        include_bytes!("../../assets/fonts/jetbrains-mono-5.2.5-latin-500-normal.ttf"),
    );
    // egui's own fonts stay as fallbacks for symbols outside the Latin subsets.
    let mut fallbacks = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    // Arrows, checks and lines that Claude writes.
    fallbacks.push("Hack".into());
    let mut body = vec!["inter".to_string()];
    body.extend(fallbacks.iter().cloned());
    fonts.families.insert(FontFamily::Proportional, body);
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "jetbrains".into());
    for (family, font) in [("semibold", "inter-semibold"), ("heavy", "inter-heavy")] {
        let mut list = vec![font.to_string()];
        list.extend(fallbacks.iter().cloned());
        fonts.families.insert(FontFamily::Name(family.into()), list);
    }
    ctx.set_fonts(fonts);

    let mut visuals = Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = WELL;
    visuals.faint_bg_color = PANEL_HI;
    visuals.override_text_color = Some(TEXT);
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = Stroke::new(1.0_f32, TEXT);
    visuals.hyperlink_color = CYAN;
    let radius = CornerRadius::same(8);
    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = radius;
    }
    visuals.widgets.inactive.bg_fill = PANEL_HI;
    visuals.widgets.inactive.weak_bg_fill = PANEL_HI;
    visuals.widgets.hovered.bg_fill = BORDER;
    visuals.widgets.hovered.weak_bg_fill = BORDER;
    visuals.widgets.active.bg_fill = ACCENT;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.slider_trailing_fill = true;
    ctx.set_visuals(visuals);

    ctx.style_mut(|style| {
        style.spacing.item_spacing = egui::vec2(10.0, 10.0);
        style.spacing.slider_width = 220.0;
        style.spacing.button_padding = egui::vec2(12.0, 7.0);
        style
            .text_styles
            .insert(egui::TextStyle::Body, regular(14.0));
        style
            .text_styles
            .insert(egui::TextStyle::Button, semibold(13.5));
        style
            .text_styles
            .insert(egui::TextStyle::Monospace, mono(12.5));
        style
            .text_styles
            .insert(egui::TextStyle::Small, regular(11.5));
    });
}
