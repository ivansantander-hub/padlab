//! Small custom-painted components: cards, pills, tabs, gauges, toggles, sparklines.

use std::f32::consts::{FRAC_PI_2, TAU};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Frame, Margin, Pos2, Rect, Response, Sense, Shape, Stroke,
    Ui, Vec2,
};

use super::theme::{self, BORDER, FAINT, GROUP, MUTED, PANEL_HI, TEXT, WELL, accent};

/// A titled panel of a fixed size.
pub fn card(ui: &mut Ui, size: Vec2, title: &str, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
        Frame::new()
            .fill(GROUP)
            .stroke(Stroke::new(1.0_f32, GROUP))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(18))
            .show(ui, |ui| {
                let inner = size - Vec2::splat(38.0);
                ui.set_min_size(inner);
                ui.set_max_width(inner.x);
                if !title.is_empty() {
                    ui.label(
                        egui::RichText::new(title)
                            .font(theme::semibold(13.0))
                            .color(TEXT),
                    );
                    ui.add_space(4.0);
                }
                add(ui);
            });
    });
}

/// A rounded status pill with a colored dot.
pub fn pill(ui: &mut Ui, dot: Color32, text: &str) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), theme::semibold(12.5), TEXT);
    let size = Vec2::new(galley.size().x + 34.0, 30.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, 15.0, PANEL_HI);
    ui.painter()
        .circle_filled(Pos2::new(rect.left() + 15.0, rect.center().y), 4.5, dot);
    ui.painter().galley(
        Pos2::new(rect.left() + 26.0, rect.center().y - galley.size().y / 2.0),
        galley,
        TEXT,
    );
}

