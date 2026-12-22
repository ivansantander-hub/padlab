//! Guided diagnostic: one step at a time (buttons, triggers, sticks, rest, rumble) and a verdict.

use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};

use super::{Check, GUTTER, TesterApp, health, place};
use crate::input::Control;
use crate::rumble::Motor;
use crate::ui::theme::{
    self, ACCENT, AMBER, BORDER, CYAN, FAINT, GREEN, MUTED, PANEL_HI, RED, TEXT, WELL,
};
use crate::ui::{draw, widgets};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Step {
    Buttons,
    Triggers,
    Sticks,
    Rest,
    Rumble,
    Report,
}

impl Step {
    const ALL: [Step; 6] = [
        Step::Buttons,
        Step::Triggers,
        Step::Sticks,
        Step::Rest,
        Step::Rumble,
        Step::Report,
    ];

    fn title(self) -> &'static str {
        match self {
            Step::Buttons => "Botones",
            Step::Triggers => "Gatillos",
            Step::Sticks => "Sticks",
            Step::Rest => "Reposo",
            Step::Rumble => "Vibración",
            Step::Report => "Resultado",
        }
    }

    fn instruction(self) -> &'static str {
        match self {
            Step::Buttons => "Presiona cada botón una vez",
            Step::Triggers => "Aprieta LT y RT hasta el fondo",
            Step::Sticks => "Gira cada stick pegado al borde",
            Step::Rest => "Suelta los sticks y no los toques",
            Step::Rumble => "Siente la vibración",
            Step::Report => "Diagnóstico completo",
        }
    }

    fn detail(self) -> &'static str {
        match self {
            Step::Buttons => {
                "El botón que falta brilla en el control. También cuentan la cruceta, los sticks presionados (L3, R3) y Home."
            }
            Step::Triggers => {
                "Un gatillo sano llega al 100 %. Si se queda corto, el recorrido está limitado."
            }
            Step::Sticks => {
                "Una o dos vueltas lentas, empujando contra el tope. Se marca cualquier ángulo donde no llegue al borde."
            }
            Step::Rest => {
                "Con el stick quieto se mide cuánto se aleja del centro (drift) y la zona muerta que lo ocultaría."
            }
            Step::Rumble => "Pulsa «Vibrar» y responde qué sentiste.",
            Step::Report => "Puedes exportar el informe o repetir el diagnóstico.",
        }
    }

    fn index(self) -> usize {
        Step::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Felt {
    Both,
    One,
    Nothing,
}

pub(super) struct Guided {
    pub step: Step,
    pub felt: Option<Felt>,
    done_since: Option<Instant>,
}

impl Default for Guided {
    fn default() -> Self {
        Self {
            step: Step::Buttons,
            felt: None,
            done_since: None,
        }
    }
}

impl TesterApp {
    fn step_done(&self, step: Step) -> bool {
        let s = &self.state;
        match step {
            Step::Buttons => s.seen.len() == Control::ALL.len(),
            Step::Triggers => s.lt.full_travel && s.rt.full_travel,
            Step::Sticks => s.left.weak_sectors().is_some() && s.right.weak_sectors().is_some(),
            Step::Rest => s.left.rest_offset.is_some() && s.right.rest_offset.is_some(),
            Step::Rumble => self.guided.felt.is_some(),
            Step::Report => true,
        }
    }

    fn go(&mut self, step: Step) {
        self.guided.step = step;
        self.guided.done_since = None;
    }

    pub(super) fn guided_view(&mut self, ui: &mut Ui, area: Rect) {
        // Auto-advance a moment after a step completes, so the check mark is seen.
        let step = self.guided.step;
        if step != Step::Report && step != Step::Rumble && self.step_done(step) {
            let since = *self.guided.done_since.get_or_insert_with(Instant::now);
            if since.elapsed() > Duration::from_millis(700) {
                self.go(Step::ALL[step.index() + 1]);
            }
        } else {
            self.guided.done_since = None;
        }

        let rail_w = 280.0;
        let rail = Rect::from_min_size(area.min, Vec2::new(rail_w, area.height()));
        place(ui, rail, |ui| {
            widgets::card(ui, rail.size(), "Diagnóstico guiado", |ui| {
                ui.add_space(6.0);
                for (i, s) in Step::ALL.iter().enumerate() {
                    let (rect, response) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::click());
                    let current = *s == self.guided.step;
                    let done = *s != Step::Report && self.step_done(*s);
                    if current {
                        ui.painter().rect_filled(rect, 10.0, PANEL_HI);
                    } else if response.hovered() {
                        ui.painter()
                            .rect_filled(rect, 10.0, PANEL_HI.gamma_multiply(0.5));
                    }
                    let dot = Pos2::new(rect.left() + 22.0, rect.center().y);
                    let (fill, text_color) = if done {
                        (GREEN, Color32::WHITE)
                    } else if current {
                        (ACCENT, Color32::WHITE)
                    } else {
                        (WELL, MUTED)
                    };
                    ui.painter().circle_filled(dot, 13.0, fill);
                    if !done && !current {
                        ui.painter()
                            .circle_stroke(dot, 13.0, Stroke::new(1.0_f32, BORDER));
                    }
                    if done {
                        // Drawn check mark (the fonts have no ✓ glyph).
                        let points = vec![
                            dot + Vec2::new(-5.5, 0.5),
                            dot + Vec2::new(-1.5, 4.5),
                            dot + Vec2::new(5.5, -4.0),
                        ];
                        ui.painter().add(egui::Shape::line(
                            points,
                            Stroke::new(2.4_f32, Color32::WHITE),
                        ));
                    }
                    let mark = if done {
                        String::new()
                    } else {
                        format!("{}", i + 1)
                    };
                    ui.painter().text(
                        dot,
                        Align2::CENTER_CENTER,
                        mark,
                        theme::semibold(12.5),
                        text_color,
                    );
                    ui.painter().text(
                        Pos2::new(rect.left() + 48.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        s.title(),
                        theme::semibold(14.5),
                        if current { TEXT } else { MUTED },
                    );
                    if response.clicked() {
                        self.go(*s);
                    }
                    if response.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                }
                ui.add_space(12.0);
                let done = Step::ALL[..5]
                    .iter()
                    .filter(|s| self.step_done(**s))
                    .count();
                widgets::meter(
                    ui,
                    ui.available_width(),
                    done as f32 / 5.0,
                    None,
                    if done == 5 { GREEN } else { ACCENT },
                );
                widgets::faint_text(ui, &format!("{done} de 5 pasos completos"));
            });
        });

        let stage = Rect::from_min_max(Pos2::new(rail.right() + GUTTER, area.top()), area.max);
        place(ui, stage, |ui| {
            widgets::card(ui, stage.size(), "", |ui| {
                let step = self.guided.step;
                ui.label(
                    RichText::new(format!("PASO {} DE 6", step.index() + 1))
                        .font(theme::semibold(11.0))
                        .color(CYAN)
                        .extra_letter_spacing(1.2),
                );
                ui.label(RichText::new(step.instruction()).font(theme::heavy(28.0)));
                ui.label(
                    RichText::new(step.detail())
                        .font(theme::regular(14.5))
                        .color(MUTED),
                );
                ui.add_space(10.0);
                let body_h = ui.available_height() - 64.0;
                let body =
                    Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), body_h));
                ui.allocate_rect(body, Sense::hover());
                place(ui, body, |ui| self.step_body(ui, step, body));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if step != Step::Buttons
                        && widgets::ghost_button(ui, "Atrás", Vec2::new(110.0, 40.0)).clicked()
                    {
                        self.go(Step::ALL[step.index() - 1]);
                    }
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| match step {
                            Step::Report => {
                                if widgets::primary_button(
                                    ui,
                                    "Exportar informe",
                                    Vec2::new(180.0, 40.0),
                                    ACCENT,
                                )
                                .clicked()
                                {
                                    self.export_report();
                                }
                                if widgets::ghost_button(
                                    ui,
                                    "Repetir diagnóstico",
                                    Vec2::new(180.0, 40.0),
                                )
                                .clicked()
                                {
                                    self.state.reset_measurements();
                                    self.guided = Guided::default();
                                }
                            }
                            _ => {
                                let done = self.step_done(step);
                                let (label, color) = if done {
                                    ("Siguiente", GREEN)
                                } else {
                                    ("Saltar paso", PANEL_HI)
                                };
                                if widgets::primary_button(ui, label, Vec2::new(150.0, 40.0), color)
                                    .clicked()
                                {
                                    self.go(Step::ALL[step.index() + 1]);
                                }
                            }
                        },
                    );
                });
            });
        });
    }

    fn step_body(&mut self, ui: &mut Ui, step: Step, body: Rect) {
        let now = Instant::now();
        match step {
            Step::Buttons => {
                let next = Control::ALL
                    .iter()
                    .copied()
                    .find(|c| !self.state.seen.contains(c));
                let art =
                    Rect::from_min_size(body.min, Vec2::new(body.width(), body.height() - 50.0));
                draw::controller(ui.painter(), art, &self.state, next, now);
                ui.allocate_rect(art, Sense::hover());
                ui.horizontal_wrapped(|ui| {
                    for control in Control::ALL {
                        let seen = self.state.seen.contains(&control);
                        let (fill, color) = if seen {
                            (GREEN.gamma_multiply(0.16), GREEN)
                        } else {
                            (WELL, FAINT)
                        };
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(58.0, 28.0), Sense::hover());
                        ui.painter().rect_filled(rect, 7.0, fill);
                        ui.painter().text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            control.label(),
                            theme::semibold(11.5),
                            color,
                        );
                    }
                });
            }
            Step::Triggers => {
                ui.add_space(body.height() * 0.15);
                for (label, trigger) in [("LT", self.state.lt), ("RT", self.state.rt)] {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(label).font(theme::heavy(22.0)));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (text, color) = if trigger.full_travel {
                                ("recorrido completo".to_string(), GREEN)
                            } else {
                                (format!("máximo {:.0} %", trigger.peak * 100.0), MUTED)
                            };
                            ui.label(RichText::new(text).font(theme::semibold(14.0)).color(color));
                        });
                    });
                    let (rect, _) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::hover());
                    ui.painter().rect_filled(rect, 17.0, WELL);
                    let fill = Rect::from_min_size(
                        rect.min,
                        Vec2::new(rect.width() * trigger.value, rect.height()),
                    );
                    if fill.width() > 2.0 {
                        ui.painter().rect_filled(
                            fill,
                            17.0,
                            widgets::lerp_color(ACCENT, CYAN, trigger.value),
                        );
                    }
                    let x = rect.left() + rect.width() * trigger.peak;
                    ui.painter().line_segment(
                        [
                            Pos2::new(x, rect.top() - 4.0),
                            Pos2::new(x, rect.bottom() + 4.0),
                        ],
                        Stroke::new(2.5_f32, TEXT),
                    );
                    ui.add_space(26.0);
                }
            }
            Step::Sticks | Step::Rest => {
                let w = (body.width() - GUTTER) / 2.0;
                for (i, (title, color)) in [("Izquierdo", ACCENT), ("Derecho", CYAN)]
                    .iter()
                    .enumerate()
                {
                    let analyzer = if i == 0 {
                        &self.state.left
                    } else {
                        &self.state.right
                    };
                    let column = Rect::from_min_size(
                        body.min + Vec2::new((w + GUTTER) * i as f32, 0.0),
                        Vec2::new(w, body.height()),
                    );
                    let plot_side = (column.height() - 70.0).min(column.width());
                    let plot = Rect::from_center_size(
                        Pos2::new(column.center().x, column.top() + plot_side / 2.0),
                        Vec2::splat(plot_side),
                    );
                    draw::stick_plot(ui.painter(), plot, analyzer, now, *color);
                    let (status, status_color) = if step == Step::Sticks {
                        match analyzer.weak_sectors() {
                            Some(0) => ("llega al tope en todo el giro".to_string(), GREEN),
                            Some(weak) => (format!("{weak} zona(s) sin llegar al tope"), RED),
                            None => (
                                format!("borde recorrido: {:.0} %", analyzer.coverage() * 100.0),
                                MUTED,
                            ),
                        }
                    } else {
                        match analyzer.rest_offset {
                            Some(o) if o < 0.12 => (format!("drift {o:.3}: bien"), GREEN),
                            Some(o) => (format!("drift {o:.3}: alto"), RED),
                            None => ("midiendo… no lo toques".to_string(), AMBER),
                        }
                    };
                    let text_pos = Pos2::new(column.center().x, plot.bottom() + 22.0);
                    ui.painter().text(
                        text_pos,
                        Align2::CENTER_CENTER,
                        format!("Stick {}", title.to_lowercase()),
                        theme::semibold(13.0),
                        MUTED,
                    );
                    ui.painter().text(
                        text_pos + Vec2::new(0.0, 24.0),
                        Align2::CENTER_CENTER,
                        status,
                        theme::semibold(15.0),
                        status_color,
                    );
                }
            }
            Step::Rumble => {
                ui.add_space(body.height() * 0.08);
                let preset = super::PRESETS
                    .iter()
                    .position(|p| p.id == "heartbeat")
                    .unwrap_or(1);
                ui.horizontal(|ui| {
                    if widgets::primary_button(ui, "Vibrar", Vec2::new(160.0, 48.0), ACCENT)
                        .clicked()
                    {
                        self.preset = preset;
                        self.motor = Motor::Both;
                        self.play_preset();
                    }
                    if let Some((text, ok)) = &self.rumble_line() {
                        ui.label(
                            RichText::new(text)
                                .font(theme::regular(13.0))
                                .color(if *ok { MUTED } else { RED }),
                        );
                    }
                });
                ui.add_space(10.0);
                let (wave, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 120.0), Sense::hover());
                let p = &super::PRESETS[preset];
                let head = self
                    .playing
                    .map(|(start, len)| start.elapsed().as_secs_f32() / len.max(0.01));
                draw::waveform(
                    ui.painter(),
                    wave,
                    p.segments,
                    crate::rumble::pattern_length(p.segments),
                    self.strength,
                    head,
                    false,
                );
                ui.add_space(18.0);
                ui.label(RichText::new("¿Qué sentiste?").font(theme::semibold(16.0)));
                ui.horizontal(|ui| {
                    for (felt, label) in [
                        (Felt::Both, "En las dos manos"),
                        (Felt::One, "Solo en una"),
                        (Felt::Nothing, "Nada"),
                    ] {
                        let selected = self.guided.felt == Some(felt);
                        let color = if selected { ACCENT } else { PANEL_HI };
                        if widgets::primary_button(ui, label, Vec2::new(170.0, 42.0), color)
                            .clicked()
                        {
                            self.guided.felt = Some(felt);
                        }
                    }
                });
            }
            Step::Report => self.report_body(ui),
        }
    }

    fn report_body(&mut self, ui: &mut Ui) {
        let (score, checks) = health(&self.state);
        let failed = checks.iter().filter(|(_, c, _)| *c == Check::Fail).count()
            + usize::from(matches!(self.guided.felt, Some(Felt::One | Felt::Nothing)));
        let pending = checks
            .iter()
            .filter(|(_, c, _)| *c == Check::Pending)
            .count()
            + usize::from(self.guided.felt.is_none());
        let (verdict, detail, color) = if failed > 0 {
            (
                "Revisar el control",
                "Hay pruebas con falla: mira el detalle abajo.",
                RED,
            )
        } else if pending > 0 {
            (
                "Diagnóstico incompleto",
                "Algunas pruebas se saltaron; el resultado es parcial.",
                AMBER,
            )
        } else {
            ("Control en buen estado", "Pasó todas las pruebas.", GREEN)
        };
        ui.horizontal(|ui| {
            widgets::ring(
                ui,
                96.0,
                score,
                color,
                &format!("{}", (score * 100.0).round()),
                "SALUD",
            );
            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.add_space(18.0);
                ui.label(RichText::new(verdict).font(theme::heavy(24.0)).color(color));
                ui.label(
                    RichText::new(detail)
                        .font(theme::regular(14.0))
                        .color(MUTED),
                );
            });
        });
        ui.add_space(12.0);
        let rumble = match self.guided.felt {
            Some(Felt::Both) => (Check::Pass, "en las dos manos"),
            Some(Felt::One) => (Check::Fail, "solo en una mano"),
            Some(Felt::Nothing) => (Check::Fail, "no se sintió"),
            None => (Check::Pending, "sin probar"),
        };
        let rows: Vec<(String, Check, String)> = checks
            .iter()
            .map(|(label, check, hint)| (label.to_string(), *check, hint.to_string()))
            .chain(std::iter::once((
                "Vibración".to_string(),
                rumble.0,
                rumble.1.to_string(),
            )))
            .collect();
        egui::Grid::new("report")
            .num_columns(2)
            .spacing([28.0, 10.0])
            .show(ui, |ui| {
                for (i, (label, check, hint)) in rows.iter().enumerate() {
                    let (mark, color, note) = match check {
                        Check::Pass => ("●", GREEN, "aprobado".to_string()),
                        Check::Fail => (
                            "●",
                            RED,
                            if label == "Vibración" {
                                hint.clone()
                            } else {
                                "falla".to_string()
                            },
                        ),
                        Check::Pending => (
                            "○",
                            MUTED,
                            if label == "Vibración" {
                                hint.clone()
                            } else {
                                format!("pendiente: {hint}")
                            },
                        ),
                    };
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(mark).color(color));
                        ui.label(RichText::new(label).font(theme::semibold(14.0)));
                        ui.label(RichText::new(note).font(theme::regular(13.0)).color(color));
                    });
                    if i % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
        ui.add_space(10.0);
        let s = &self.state;
        let shape = |a: &crate::analysis::StickAnalyzer| match a.squareness() {
            Some(r) if r > 1.2 => "cuadrada",
            Some(r) if r > 1.08 => "intermedia",
            Some(_) => "circular",
            None => "—",
        };
        let resolution = |a: &crate::analysis::StickAnalyzer| {
            a.resolution_steps()
                .map_or("—".to_string(), |r| format!("{r} pasos"))
        };
        let rate = s
            .rate
            .peak
            .map_or("—".to_string(), |p| format!("{p:.0} Hz"));
        let declared = self
            .declared_hz
            .map_or(String::new(), |d| format!(" · USB declara {d:.0} Hz"));
        widgets::faint_text(
            ui,
            &format!(
                "Forma: izq. {} · der. {}   ·   Resolución: izq. {} · der. {}   ·   Tasa máx. {rate}{declared}",
                shape(&s.left),
                shape(&s.right),
                resolution(&s.left),
                resolution(&s.right)
            ),
        );
    }
}
