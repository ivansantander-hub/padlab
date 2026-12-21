//! The LB switcher panel: a floating, always-on-top window over every app, drawn from the picker
//! the mando thread keeps in its status. It never takes focus or the mouse.

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use crate::switcher::{Entry, Picker};
use crate::ui::theme::{self, ACCENT, BORDER, FAINT, MUTED, PANEL, PANEL_HI, TEXT, WELL};

const SIZE: Vec2 = Vec2::new(820.0, 520.0);
const ROW: f32 = 34.0;
const APPS_WIDTH: f32 = 270.0;
const PAD: f32 = 18.0;

/// A floating, click-through, never-focused window.
fn overlay(title: &str, position: Pos2, size: Vec2) -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_title(title)
        .with_inner_size(size)
        .with_position(position)
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_mouse_passthrough(true)
        .with_active(false)
        .with_resizable(false)
        .with_taskbar(false)
}

/// Jump mode's on-screen cues: a badge at the top while it is on, and a frame around the element
/// the cursor jumped to until the cursor leaves it.
pub fn show_jump(ctx: &egui::Context, on: bool, target: Option<crate::jump::Target>) {
    if !on {
        return;
    }
    let monitor = ctx
        .input(|i| i.viewport().monitor_size)
        .unwrap_or(Vec2::new(1512.0, 982.0));
    let badge = Vec2::new(430.0, 40.0);
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("jump-badge"),
        overlay(
            "PadLab · modo salto",
            Pos2::new((monitor.x - badge.x) / 2.0, 34.0),
            badge,
        ),
        |ctx, _| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
                .show(ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(badge, Sense::hover());
                    let painter = ui.painter_at(rect);
                    painter.rect(
                        rect.shrink(1.0),
                        egui::CornerRadius::same(20),
                        PANEL,
                        Stroke::new(1.0_f32, ACCENT),
                        StrokeKind::Inside,
                    );
                    painter.circle_filled(
                        Pos2::new(rect.min.x + 22.0, rect.center().y),
                        4.5,
                        ACCENT,
                    );
                    painter.text(
                        Pos2::new(rect.min.x + 36.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        "Modo salto · cruceta salta · A clic · B o R3 salir",
                        theme::semibold(13.0),
                        TEXT,
                    );
                });
        },
    );
    let cursor = crate::jump::cursor();
    let Some(t) = target.filter(|t| {
        cursor.0 >= t.x - 2.0
            && cursor.0 <= t.x + t.w + 2.0
            && cursor.1 >= t.y - 2.0
            && cursor.1 <= t.y + t.h + 2.0
    }) else {
        return;
    };
    let margin = 5.0;
    #[expect(clippy::cast_possible_truncation, reason = "screen points fit in f32")]
    let (position, size) = (
        Pos2::new(t.x as f32 - margin, t.y as f32 - margin),
        Vec2::new(t.w as f32 + margin * 2.0, t.h as f32 + margin * 2.0),
    );
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("jump-frame"),
        overlay("PadLab · elemento", position, size),
        |ctx, _| {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(position));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
                .show(ctx, |ui| {
                    let rect = Rect::from_min_size(Pos2::ZERO, size);
                    ui.painter().rect_stroke(
                        rect.shrink(1.5),
                        egui::CornerRadius::same(8),
                        Stroke::new(3.0_f32, ACCENT),
                        StrokeKind::Inside,
                    );
                });
        },
    );
}

/// Shows the panel while the picker is open (call every frame).
pub fn show(ctx: &egui::Context, picker: Option<&Picker>) {
    let Some(picker) = picker else { return };
    let monitor = ctx
        .input(|i| i.viewport().monitor_size)
        .unwrap_or(Vec2::new(1512.0, 982.0));
    let position = ((monitor - SIZE) / 2.0).to_pos2();
    let builder = egui::ViewportBuilder::default()
        .with_title("PadLab · cambiar")
        .with_inner_size(SIZE)
        .with_position(position)
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_mouse_passthrough(true)
        .with_active(false)
        .with_resizable(false)
        .with_taskbar(false);
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("switcher"),
        builder,
        |ctx, _| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
                .show(ctx, |ui| draw(ui, picker));
        },
    );
}

