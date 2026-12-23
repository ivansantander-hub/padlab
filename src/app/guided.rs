//! Guided diagnostic: one step at a time (buttons, triggers, sticks, rest, rumble) and a verdict.

use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};

use super::{Check, GUTTER, TesterApp, health, place};
use crate::input::Control;
use crate::rumble::Motor;
use crate::ui::theme::{
    self, AMBER, BORDER, CYAN, FAINT, GREEN, MUTED, PANEL_HI, RED, TEXT, WELL, accent,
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
            Step::Buttons => t!("guided.step_buttons"),
            Step::Triggers => t!("guided.step_triggers"),
            Step::Sticks => t!("guided.step_sticks"),
            Step::Rest => t!("guided.step_rest"),
            Step::Rumble => t!("guided.step_rumble"),
            Step::Report => t!("guided.step_report"),
        }
    }

    fn instruction(self) -> &'static str {
        match self {
            Step::Buttons => t!("guided.instruction_buttons"),
            Step::Triggers => t!("guided.instruction_triggers"),
            Step::Sticks => t!("guided.instruction_sticks"),
            Step::Rest => t!("guided.instruction_rest"),
            Step::Rumble => t!("guided.instruction_rumble"),
            Step::Report => t!("guided.instruction_report"),
        }
    }

    fn detail(self) -> &'static str {
        match self {
            Step::Buttons => t!("guided.detail_buttons"),
            Step::Triggers => t!("guided.detail_triggers"),
            Step::Sticks => t!("guided.detail_sticks"),
            Step::Rest => t!("guided.detail_rest"),
            Step::Rumble => t!("guided.detail_rumble"),
            Step::Report => t!("guided.detail_report"),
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
        // What the pad does not have needs no testing.
        let face = crate::pads::active();
        let sticks = || {
            [&s.left, &s.right]
                .into_iter()
                .take(usize::from(face.sticks()))
        };
        match step {
            Step::Buttons => s.seen.len() == face.controls().len(),
            Step::Triggers => {
                (s.lt.full_travel || !face.has(Control::Lt))
                    && (s.rt.full_travel || !face.has(Control::Rt))
            }
            Step::Sticks => sticks().all(|a| a.weak_sectors().is_some()),
            Step::Rest => sticks().all(|a| a.rest_offset.is_some()),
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
            widgets::card(ui, rail.size(), t!("guided.title"), |ui| {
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
                        (accent(), Color32::WHITE)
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
                    if done == 5 { GREEN } else { accent() },
                );
                widgets::faint_text(ui, &t!("guided.steps_done", done = done));
            });
        });

        let stage = Rect::from_min_max(Pos2::new(rail.right() + GUTTER, area.top()), area.max);
        place(ui, stage, |ui| {
            widgets::card(ui, stage.size(), "", |ui| {
                let step = self.guided.step;
                ui.label(
                    RichText::new(t!("guided.step_counter", step = step.index() + 1))
                        .font(theme::semibold(11.0))
                        .color(CYAN),
                );
                ui.label(RichText::new(step.instruction()).font(theme::heavy(28.0)));
                ui.label(
                    RichText::new(step.detail())
                        .font(theme::regular(14.5))
                        .color(MUTED),
                );
                ui.add_space(10.0);
                let body_h = ui.available_height() - 80.0;
                let body =
                    Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), body_h));
                ui.allocate_rect(body, Sense::hover());
                place(ui, body, |ui| self.step_body(ui, step, body));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if step != Step::Buttons
                        && widgets::ghost_button(ui, t!("guided.back"), Vec2::new(110.0, 40.0))
                            .clicked()
                    {
                        self.go(Step::ALL[step.index() - 1]);
                    }
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| match step {
                            Step::Report => {
                                if widgets::primary_button(
                                    ui,
                                    t!("guided.export_report"),
                                    Vec2::new(180.0, 40.0),
                                    accent(),
                                )
                                .clicked()
                                {
                                    self.export_report();
                                }
                                if widgets::ghost_button(
                                    ui,
                                    t!("guided.repeat"),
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
                                    (t!("guided.next"), GREEN)
                                } else {
                                    (t!("guided.skip_step"), PANEL_HI)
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
                let face = crate::pads::active();
                let next = face
                    .controls()
                    .into_iter()
                    .find(|c| !self.state.seen.contains(c));
                let art =
                    Rect::from_min_size(body.min, Vec2::new(body.width(), body.height() - 50.0));
                draw::controller(ui.painter(), art, &self.state, next, now);
                ui.allocate_rect(art, Sense::hover());
                ui.horizontal_wrapped(|ui| {
                    for control in face.controls() {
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
                            face.printed(control),
                            theme::semibold(11.5),
                            color,
                        );
                    }
                });
            }
            Step::Triggers => {
                ui.add_space(body.height() * 0.15);
                for (control, trigger) in
                    [(Control::Lt, self.state.lt), (Control::Rt, self.state.rt)]
                {
                    let face = crate::pads::active();
                    if !face.has(control) {
                        continue;
                    }
                    let label = face.printed(control);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(label).font(theme::heavy(22.0)));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (text, color) = if trigger.full_travel {
                                (t!("guided.full_travel").to_string(), GREEN)
                            } else {
                                let percent = format!("{:.0}", trigger.peak * 100.0);
                                (t!("guided.trigger_peak", percent = percent), MUTED)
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
                            widgets::lerp_color(accent(), CYAN, trigger.value),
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
                for (i, (title, color)) in [
                    (t!("guided.stick_left"), accent()),
                    (t!("guided.stick_right"), CYAN),
                ]
                .iter()
                .enumerate()
                .take(usize::from(crate::pads::active().sticks()))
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
                            Some(0) => (t!("guided.rim_full").to_string(), GREEN),
                            Some(weak) => (t!("guided.rim_weak", weak = weak), RED),
                            None => {
                                let percent = format!("{:.0}", analyzer.coverage() * 100.0);
                                (t!("guided.rim_coverage", percent = percent), MUTED)
                            }
                        }
                    } else {
                        match analyzer.rest_offset {
                            Some(o) if o < 0.12 => {
                                (t!("guided.drift_ok", value = format!("{o:.3}")), GREEN)
                            }
                            Some(o) => (t!("guided.drift_high", value = format!("{o:.3}")), RED),
                            None => (t!("guided.measuring_rest").to_string(), AMBER),
                        }
                    };
                    let text_pos = Pos2::new(column.center().x, plot.bottom() + 22.0);
                    ui.painter().text(
                        text_pos,
                        Align2::CENTER_CENTER,
                        *title,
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
                    if widgets::primary_button(
                        ui,
                        t!("guided.rumble_button"),
                        Vec2::new(160.0, 48.0),
                        accent(),
                    )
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
                ui.label(RichText::new(t!("guided.what_did_you_feel")).font(theme::semibold(16.0)));
                ui.horizontal(|ui| {
                    for (felt, label) in [
                        (Felt::Both, t!("guided.felt_both")),
                        (Felt::One, t!("guided.felt_one")),
                        (Felt::Nothing, t!("guided.felt_nothing")),
                    ] {
                        let selected = self.guided.felt == Some(felt);
                        let color = if selected { accent() } else { PANEL_HI };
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
                t!("guided.verdict_check"),
                t!("guided.verdict_check_detail"),
                RED,
            )
        } else if pending > 0 {
            (
                t!("guided.verdict_incomplete"),
                t!("guided.verdict_incomplete_detail"),
                AMBER,
            )
        } else {
            (
                t!("guided.verdict_good"),
                t!("guided.verdict_good_detail"),
                GREEN,
            )
        };
        ui.horizontal(|ui| {
            widgets::ring(
                ui,
                96.0,
                score,
                color,
                &format!("{}", (score * 100.0).round()),
                t!("guided.health"),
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
            Some(Felt::Both) => (Check::Pass, t!("guided.rumble_both")),
            Some(Felt::One) => (Check::Fail, t!("guided.rumble_one")),
            Some(Felt::Nothing) => (Check::Fail, t!("guided.rumble_nothing")),
            None => (Check::Pending, t!("guided.rumble_untested")),
        };
        // (label, result, hint, whether the hint is the whole note: the rumble row)
        let rows: Vec<(&str, Check, &str, bool)> = checks
            .iter()
            .map(|(label, check, hint)| (*label, *check, *hint, false))
            .chain(std::iter::once((
                t!("guided.step_rumble"),
                rumble.0,
                rumble.1,
                true,
            )))
            .collect();
        egui::Grid::new("report")
            .num_columns(2)
            .spacing([28.0, 10.0])
            .show(ui, |ui| {
                for (i, (label, check, hint, hint_only)) in rows.iter().enumerate() {
                    let (mark, color, note) = match check {
                        Check::Pass => ("●", GREEN, t!("guided.passed").to_string()),
                        Check::Fail => (
                            "●",
                            RED,
                            if *hint_only {
                                (*hint).to_string()
                            } else {
                                t!("guided.failed").to_string()
                            },
                        ),
                        Check::Pending => (
                            "○",
                            MUTED,
                            if *hint_only {
                                (*hint).to_string()
                            } else {
                                t!("guided.pending", hint = hint)
                            },
                        ),
                    };
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(mark).color(color));
                        ui.label(RichText::new(*label).font(theme::semibold(14.0)));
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
            Some(r) if r > 1.2 => t!("guided.shape_square"),
            Some(r) if r > 1.08 => t!("guided.shape_mid"),
            Some(_) => t!("guided.shape_round"),
            None => "—",
        };
        let resolution = |a: &crate::analysis::StickAnalyzer| {
            a.resolution_steps().map_or("—".to_string(), |r| {
                t!("guided.resolution_steps", steps = r)
            })
        };
        let rate = s
            .rate
            .peak
            .map_or("—".to_string(), |p| format!("{p:.0} Hz"));
        let declared = self.declared_hz.map_or(String::new(), |d| {
            t!("guided.usb_declared", hz = format!("{d:.0}"))
        });
        widgets::faint_text(
            ui,
            &t!(
                "guided.summary",
                left_shape = shape(&s.left),
                right_shape = shape(&s.right),
                left_resolution = resolution(&s.left),
                right_resolution = resolution(&s.right),
                rate = rate,
                declared = declared,
            ),
        );
    }
}