/// Segmented control; returns the newly chosen index when clicked.
pub fn segmented(ui: &mut Ui, options: &[&str], selected: usize, width: f32) -> Option<usize> {
    let height = 32.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    ui.painter().rect_filled(rect, height / 2.0, PANEL_HI);
    let slot = (width - 4.0) / options.len() as f32;
    let mut chosen = None;
    for (i, label) in options.iter().enumerate() {
        let r = Rect::from_min_size(
            Pos2::new(rect.left() + 2.0 + slot * i as f32, rect.top() + 2.0),
            Vec2::new(slot, height - 4.0),
        );
        let response = ui.interact(r, ui.scope_id().with(("segment", label, i)), Sense::click());
        let active = i == selected;
        if active {
            ui.painter().rect_filled(r, r.height() / 2.0, PANEL_HI);
            ui.painter().rect_filled(r, r.height() / 2.0, PANEL_HI);
        } else if response.hovered() {
            ui.painter().rect_filled(r, r.height() / 2.0, GROUP);
        }
        let color = if active { Color32::WHITE } else { TEXT };
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            *label,
            theme::semibold(13.0),
            color,
        );
        if response.clicked() {
            chosen = Some(i);
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    chosen
}

/// Filled accent button.
pub fn primary_button(ui: &mut Ui, text: &str, size: Vec2, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let fill = if response.is_pointer_button_down_on() {
        color.gamma_multiply(0.8)
    } else if response.hovered() {
        color.linear_multiply(1.15)
    } else {
        color
    };
    ui.painter().rect_filled(rect, rect.height() / 2.0, fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        theme::semibold(14.0),
        Color32::WHITE,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Quiet outlined button.
pub fn ghost_button(ui: &mut Ui, text: &str, size: Vec2) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let fill = if response.hovered() { BORDER } else { PANEL_HI };
    ui.painter().rect_filled(rect, rect.height() / 2.0, fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        theme::semibold(13.0),
        TEXT,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A slider like the system's: a thin track, filled up to a white capsule, and its value beside it,
/// which can also be typed.
pub fn slider(
    ui: &mut Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    text: impl Fn(f64) -> String,
) {
    const KNOB: Vec2 = Vec2::new(22.0, 16.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(210.0, 24.0), Sense::click_and_drag());
    let travel = (rect.left() + KNOB.x / 2.0)..=(rect.right() - KNOB.x / 2.0);
    if let Some(pointer) = response.interact_pointer_pos() {
        *value = egui::remap_clamp(pointer.x, travel.clone(), range.clone());
    }
    let x = egui::remap_clamp(*value, range.clone(), travel);
    let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), 6.0));
    ui.painter().rect_filled(track, 3.0, PANEL_HI);
    let filled = Rect::from_min_max(track.min, Pos2::new(x, track.max.y));
    ui.painter().rect_filled(filled, 3.0, accent());
    let knob = Rect::from_center_size(Pos2::new(x, rect.center().y), KNOB);
    ui.painter().rect_filled(knob, KNOB.y / 2.0, Color32::WHITE);
    ui.add(
        egui::DragValue::new(value)
            .range(range)
            .custom_formatter(|v, _| text(v)),
    );
}

/// iOS-style switch.
pub fn toggle(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let (rect, mut response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let t = ui.ctx().animate_bool(response.id, *on);
    let track = Rect::from_min_size(
        Pos2::new(rect.left(), rect.center().y - 12.0),
        Vec2::new(44.0, 24.0),
    );
    let fill = lerp_color(PANEL_HI, accent(), t);
    ui.painter().rect_filled(track, 12.0, fill);
    let knob = Pos2::new(track.left() + 12.0 + t * 20.0, track.center().y);
    ui.painter().circle_filled(knob, 9.0, Color32::WHITE);
    ui.painter().text(
        Pos2::new(track.right() + 12.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::regular(14.0),
        TEXT,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let mix =
        |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t.clamp(0.0, 1.0)) as u8;
    Color32::from_rgba_premultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// Points along an arc (angles in radians, 0 = 12 o'clock, clockwise).
pub fn arc(center: Pos2, radius: f32, from: f32, to: f32) -> Vec<Pos2> {
    let steps = ((to - from).abs() * radius / 3.0).ceil().max(2.0) as usize;
    (0..=steps)
        .map(|i| {
            let a = from + (to - from) * i as f32 / steps as f32 - FRAC_PI_2;
            center + Vec2::new(a.cos(), a.sin()) * radius
        })
        .collect()
}

/// Circular progress gauge with a big centered value.
pub fn ring(ui: &mut Ui, size: f32, value: f32, color: Color32, center_text: &str, caption: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let c = rect.center();
    let r = size / 2.0 - 6.0;
    ui.painter()
        .circle_stroke(c, r, Stroke::new(7.0_f32, PANEL_HI));
    if value > 0.001 {
        ui.painter().add(Shape::line(
            arc(c, r, 0.0, TAU * value.clamp(0.0, 1.0)),
            Stroke::new(7.0_f32, color),
        ));
    }
    let offset = if caption.is_empty() { 0.0 } else { 7.0 };
    ui.painter().text(
        c - Vec2::new(0.0, offset),
        Align2::CENTER_CENTER,
        center_text,
        theme::heavy(size * 0.26),
        TEXT,
    );
    if !caption.is_empty() {
        ui.painter().text(
            c + Vec2::new(0.0, size * 0.17),
            Align2::CENTER_CENTER,
            caption,
            theme::semibold(10.5),
            MUTED,
        );
    }
}

/// Small line chart of recent values, scaled to `max`.
pub fn sparkline(ui: &mut Ui, size: Vec2, values: &[f32], max: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, 8.0, WELL);
    if values.len() < 2 || max <= 0.0 {
        return;
    }
    let step = rect.width() / (values.len() - 1) as f32;
    let points: Vec<Pos2> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            Pos2::new(
                rect.left() + step * i as f32,
                rect.bottom() - 6.0 - (v / max).clamp(0.0, 1.0) * (rect.height() - 12.0),
            )
        })
        .collect();
    for p in &points {
        ui.painter().line_segment(
            [*p, Pos2::new(p.x, rect.bottom() - 2.0)],
            Stroke::new(step.max(1.0), color.gamma_multiply(0.12)),
        );
    }
    ui.painter()
        .add(Shape::line(points, Stroke::new(2.0_f32, color)));
}

/// Horizontal meter with an optional peak marker.
pub fn meter(ui: &mut Ui, width: f32, value: f32, peak: Option<f32>, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 12.0), Sense::hover());
    ui.painter().rect_filled(rect, 6.0, WELL);
    let fill = Rect::from_min_size(
        rect.min,
        Vec2::new(rect.width() * value.clamp(0.0, 1.0), rect.height()),
    );
    if fill.width() > 1.0 {
        ui.painter().rect_filled(fill, 6.0, color);
    }
    if let Some(peak) = peak.filter(|p| *p > 0.01) {
        let x = rect.left() + rect.width() * peak.clamp(0.0, 1.0);
        ui.painter().line_segment(
            [
                Pos2::new(x, rect.top() - 3.0),
                Pos2::new(x, rect.bottom() + 3.0),
            ],
            Stroke::new(2.0_f32, TEXT),
        );
    }
}

/// Label on the left, value on the right, one row.
pub fn stat_row(ui: &mut Ui, label: &str, value: &str, value_color: Color32) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(label)
                .font(theme::regular(13.5))
                .color(MUTED),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(value)
                    .font(theme::regular(13.5))
                    .color(value_color),
            );
        });
    });
}

pub fn faint_text(ui: &mut Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(theme::regular(12.5))
            .color(FAINT),
    );
}
