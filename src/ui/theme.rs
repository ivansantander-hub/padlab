//! Design tokens (colors, type) and the egui style built from them.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, Visuals,
};

// The colors of macOS in its dark appearance. Fills, lines and text are white or black with some
// transparency, as the system's are, so they work on a window and on glass.

/// White at `alpha`, premultiplied.
const fn white(alpha: u8) -> Color32 {
    Color32::from_rgba_premultiplied(alpha, alpha, alpha, alpha)
}

/// `windowBackgroundColor`.
pub const BG: Color32 = Color32::from_rgb(30, 30, 30);
/// A solid card, where there is no material.
pub const PANEL: Color32 = Color32::from_rgb(40, 40, 42);
/// A group of content on the window (`tertiarySystemFillColor`).
pub const GROUP: Color32 = white(12);
/// A control or the row under the pointer (`systemFillColor`).
pub const PANEL_HI: Color32 = white(25);
/// Something set into its surface: code, a track, a field.
pub const WELL: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 64);
/// `separatorColor`.
pub const BORDER: Color32 = white(31);
/// `labelColor`.
pub const TEXT: Color32 = white(224);
/// `secondaryLabelColor`, a little stronger to stay legible on glass.
pub const MUTED: Color32 = white(158);
/// Between the system's secondary and tertiary labels: it is still read.
pub const FAINT: Color32 = white(115);
pub const CYAN: Color32 = Color32::from_rgb(60, 211, 254);
pub const GREEN: Color32 = Color32::from_rgb(48, 209, 88);
pub const RED: Color32 = Color32::from_rgb(255, 66, 69);
pub const BLUE: Color32 = Color32::from_rgb(0, 145, 255);
pub const AMBER: Color32 = Color32::from_rgb(255, 204, 0);
/// What is written on a colored button.
pub const INK: Color32 = Color32::from_rgb(12, 14, 18);
/// ✕ ○ □ △, light enough to be read on a dark button.
pub const PAD_FACES: [Color32; 4] = [
    Color32::from_rgb(140, 178, 255),
    Color32::from_rgb(255, 122, 122),
    Color32::from_rgb(240, 160, 220),
    Color32::from_rgb(96, 218, 180),
];
/// The drawing of the controller.
pub const BODY: Color32 = Color32::from_rgb(58, 58, 61);
pub const BODY_EDGE: Color32 = Color32::from_rgb(84, 84, 88);
pub const BODY_KEY: Color32 = Color32::from_rgb(76, 76, 80);
pub const BODY_HOLE: Color32 = Color32::from_rgb(38, 38, 40);

/// The system's own blue, until the user's choice is read.
static ACCENT: AtomicU32 = AtomicU32::new(0x00_7a_ff);

/// The color of selections and main actions: the one chosen in System Settings.
pub fn accent() -> Color32 {
    let [_, r, g, b] = ACCENT.load(Ordering::Relaxed).to_be_bytes();
    Color32::from_rgb(r, g, b)
}

#[cfg(target_os = "macos")]
pub fn set_accent(color: Color32) {
    let value = u32::from_be_bytes([0, color.r(), color.g(), color.b()]);
    ACCENT.store(value, Ordering::Relaxed);
}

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

/// Puts San Francisco, the font of macOS, before the fonts PadLab carries. It is read from the
/// system and never distributed.
#[cfg(target_os = "macos")]
fn system_fonts(fonts: &mut FontDefinitions) {
    use egui::epaint::text::{Blob, FontTweak, VariationCoords};
    const TEXT_FONT: &str = "/System/Library/Fonts/SFNS.ttf";
    const CODE_FONT: &str = "/System/Library/Fonts/SFNSMono.ttf";
    let mut first = |family: FontFamily, name: &str, file: &Blob, weight: f32| {
        let font = FontData::from_blob(Arc::clone(file), 0).tweak(FontTweak {
            coords: VariationCoords::new([(b"wght", weight)]),
            ..Default::default()
        });
        fonts.font_data.insert(name.into(), Arc::new(font));
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, name.into());
    };
    if let Ok(bytes) = std::fs::read(TEXT_FONT) {
        let file: Blob = Arc::new(bytes);
        let named = |name: &str| FontFamily::Name(name.into());
        first(FontFamily::Proportional, "sf", &file, 400.0);
        first(named("semibold"), "sf-semibold", &file, 590.0);
        first(named("heavy"), "sf-bold", &file, 700.0);
    }
    if let Ok(bytes) = std::fs::read(CODE_FONT) {
        let file: Blob = Arc::new(bytes);
        first(FontFamily::Monospace, "sf-mono", &file, 400.0);
    }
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
    #[cfg(target_os = "macos")]
    system_fonts(&mut fonts);
    ctx.set_fonts(fonts);

    let mut visuals = Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = WELL;
    visuals.faint_bg_color = PANEL_HI;
    visuals.override_text_color = Some(TEXT);
    visuals.selection.bg_fill = accent();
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
    visuals.widgets.active.bg_fill = accent();
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals(visuals);

    ctx.global_style_mut(|style| {
        style.spacing.item_spacing = egui::vec2(10.0, 10.0);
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