fn draw(ui: &mut egui::Ui, picker: &Picker) {
    let (rect, _) = ui.allocate_exact_size(SIZE, Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect(
        rect.shrink(1.0),
        egui::CornerRadius::same(18),
        PANEL,
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );

    // Left column: apps.
    let apps_rect = Rect::from_min_size(
        rect.min + Vec2::splat(PAD),
        Vec2::new(APPS_WIDTH, rect.height() - PAD * 2.0 - 30.0),
    );
    painter.text(
        apps_rect.min,
        Align2::LEFT_TOP,
        "APPS",
        theme::semibold(11.0),
        FAINT,
    );
    let list_top = apps_rect.min.y + 24.0;
    let visible = ((apps_rect.bottom() - list_top) / ROW).floor().max(1.0) as usize;
    let first = window_start(picker.app, picker.apps.len(), visible);
    for (i, app) in picker.apps.iter().enumerate().skip(first).take(visible) {
        let y = list_top + (i - first) as f32 * ROW;
        let row = Rect::from_min_size(
            Pos2::new(apps_rect.min.x, y),
            Vec2::new(APPS_WIDTH, ROW - 4.0),
        );
        let selected = i == picker.app;
        if selected {
            let fill = if picker.in_entries {
                PANEL_HI
            } else {
                ACCENT.gamma_multiply(0.28)
            };
            let stroke = if picker.in_entries { BORDER } else { ACCENT };
            painter.rect(
                row,
                egui::CornerRadius::same(9),
                fill,
                Stroke::new(1.0_f32, stroke),
                StrokeKind::Inside,
            );
        }
        let name = elide(&app.name, 28);
        painter.text(
            Pos2::new(row.min.x + 12.0, row.center().y),
            Align2::LEFT_CENTER,
            name,
            theme::semibold(14.0),
            if selected { TEXT } else { MUTED },
        );
        let loading = picker.loading.contains(&app.pid);
        let count = picker.entries.get(&app.pid).map(Vec::len);
        let tag = match (loading, count) {
            (true, _) => "…".to_string(),
            (false, Some(n)) if n > 0 => format!("{n} ›"),
            _ => String::new(),
        };
        painter.text(
            Pos2::new(row.max.x - 10.0, row.center().y),
            Align2::RIGHT_CENTER,
            tag,
            theme::mono(12.0),
            FAINT,
        );
    }

    // Right column: the selected app's entries.
    let entries_rect = Rect::from_min_max(
        Pos2::new(apps_rect.max.x + PAD, apps_rect.min.y),
        Pos2::new(rect.max.x - PAD, apps_rect.max.y),
    );
    painter.rect_filled(entries_rect, egui::CornerRadius::same(12), WELL);
    let inner = entries_rect.shrink(12.0);
    let title = picker.selected_app().map_or("", |a| a.name.as_str());
    painter.text(
        inner.min,
        Align2::LEFT_TOP,
        elide(&title.to_uppercase(), 50),
        theme::semibold(11.0),
        FAINT,
    );
    let top = inner.min.y + 24.0;
    let pid = picker.selected_app().map(|a| a.pid);
    match picker.selected_entries() {
        None if pid.is_some_and(|p| picker.loading.contains(&p)) => {
            note(&painter, inner, top, "Cargando…");
        }
        None => note(&painter, inner, top, ""),
        Some(list) if list.is_empty() => {
            note(
                &painter,
                inner,
                top,
                "Sin ventanas abiertas: suelta LB para traer la app",
            );
        }
        Some(list) => {
            let visible = ((inner.bottom() - top) / ROW).floor().max(1.0) as usize;
            let selected = picker.in_entries.then_some(picker.entry);
            let first = window_start(picker.entry, list.len(), visible);
            for (i, entry) in list.iter().enumerate().skip(first).take(visible) {
                let y = top + (i - first) as f32 * ROW;
                let row = Rect::from_min_size(
                    Pos2::new(inner.min.x, y),
                    Vec2::new(inner.width(), ROW - 4.0),
                );
                entry_row(&painter, row, entry, selected == Some(i));
            }
        }
    }

    // Hints.
    let hint = if picker.in_entries {
        "Stick izquierdo ↑↓ elegir · ‹ apps · suelta LB para ir · B cancelar"
    } else {
        "Stick izquierdo ↑↓ elegir · › ventanas y pestañas · suelta LB para ir · B cancelar"
    };
    painter.text(
        Pos2::new(rect.center().x, rect.max.y - PAD - 6.0),
        Align2::CENTER_CENTER,
        hint,
        theme::regular(12.5),
        MUTED,
    );
}

fn entry_row(painter: &egui::Painter, row: Rect, entry: &Entry, selected: bool) {
    if selected {
        painter.rect(
            row,
            egui::CornerRadius::same(9),
            ACCENT.gamma_multiply(0.28),
            Stroke::new(1.0_f32, ACCENT),
            StrokeKind::Inside,
        );
    }
    let mut x = row.min.x + 10.0;
    let kind = painter.text(
        Pos2::new(x, row.center().y),
        Align2::LEFT_CENTER,
        entry.kind,
        theme::semibold(10.5),
        FAINT,
    );
    x = kind.max.x + 10.0;
    if entry.current {
        painter.circle_filled(Pos2::new(x + 3.0, row.center().y), 3.0, ACCENT);
        x += 12.0;
    }
    let detail_room = if entry.detail.is_empty() { 0 } else { 18 };
    let label = painter.text(
        Pos2::new(x, row.center().y),
        Align2::LEFT_CENTER,
        elide(&entry.label, 58 - detail_room),
        theme::semibold(13.5),
        if selected { TEXT } else { MUTED },
    );
    if !entry.detail.is_empty() {
        painter.text(
            Pos2::new(label.max.x + 10.0, row.center().y),
            Align2::LEFT_CENTER,
            elide(&entry.detail, detail_room),
            theme::regular(12.0),
            FAINT,
        );
    }
}

fn note(painter: &egui::Painter, inner: Rect, top: f32, text: &str) {
    painter.text(
        Pos2::new(inner.min.x + 4.0, top + 10.0),
        Align2::LEFT_CENTER,
        text,
        theme::regular(13.0),
        FAINT,
    );
}

/// First visible row so the selected one stays in view.
fn window_start(selected: usize, len: usize, visible: usize) -> usize {
    if len <= visible {
        return 0;
    }
    selected.saturating_sub(visible / 2).min(len - visible)
}

fn elide(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_selection_visible() {
        assert_eq!(window_start(0, 5, 10), 0);
        assert_eq!(window_start(12, 30, 10), 7);
        assert_eq!(window_start(29, 30, 10), 20);
    }

    #[test]
    fn elides_long_text() {
        assert_eq!(elide("corto", 10), "corto");
        assert_eq!(elide("un título bastante largo", 10), "un título…");
    }
}
