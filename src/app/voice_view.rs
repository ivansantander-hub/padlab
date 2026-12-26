//! The «Voice» tab: turning the orders on, what can be said, and how the last ones went.

use eframe::egui::{self, Pos2, Rect, RichText, Ui, Vec2};

use super::switcher_view::elide;
use super::{GUTTER, TesterApp, place};
use crate::measure::{self, By, End};
use crate::ui::theme::{self, AMBER, GREEN, MUTED, TEXT};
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
        let how_h = 168.0;
        let how = column(1.0, 0.0, how_h);
        place(ui, how, |ui| {
            widgets::card(ui, how.size(), t!("voice_view.how"), |ui| {
                for line in [
                    t!("voice_view.how_1"),
                    t!("voice_view.how_2"),
                    t!("voice_view.how_3"),
                    t!("voice_view.how_4"),
                ] {
                    ui.add_space(3.0);
                    ui.label(RichText::new(line).font(theme::regular(13.5)));
                }
            });
        });
        let sum_h = 134.0;
        let sum = column(1.0, how_h + GUTTER, sum_h);
        place(ui, sum, |ui| {
            widgets::card(ui, sum.size(), t!("voice_view.measures"), measures);
        });
        let above = how_h + sum_h + 2.0 * GUTTER;
        let last = column(1.0, above, rest - above);
        place(ui, last, |ui| {
            widgets::card(ui, last.size(), t!("voice_view.last"), |ui| {
                const EACH: f32 = 50.0;
                let room = ((last.height() - 50.0) / EACH).max(1.0) as usize;
                let said = measure::last(room);
                if said.is_empty() {
                    widgets::faint_text(ui, t!("voice_view.none_yet"));
                }
                for said in said {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let words = t!("voice_view.said", words = elide(&said.words, 48));
                        ui.label(RichText::new(words).font(theme::semibold(13.5)).color(TEXT));
                        let by = match said.by {
                            By::Claude => "Claude · ",
                            By::Padlab => "PadLab · ",
                            By::Nobody => "",
                        };
                        let took = format!("{by}{}", measure::time(said.total_ms));
                        ui.label(RichText::new(took).font(theme::regular(12.5)).color(MUTED));
                    });
                    let color = if said.end == End::Done { GREEN } else { AMBER };
                    let text = RichText::new(elide(&said.result, 72)).font(theme::regular(13.0));
                    ui.label(text.color(color));
                }
            });
        });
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
