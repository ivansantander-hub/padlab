//! The «Mando» tab: turn the pad into keyboard and mouse, pick a profile, see every binding live.

use std::time::Duration;

use eframe::egui::{self, Align2, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

use super::{GUTTER, TesterApp, place};
use crate::mando::{PROFILES, accessibility_granted, open_accessibility_settings};
use crate::ui::theme::{
    self, ACCENT, AMBER, BORDER, CYAN, FAINT, GREEN, MUTED, PANEL_HI, RED, TEXT, WELL,
};
use crate::ui::widgets;

/// Reopens the app (macOS only applies a new Accessibility grant to a fresh process).
fn relaunch() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    // …/PadLab.app/Contents/MacOS/padlab → …/PadLab.app; outside a bundle, rerun the binary.
    let bundle = exe
        .ancestors()
        .nth(3)
        .filter(|p| p.extension().is_some_and(|e| e == "app"));
    let target = bundle.map_or_else(|| exe.clone(), std::path::Path::to_path_buf);
    let command = if bundle.is_some() {
        format!("sleep 0.6; open {:?}", target)
    } else {
        format!("sleep 0.6; {:?} &", target)
    };
    if std::process::Command::new("sh")
        .arg("-c")
        .arg(command)
        .spawn()
        .is_ok()
    {
        std::process::exit(0);
    }
}

