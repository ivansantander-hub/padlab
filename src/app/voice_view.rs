//! The brain's settings: turning the orders on, what can be said, and how they go.

use eframe::egui::{self, Pos2, Rect, RichText, Ui, Vec2};

use super::{GUTTER, TesterApp, place};
use crate::measure;
use crate::ui::theme::{self, MUTED, TEXT};
use crate::ui::widgets;

impl TesterApp {
    pub(super) fn voice_view(&mut self, ui: &mut Ui, area: Rect) {
        let top_h = 218.0;
        let top = Rect::from_min_size(area.min, Vec2::new(area.width(), top_h));
        place(ui, top, |ui| {
            widgets::card(ui, top.size(), "", |ui| {
                ui.label(RichText::new(t!("voice_view.title")).font(theme::heavy(22.0)));
                ui.add_space(4.0);
                widgets::faint_text(ui, t!("voice_view.about"));
                ui.add_space(4.0);
                let config = self.controller.config.lock();
                let (orders, assistant) = config
                    .map(|c| (c.voice_orders, c.assistant))
                    .unwrap_or_default();
                let (mut on, mut free) = (orders, assistant);
                widgets::toggle(ui, &mut on, t!("voice_view.toggle"));
                ui.add_space(4.0);
                widgets::toggle(ui, &mut free, t!("voice_view.assistant"));
                ui.add_space(2.0);
                widgets::faint_text(ui, t!("voice_view.assistant_about"));
                if (on, free) != (orders, assistant)
                    && self.demo.is_none()
                    && let Ok(mut config) = self.controller.config.lock()
                {
                    (config.voice_orders, config.assistant) = (on, free);
                    config.save();
                }
            });
        });
        let half = (area.width() - GUTTER) / 2.0;
        let rest = area.height() - top_h - GUTTER;
        let column = |i: f32, y: f32, height: f32| {
            let x = area.left() + i * (half + GUTTER);
            let y = area.top() + top_h + GUTTER + y;
            Rect::from_min_size(Pos2::new(x, y), Vec2::new(half, height))
        };
        let say = column(0.0, 0.0, rest);
        place(ui, say, |ui| {
            widgets::card(ui, say.size(), t!("voice_view.say"), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("say")
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        for (title, lines) in [
                            (t!("voice_view.windows"), t!("voice_view.windows_say")),
                            (t!("voice_view.tabs"), t!("voice_view.tabs_say")),
                            (t!("voice_view.pages"), t!("voice_view.pages_say")),
                            (t!("voice_view.mac"), t!("voice_view.mac_say")),
                            (t!("voice_view.apps"), t!("voice_view.apps_say")),
                            (t!("voice_view.screens"), t!("voice_view.screens_say")),
                            (t!("voice_view.system"), t!("voice_view.system_say")),
                        ] {
                            ui.add_space(5.0);
                            let title = RichText::new(title).font(theme::semibold(13.5));
                            ui.label(title.color(TEXT));
                            let lines = RichText::new(lines).font(theme::regular(13.0));
                            ui.label(lines.color(MUTED));
                        }
                    });
            });
        });
        // The figures keep their place; the settings scroll in what is left.
        let sum_h = 140.0;
        let how_h = rest - sum_h - GUTTER;
        let how = column(1.0, 0.0, how_h);
        place(ui, how, |ui| {
            widgets::card(ui, how.size(), "", |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("how")
                    .auto_shrink(false)
                    .show(ui, |ui| self.brain_settings(ui));
            });
        });
        let sum = column(1.0, how_h + GUTTER, sum_h);
        place(ui, sum, |ui| {
            widgets::card(ui, sum.size(), t!("voice_view.measures"), measures);
        });
    }
}

