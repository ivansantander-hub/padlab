//! The «Voice» tab: turning the orders on, what can be said, and how the last ones went.

use eframe::egui::{Pos2, Rect, RichText, Ui, Vec2};

use super::switcher_view::elide;
use super::{GUTTER, TesterApp, place};
use crate::orders;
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
        let how_h = 196.0;
        let how = column(1.0, 0.0, how_h);
        place(ui, how, |ui| {
            widgets::card(ui, how.size(), t!("voice_view.how"), |ui| {
                for line in [
                    t!("voice_view.how_1"),
                    t!("voice_view.how_2"),
                    t!("voice_view.how_3"),
                    t!("voice_view.how_4"),
                    t!("voice_view.how_5"),
                ] {
                    ui.add_space(3.0);
                    ui.label(RichText::new(line).font(theme::regular(13.5)));
                }
            });
        });
        let last = column(1.0, how_h + GUTTER, rest - how_h - GUTTER);
        place(ui, last, |ui| {
            widgets::card(ui, last.size(), t!("voice_view.last"), |ui| {
                let said = orders::said();
                if said.is_empty() {
                    widgets::faint_text(ui, t!("voice_view.none_yet"));
                }
                const EACH: f32 = 50.0;
                let room = ((last.height() - 60.0) / EACH).max(1.0) as usize;
                for said in said.iter().take(room) {
                    ui.add_space(4.0);
                    let words = t!("voice_view.said", words = elide(&said.words, 60));
                    ui.label(RichText::new(words).font(theme::semibold(13.5)).color(TEXT));
                    let (text, color) = match &said.went {
                        Ok(done) => (done, GREEN),
                        Err(why) => (why, AMBER),
                    };
                    let text = RichText::new(elide(text, 72)).font(theme::regular(13.0));
                    ui.label(text.color(color));
                }
            });
        });
    }
}