impl TesterApp {
    pub(super) fn mando_view(&mut self, ui: &mut Ui, area: Rect) {
        let Ok(mut config) = self.mando.config.lock().map(|c| c.clone()) else {
            return;
        };
        let status = self
            .mando
            .status
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default();
        let before = config.clone();
        let granted = accessibility_granted();

        let side_w = 430.0;
        let side = Rect::from_min_size(area.min, Vec2::new(side_w, area.height()));
        place(ui, side, |ui| {
            widgets::card(ui, side.size(), "Modo mando", |ui| {
                ui.label(RichText::new("Maneja tu Mac con el control").font(theme::heavy(22.0)));
                ui.label(
                    RichText::new("Los botones se vuelven teclas, el stick derecho mueve el mouse y el izquierdo hace scroll. Funciona aunque esta ventana no esté al frente.")
                        .font(theme::regular(13.5))
                        .color(MUTED),
                );
                ui.add_space(10.0);
                let label = if config.enabled { "Activo" } else { "Apagado" };
                widgets::toggle(ui, &mut config.enabled, label);
                widgets::faint_text(
                    ui,
                    "Vista + Menú a la vez lo activa o lo apaga desde el control.",
                );
                ui.add_space(6.0);
                if granted {
                    widgets::pill(ui, GREEN, "Permiso de Accesibilidad concedido");
                } else {
                    widgets::pill(ui, AMBER, "Falta el permiso de Accesibilidad");
                    ui.add_space(4.0);
                    widgets::faint_text(
                        ui,
                        "macOS lo exige para que una app pulse teclas y mueva el mouse. Activa «PadLab» en la lista y luego reinicia PadLab: macOS solo aplica el permiso al reabrir la app.",
                    );
                    ui.horizontal(|ui| {
                        if widgets::primary_button(
                            ui,
                            "Dar permiso",
                            Vec2::new(150.0, 38.0),
                            ACCENT,
                        )
                        .clicked()
                        {
                            open_accessibility_settings();
                        }
                        if widgets::ghost_button(ui, "Reiniciar PadLab", Vec2::new(170.0, 38.0))
                            .clicked()
                        {
                            relaunch();
                        }
                    });
                }
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Perfil")
                        .font(theme::semibold(13.0))
                        .color(MUTED),
                );
                let names: Vec<&str> = PROFILES.iter().map(|p| p.name).collect();
                if let Some(i) =
                    widgets::segmented(ui, &names, config.profile, ui.available_width())
                {
                    config.profile = i;
                }
                widgets::faint_text(ui, PROFILES[config.profile].description);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Mouse")
                            .font(theme::semibold(13.0))
                            .color(MUTED),
                    );
                    ui.add(
                        egui::Slider::new(&mut config.mouse_speed, 300.0..=3000.0)
                            .custom_formatter(|v, _| format!("{v:.0} px/s")),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Scroll")
                            .font(theme::semibold(13.0))
                            .color(MUTED),
                    );
                    ui.add(
                        egui::Slider::new(&mut config.scroll_speed, 4.0..=60.0)
                            .custom_formatter(|v, _| format!("{v:.0} líneas/s")),
                    );
                });
                ui.add_space(12.0);
                let (text, color) = match (&status.error, &status.last) {
                    (Some(error), _) => (error.clone(), RED),
                    _ if config.enabled && status.game => (
                        "En pausa: hay un juego al frente y el control es suyo.".to_string(),
                        MUTED,
                    ),
                    (None, Some((label, at))) if at.elapsed() < Duration::from_secs(4) => {
                        (format!("Último: {label}"), CYAN)
                    }
                    _ if config.enabled => ("Esperando el control…".to_string(), MUTED),
                    _ => ("Apagado: el control no envía teclas.".to_string(), FAINT),
                };
                ui.label(RichText::new(text).font(theme::semibold(13.5)).color(color));
                if status.voice && config.enabled {
                    widgets::pill(ui, RED, "Micrófono de Claude escuchando · Y para parar");
                }
                if status.layer && config.enabled {
                    widgets::pill(ui, ACCENT, "Capa LT activa");
                }
                ui.add_space(8.0);
                widgets::faint_text(
                    ui,
                    "X dicta con la voz: pon el atajo del Dictado de macOS en ⌃⌥D (Ajustes → Teclado → Dictado → Atajo → Personalizar).",
                );
            });
        });

        let map = Rect::from_min_max(Pos2::new(side.right() + GUTTER, area.top()), area.max);
        let profile = &PROFILES[config.profile];
        let layer_active = status.layer && config.enabled;
        place(ui, map, |ui| {
            widgets::card(ui, map.size(), "Mapa de botones", |ui| {
                let column_w = (ui.available_width() - GUTTER) / 2.0;
                ui.horizontal_top(|ui| {
                    for (title, bindings, active) in [
                        ("Normal", profile.base, !layer_active),
                        ("Manteniendo LT", profile.layer, layer_active),
                    ] {
                        ui.allocate_ui_with_layout(
                            Vec2::new(column_w, ui.available_height()),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.label(
                                    RichText::new(title)
                                        .font(theme::semibold(14.0))
                                        .color(if active { TEXT } else { MUTED }),
                                );
                                ui.add_space(4.0);
                                if bindings.is_empty() {
                                    widgets::faint_text(ui, "Sin capa en este perfil.");
                                }
                                for binding in bindings {
                                    let (rect, _) = ui.allocate_exact_size(
                                        Vec2::new(column_w, 30.0),
                                        Sense::hover(),
                                    );
                                    let live =
                                        active && self.state.pressed.contains(&binding.control);
                                    if live {
                                        ui.painter().rect_filled(
                                            rect,
                                            8.0,
                                            ACCENT.gamma_multiply(0.25),
                                        );
                                    } else {
                                        ui.painter().rect_filled(rect, 8.0, WELL);
                                    }
                                    let key = Rect::from_min_size(
                                        rect.min + Vec2::new(5.0, 4.0),
                                        Vec2::new(58.0, 22.0),
                                    );
                                    ui.painter().rect_filled(
                                        key,
                                        6.0,
                                        if live { ACCENT } else { PANEL_HI },
                                    );
                                    ui.painter().rect_stroke(
                                        key,
                                        6.0,
                                        Stroke::new(1.0_f32, BORDER),
                                        StrokeKind::Inside,
                                    );
                                    ui.painter().text(
                                        key.center(),
                                        Align2::CENTER_CENTER,
                                        binding.control.label(),
                                        theme::semibold(12.0),
                                        TEXT,
                                    );
                                    ui.painter().text(
                                        Pos2::new(key.right() + 12.0, rect.center().y),
                                        Align2::LEFT_CENTER,
                                        binding.label,
                                        theme::regular(13.0),
                                        if live { TEXT } else { MUTED },
                                    );
                                    ui.add_space(0.0);
                                }
                                if title.starts_with("Manteniendo") {
                                        ui.add_space(14.0);
                                        widgets::faint_text(ui, "Siempre: stick derecho = mouse · stick izquierdo = scroll · LT = capa · Vista + Menú = activar o apagar.");
                                    }
                            },
                        );
                    }
                });
            });
        });

        if config.enabled != before.enabled
            || config.profile != before.profile
            || (config.mouse_speed - before.mouse_speed).abs() > f32::EPSILON
            || (config.scroll_speed - before.scroll_speed).abs() > f32::EPSILON
        {
            if config.enabled != before.enabled {
                let text = if config.enabled {
                    "Modo mando activo"
                } else {
                    "Modo mando apagado"
                };
                self.toast(text.into(), true);
            }
            config.save();
            if let Ok(mut shared) = self.mando.config.lock() {
                *shared = config;
            }
        }
    }
}