impl TesterApp {
    /// When it answers out loud, with which voice and how fast.
    pub(super) fn speech_settings(&mut self, ui: &mut Ui) {
        use crate::speech::{self, When};

        ui.label(
            RichText::new(t!("voice_view.speech"))
                .font(theme::semibold(13.5))
                .color(TEXT),
        );
        if !cfg!(target_os = "macos") {
            widgets::faint_text(ui, t!("voice_view.speech_only_mac"));
            return;
        }
        widgets::faint_text(ui, t!("voice_view.speech_about"));
        ui.add_space(4.0);
        let Ok(before) = self.controller.config.lock().map(|c| c.speech.clone()) else {
            return;
        };
        let mut speech = before.clone();
        let wide = ui.available_width() - 24.0;
        let names = When::ALL.map(|w| match w {
            When::Spoken => t!("voice_view.speech_spoken"),
            When::Always => t!("voice_view.speech_always"),
            When::Never => t!("voice_view.speech_never"),
        });
        let chosen = When::ALL.iter().position(|w| *w == speech.when);
        if let Some(when) = widgets::segmented(ui, &names, chosen.unwrap_or_default(), wide) {
            speech.when = When::ALL[when];
        }
        if speech.when != When::Never {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let shown = if speech.voice.is_empty() {
                    t!("voice_view.speech_best")
                } else {
                    speech.voice.as_str()
                };
                let shown = shown.to_string();
                egui::ComboBox::from_id_salt("speech-voice")
                    .width(wide - 130.0)
                    .selected_text(shown)
                    .truncate()
                    .height(260.0)
                    .show_ui(ui, |ui| {
                        let best = t!("voice_view.speech_best");
                        ui.selectable_value(&mut speech.voice, String::new(), best);
                        for voice in speech::known(crate::i18n::lang()) {
                            let name = voice.name.clone();
                            ui.selectable_value(&mut speech.voice, voice.name, name);
                        }
                    });
                let size = Vec2::new(110.0, 26.0);
                let test = widgets::ghost_button(ui, t!("voice_view.speech_try"), size);
                if test.clicked() && !crate::controller::Controller::still() {
                    speech::try_out(speech.clone());
                }
            });
            ui.add_space(6.0);
            let speeds = [
                t!("voice_view.speech_slow"),
                t!("voice_view.speech_normal"),
                t!("voice_view.speech_fast"),
            ];
            let chosen = speech::SPEEDS.iter().position(|s| *s == speech.speed);
            if let Some(speed) = widgets::segmented(ui, &speeds, chosen.unwrap_or(1), wide) {
                speech.speed = speech::SPEEDS[speed];
            }
            ui.add_space(2.0);
            widgets::faint_text(ui, t!("voice_view.speech_more"));
        }
        if speech != before
            && self.demo.is_none()
            && let Ok(mut config) = self.controller.config.lock()
        {
            config.speech = speech;
            config.save();
        }
    }
}

/// How many worked and how long they take, for each one that does them.
fn measures(ui: &mut Ui) {
    const DAYS: i64 = 7;
    let sum = measure::summary(&measure::recent(DAYS));
    if sum.all.count == 0 {
        widgets::faint_text(ui, t!("voice_view.no_measures"));
        return;
    }
    let small = |text: &str| RichText::new(text).font(theme::regular(12.5)).color(MUTED);
    let value = |text: String| RichText::new(text).font(theme::semibold(13.5)).color(TEXT);
    egui::Grid::new("measures")
        .num_columns(4)
        .spacing(Vec2::new(26.0, 6.0))
        .show(ui, |ui| {
            for title in ["", "", t!("voice_view.works"), t!("voice_view.half")] {
                ui.label(small(title));
            }
            ui.end_row();
            for (name, group) in [("PadLab", sum.padlab), ("Claude", sum.claude)] {
                ui.label(value(name.into()));
                ui.label(small(&t!("voice_view.orders", count = group.count)));
                ui.label(value(format!("{} %", group.percent())));
                ui.label(value(measure::time(group.half_ms)));
                ui.end_row();
            }
        });
}
