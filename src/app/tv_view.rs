//! The TV: its part of the panel, and its tab in the window, where it is turned on and linked.
//! [`crate::tv`] does the work.

use std::time::Duration;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Painter, Pos2, Rect, RichText, Stroke, StrokeKind, Ui,
    Vec2,
};

use super::panel_view::{INDENT, SLIM, empty, folder_mark, scrolled};
use super::switcher_view::elide;
use super::{GUTTER, TesterApp, place};
use crate::tv::remote::{Page, Remote, Row, rows};
use crate::tv::{self, Command, Doing, State};
use crate::ui::symbols::symbol;
use crate::ui::theme::{
    self, AMBER, BLUE, BORDER, CYAN, FAINT, GREEN, MUTED, RED, TEXT, WELL, accent,
};
use crate::ui::widgets;

/// What a section's title takes, and the time bar under what was sent.
const SECTION: f32 = 32.0;
const BAR: f32 = 22.0;

/// The TV's name at the right of the panel's header.
pub(super) fn header(painter: &Painter, right: Pos2) {
    let name = tv::state().tv.map(|tv| tv.name).unwrap_or_default();
    let font = theme::semibold(13.0);
    painter.text(right, Align2::RIGHT_CENTER, elide(&name, 34), font, MUTED);
}

/// What PadLab is waiting for, or what went wrong.
pub(super) fn note() -> Option<(String, Color32)> {
    let state = tv::state();
    let doing = state.doing.map(|doing| match doing {
        Doing::Looking => t!("tv_view.looking"),
        Doing::Asking => t!("tv_view.asking"),
        Doing::Searching => t!("tv_view.searching"),
        Doing::Pairing => t!("tv_view.pairing"),
        Doing::Moving => t!("tv_view.moving"),
    });
    doing
        .map(|text| (text.into(), CYAN))
        .or_else(|| state.error.map(|e| (e.text().into(), AMBER)))
        .or_else(|| {
            let (text, color) = match state.arranged? {
                Ok(done) => (done, GREEN),
                Err(why) => (why, AMBER),
            };
            Some((elide(&text, 92), color))
        })
}

pub(super) fn draw(ui: &Ui, painter: &Painter, list: Rect, remote: &Remote) {
    let state = tv::state();
    match remote.page {
        Page::Rows => draw_rows(ui, painter, list, remote, &state),
        Page::Found => draw_found(ui, painter, list, remote, &state),
        Page::Files => draw_files(ui, painter, list, remote, &state),
        Page::Code => draw_code(painter, list, remote),
    }
}

/// The title that goes above a row, when it is the first of its kind.
fn section(row: Row, paired: bool) -> Option<&'static str> {
    match row {
        Row::Volume | Row::Sent => None,
        Row::Pair if paired => Some(t!("tv_view.section_tv")),
        Row::Say | Row::YouTube | Row::Pair => Some(t!("tv_view.section_youtube")),
        Row::App(_) => Some(t!("tv_view.section_apps")),
        Row::Send | Row::Mirror | Row::Windows => Some(t!("tv_view.section_mac")),
        Row::Other => Some(t!("tv_view.section_tv")),
    }
}

/// The icon, the name and the fact of a row.
fn row_text(row: Row, state: &State) -> (&'static str, String, String) {
    match row {
        Row::Volume => {
            let volume = state.volume.map_or("…".into(), |v| v.to_string());
            ("speaker.wave.2.fill", t!("tv_view.volume").into(), volume)
        }
        Row::Say => (
            "magnifyingglass",
            t!("tv_view.say").into(),
            t!("tv_view.say_fact").into(),
        ),
        Row::YouTube => {
            let title = state.video.as_ref().map(|v| v.title.clone());
            let fact = match (&title, state.paused) {
                (_, true) => t!("tv_view.paused"),
                (Some(_), false) => t!("tv_view.playing"),
                (None, false) => "",
            };
            let title = title.unwrap_or_else(|| t!("tv_view.youtube").into());
            ("play.rectangle.fill", title, fact.into())
        }
        Row::App(at) => {
            let app = state.apps.get(at);
            let open = app.is_some_and(|a| a.open);
            let fact = if open { t!("tv_view.open") } else { "" };
            let name = app.map(|a| a.name).unwrap_or_default();
            ("film", name.into(), fact.into())
        }
        Row::Sent => {
            let sent = state.sent.as_ref();
            let name = sent.map(|s| s.name.clone()).unwrap_or_default();
            let fact = match sent {
                Some(s) if s.starting => t!("tv_view.starting").into(),
                Some(s) if s.paused => t!("tv_view.paused").into(),
                Some(s) if !s.picture => clock(s.at),
                _ => String::new(),
            };
            ("tv", name, fact)
        }
        Row::Send => (
            "square.and.arrow.up",
            t!("tv_view.send").into(),
            String::new(),
        ),
        Row::Mirror => (
            "rectangle.on.rectangle",
            t!("tv_view.mirror").into(),
            state
                .shared
                .map_or_else(String::new, |how| format!("‹  {}  ›", how.text())),
        ),
        Row::Windows => (
            "macwindow.on.rectangle",
            t!("tv_view.windows").into(),
            t!("tv_view.say_fact").into(),
        ),
        Row::Pair => {
            let name = if state.paired {
                t!("tv_view.pair_again")
            } else {
                t!("tv_view.pair")
            };
            ("link", name.into(), String::new())
        }
        Row::Other => (
            "arrow.triangle.2.circlepath",
            t!("tv_view.other").into(),
            state
                .others
                .first()
                .map(|t| t.name.clone())
                .unwrap_or_default(),
        ),
    }
}

/// `1:02:03` or `4:05`.
fn clock(at: Duration) -> String {
    let s = at.as_secs();
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        hours => format!("{hours}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

fn draw_rows(ui: &Ui, painter: &Painter, list: Rect, remote: &Remote, state: &State) {
    let rows = rows(state);
    if rows.is_empty() {
        if state.doing.is_none() {
            let hint = t!("tv_view.missing_hint");
            empty(painter, list, t!("tv_view.missing"), hint);
        }
        return;
    }
    let titles: Vec<Option<&str>> = (0..rows.len())
        .map(|i| {
            let before = i
                .checked_sub(1)
                .and_then(|b| section(rows[b], state.paired));
            section(rows[i], state.paired).filter(|title| before != Some(title))
        })
        .collect();
    let timed = |row: Row| {
        let known = |s: &tv::Sent| !s.picture && !s.length.is_zero();
        row == Row::Sent && state.sent.as_ref().is_some_and(known)
    };
    let heights: Vec<(f32, f32)> = rows
        .iter()
        .zip(&titles)
        .map(|(row, title)| {
            let above = if title.is_some() { SECTION } else { 0.0 };
            (above, SLIM + if timed(*row) { BAR } else { 0.0 })
        })
        .collect();
    let at = remote.chosen(&rows);
    scrolled(ui, painter, list, "tv", &heights, at, false, |i, rect| {
        if let Some(title) = titles[i] {
            painter.text(
                Pos2::new(rect.min.x + 14.0, rect.min.y - 11.0),
                Align2::LEFT_CENTER,
                title,
                theme::semibold(12.5),
                FAINT,
            );
        }
        let (icon, name, fact) = row_text(rows[i], state);
        let y = rect.min.y + SLIM / 2.0;
        symbol(painter, icon, Pos2::new(rect.min.x + 24.0, y), 14.0, MUTED);
        let left = Pos2::new(rect.min.x + INDENT, y);
        let right = Pos2::new(rect.max.x - 14.0, y);
        if rows[i] == Row::Volume {
            let name = painter.text(left, Align2::LEFT_CENTER, name, theme::semibold(15.5), TEXT);
            let from = Pos2::new(name.max.x + 20.0, y - 3.0);
            let to = Pos2::new(right.x - 42.0, y + 3.0);
            let share = f32::from(state.volume.unwrap_or_default()) / 100.0;
            bar(painter, Rect::from_min_max(from, to), share);
        } else {
            let room = if fact.is_empty() { 66 } else { 46 };
            let font = theme::semibold(15.5);
            painter.text(left, Align2::LEFT_CENTER, elide(&name, room), font, TEXT);
        }
        let open = matches!(rows[i], Row::App(_));
        let color = if open { GREEN } else { MUTED };
        let font = theme::semibold(13.0);
        painter.text(right, Align2::RIGHT_CENTER, elide(&fact, 38), font, color);
        if let Some(sent) = state.sent.as_ref().filter(|_| timed(rows[i])) {
            let y = rect.min.y + SLIM + 4.0;
            let length = painter.text(
                Pos2::new(right.x, y),
                Align2::RIGHT_CENTER,
                clock(sent.length),
                theme::semibold(12.5),
                FAINT,
            );
            let from = Pos2::new(left.x, y - 2.0);
            let to = Pos2::new(length.min.x - 12.0, y + 2.0);
            let share = sent.at.as_secs_f32() / sent.length.as_secs_f32();
            bar(painter, Rect::from_min_max(from, to), share);
        }
    });
}

fn bar(painter: &Painter, rect: Rect, share: f32) {
    let round = CornerRadius::same(3);
    painter.rect_filled(rect, round, BORDER);
    let done = Vec2::new(rect.width() * share.clamp(0.0, 1.0), rect.height());
    painter.rect_filled(Rect::from_min_size(rect.min, done), round, TEXT);
}

fn draw_found(ui: &Ui, painter: &Painter, list: Rect, remote: &Remote, state: &State) {
    if state.doing == Some(Doing::Searching) || state.found.is_empty() {
        return;
    }
    const HIGH: f32 = 60.0;
    let heights = vec![(0.0, HIGH); state.found.len()];
    let at = remote.at.min(state.found.len() - 1);
    scrolled(
        ui,
        painter,
        list,
        "tv-found",
        &heights,
        at,
        false,
        |i, row| {
            let video = &state.found[i];
            let left = Pos2::new(row.min.x + 16.0, row.min.y + 21.0);
            let font = theme::semibold(15.5);
            painter.text(
                left,
                Align2::LEFT_CENTER,
                elide(&video.title, 66),
                font,
                TEXT,
            );
            let under = Pos2::new(left.x, row.min.y + 42.0);
            let font = theme::semibold(13.0);
            let channel = elide(&video.channel, 50);
            painter.text(under, Align2::LEFT_CENTER, channel, font.clone(), MUTED);
            let length = match video.length.as_str() {
                "" => t!("tv_view.live"),
                length => length,
            };
            let right = Pos2::new(row.max.x - 14.0, under.y);
            painter.text(right, Align2::RIGHT_CENTER, length, font, MUTED);
        },
    );
}

fn draw_files(ui: &Ui, painter: &Painter, list: Rect, remote: &Remote, state: &State) {
    let path = state.folder.as_ref().and_then(|f| f.path.as_ref());
    let title = path.map_or_else(
        || t!("tv_view.places").to_string(),
        |path| {
            let inside = path.strip_prefix(crate::folders::home()).unwrap_or(path);
            let steps: Vec<_> = inside.iter().map(|s| s.to_string_lossy()).collect();
            steps.join(" › ")
        },
    );
    painter.text(
        Pos2::new(list.min.x + 12.0, list.min.y + 14.0),
        Align2::LEFT_CENTER,
        elide(&title, 86),
        theme::semibold(13.0),
        MUTED,
    );
    let list = Rect::from_min_max(Pos2::new(list.min.x, list.min.y + 30.0), list.max);
    let painter = &painter.with_clip_rect(list);
    let Some(entries) = state.folder.as_ref().and_then(|f| f.entries.as_ref()) else {
        empty(painter, list, t!("tv_view.loading"), "");
        return;
    };
    if entries.is_empty() {
        empty(painter, list, t!("tv_view.empty_folder"), "");
        return;
    }
    let heights = vec![(0.0, SLIM); entries.len()];
    let at = remote.at.min(entries.len() - 1);
    scrolled(
        ui,
        painter,
        list,
        "tv-files",
        &heights,
        at,
        false,
        |i, row| {
            let center = Pos2::new(row.min.x + 24.0, row.center().y);
            let entry = &entries[i];
            if entry.folder {
                folder_mark(painter, center);
            } else {
                symbol(painter, "play.rectangle", center, 14.0, MUTED);
            }
            let left = Pos2::new(row.min.x + INDENT, center.y);
            let font = theme::semibold(15.0);
            painter.text(
                left,
                Align2::LEFT_CENTER,
                elide(&entry.name, 62),
                font,
                TEXT,
            );
            if entry.folder {
                let right = Pos2::new(row.max.x - 14.0, center.y);
                let font = theme::semibold(12.5);
                painter.text(right, Align2::RIGHT_CENTER, "›", font, MUTED);
            }
        },
    );
}

fn draw_code(painter: &Painter, list: Rect, remote: &Remote) {
    const CELL: Vec2 = Vec2::new(38.0, 52.0);
    /// Between two digits, and what is added after each three.
    const NEAR: f32 = 6.0;
    const APART: f32 = 12.0;
    let center = list.center();
    painter.text(
        center - Vec2::Y * 70.0,
        Align2::CENTER_CENTER,
        t!("tv_view.code_title"),
        theme::heavy(17.0),
        TEXT,
    );
    let count = remote.code.len() as f32;
    let width = count * CELL.x + (count - 1.0) * NEAR + 3.0 * APART;
    let mut x = center.x - width / 2.0;
    for (i, digit) in remote.code.iter().enumerate() {
        if i > 0 {
            x += NEAR + if i % 3 == 0 { APART } else { 0.0 };
        }
        let cell = Rect::from_min_size(Pos2::new(x, center.y - CELL.y / 2.0), CELL);
        let on = i == remote.digit;
        painter.rect(
            cell,
            CornerRadius::same(9),
            if on { accent() } else { WELL },
            Stroke::new(1.0_f32, BORDER),
            StrokeKind::Inside,
        );
        let color = if on { Color32::WHITE } else { TEXT };
        let font = theme::heavy(22.0);
        painter.text(cell.center(), Align2::CENTER_CENTER, digit, font, color);
        x = cell.max.x;
    }
    painter.text(
        center + Vec2::Y * 62.0,
        Align2::CENTER_CENTER,
        t!("tv_view.code_hint"),
        theme::semibold(13.5),
        MUTED,
    );
}

/// What each button does now, for the panel's footer.
pub(super) fn buttons(remote: &Remote) -> Vec<(&'static str, Color32, &'static str)> {
    let state = tv::state();
    let back = ("B", RED, t!("tv_view.b_back"));
    match remote.page {
        Page::Found => vec![
            ("A", GREEN, t!("tv_view.b_play")),
            ("Y", AMBER, t!("tv_view.b_search")),
            back,
        ],
        Page::Files => vec![("A", GREEN, t!("tv_view.b_choose")), back],
        Page::Code => vec![
            ("L", MUTED, t!("tv_view.b_digit")),
            ("A", GREEN, t!("tv_view.b_link")),
            ("X", BLUE, t!("tv_view.b_clear")),
            back,
        ],
        Page::Rows => {
            let rows = rows(&state);
            let Some(row) = rows.get(remote.chosen(&rows)) else {
                return vec![("A", GREEN, t!("tv_view.b_look")), back];
            };
            row_buttons(*row, &state, back)
        }
    }
}

fn row_buttons(
    row: Row,
    state: &State,
    back: (&'static str, Color32, &'static str),
) -> Vec<(&'static str, Color32, &'static str)> {
    let hold = |paused| {
        if paused {
            t!("tv_view.b_go_on")
        } else {
            t!("tv_view.b_pause")
        }
    };
    let moving = state.sent.as_ref().filter(|s| !s.picture);
    let does = match row {
        Row::Volume => None,
        Row::Sent => moving.map(|s| hold(s.paused)),
        Row::Say => Some(t!("tv_view.b_search")),
        Row::YouTube => Some(hold(state.paused)),
        Row::App(at) if state.apps.get(at).is_some_and(|a| a.open) => Some(t!("tv_view.b_close")),
        Row::App(_) => Some(t!("tv_view.b_open")),
        Row::Mirror if state.shared.is_some() => Some(t!("tv_view.b_unmirror")),
        Row::Mirror => Some(t!("tv_view.b_mirror")),
        Row::Windows => Some(t!("tv_view.b_say")),
        Row::Send => Some(t!("tv_view.b_choose")),
        Row::Pair => Some(t!("tv_view.b_link")),
        Row::Other => Some(t!("tv_view.b_change")),
    };
    let mut items = Vec::new();
    items.extend(does.map(|does| ("A", GREEN, does)));
    let sides = match row {
        Row::YouTube => [t!("tv_view.b_previous"), t!("tv_view.b_next")],
        Row::Sent if moving.is_some() => ["−30 s", "+30 s"],
        Row::Mirror if state.shared.is_some() => {
            [t!("tv_view.b_way_before"), t!("tv_view.b_way_next")]
        }
        _ => [t!("tv_view.b_down"), t!("tv_view.b_up")],
    };
    items.push(("←", MUTED, sides[0]));
    items.push(("→", MUTED, sides[1]));
    if state.sent.is_some() {
        items.push(("X", BLUE, t!("tv_view.b_stop")));
    }
    if row == Row::Mirror {
        items.push(("Y", AMBER, t!("tv_view.b_windows")));
    } else if state.paired && !matches!(row, Row::Say | Row::Windows) {
        items.push(("Y", AMBER, t!("tv_view.b_search")));
    }
    items.push(back);
    items
}

impl TesterApp {
    /// The tab: turning it on, the TV, linking YouTube, and how it is used.
    pub(super) fn tv_view(&mut self, ui: &mut Ui, area: Rect) {
        let state = tv::state();
        let top_h = 144.0;
        let top = Rect::from_min_size(area.min, Vec2::new(area.width(), top_h));
        place(ui, top, |ui| {
            widgets::card(ui, top.size(), "", |ui| {
                ui.label(RichText::new(t!("tv_view.title")).font(theme::heavy(22.0)));
                ui.add_space(4.0);
                widgets::faint_text(ui, t!("tv_view.about"));
                ui.add_space(4.0);
                let mut on = state.on;
                if widgets::toggle(ui, &mut on, t!("tv_view.toggle")).changed() {
                    self.turn_tv(on);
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
        let tv_h = 210.0;
        let card = column(0.0, 0.0, tv_h);
        if state.on {
            place(ui, card, |ui| {
                widgets::card(ui, card.size(), t!("tv_view.your_tv"), |ui| {
                    tv_card(ui, &state);
                });
            });
            let card = column(0.0, tv_h + GUTTER, rest - tv_h - GUTTER);
            place(ui, card, |ui| {
                widgets::card(ui, card.size(), t!("tv_view.section_youtube"), |ui| {
                    self.youtube_card(ui, &state);
                });
            });
        }
        let i = if state.on { 1.0 } else { 0.0 };
        let card = column(i, 0.0, tv_h);
        place(ui, card, |ui| {
            widgets::card(ui, card.size(), t!("tv_view.how"), |ui| {
                for line in [
                    t!("tv_view.how_1"),
                    t!("tv_view.how_2"),
                    t!("tv_view.how_3"),
                    t!("tv_view.how_4"),
                ] {
                    ui.add_space(4.0);
                    ui.label(RichText::new(line).font(theme::regular(13.5)));
                }
            });
        });
        let (i, y) = if state.on {
            (1.0, tv_h + GUTTER)
        } else {
            (1.0, 0.0)
        };
        let card = column(i, y, if state.on { rest - tv_h - GUTTER } else { tv_h });
        place(ui, card, |ui| {
            widgets::card(ui, card.size(), t!("tv_view.limits"), |ui| {
                widgets::faint_text(ui, t!("tv_view.limits_text"));
            });
        });
    }

    fn turn_tv(&mut self, on: bool) {
        if self.demo.is_some() {
            return;
        }
        if let Ok(mut config) = self.controller.config.lock() {
            config.tv = on;
            config.save();
        }
        tv::set_on(on);
        tv::run(Command::Look { anew: false });
    }

    fn youtube_card(&mut self, ui: &mut Ui, state: &State) {
        if state.paired {
            widgets::pill(ui, GREEN, t!("tv_view.linked"));
            ui.add_space(8.0);
        }
        widgets::faint_text(ui, t!("tv_view.link_hint"));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut self.tv_code)
                .hint_text(t!("tv_view.code_field"))
                .font(theme::semibold(15.0))
                .desired_width(190.0)
                .margin(egui::Margin::symmetric(10, 8));
            let field = ui.add(field);
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let size = Vec2::new(110.0, 32.0);
            let button = widgets::primary_button(ui, t!("tv_view.link"), size, accent());
            let digits = self.tv_code.chars().filter(char::is_ascii_digit).count();
            if (button.clicked() || enter) && digits > 0 && state.tv.is_some() {
                tv::run(Command::Pair(std::mem::take(&mut self.tv_code)));
            }
        });
        if state.doing == Some(Doing::Pairing) || state.error == Some(tv::Error::Code) {
            told(ui);
        }
    }
}

/// How the last order goes.
fn told(ui: &mut Ui) {
    if let Some((text, color)) = note() {
        ui.add_space(8.0);
        ui.label(RichText::new(text).font(theme::semibold(13.0)).color(color));
    }
}

fn tv_card(ui: &mut Ui, state: &State) {
    if let Some(tv) = &state.tv {
        ui.label(RichText::new(&tv.name).font(theme::heavy(19.0)));
        ui.add_space(2.0);
        let volume = state.volume.map(|v| v.to_string());
        let volume = volume.map(|v| format!(" · {} {v}", t!("tv_view.volume")));
        let facts = format!("{}{}", tv.model, volume.unwrap_or_default());
        widgets::faint_text(ui, &facts);
    } else {
        ui.label(
            RichText::new(t!("tv_view.none_yet"))
                .font(theme::semibold(15.0))
                .color(MUTED),
        );
    }
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        let look = if state.tv.is_some() {
            t!("tv_view.look_again")
        } else {
            t!("tv_view.look")
        };
        if widgets::ghost_button(ui, look, Vec2::new(150.0, 32.0)).clicked() {
            tv::run(Command::Look { anew: true });
        }
        if !state.others.is_empty()
            && widgets::ghost_button(ui, t!("tv_view.use_other"), Vec2::new(120.0, 32.0)).clicked()
        {
            tv::run(Command::Other);
        }
    });
    if state.doing != Some(Doing::Pairing) && state.error != Some(tv::Error::Code) {
        told(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_time_as_a_player() {
        assert_eq!(clock(Duration::from_secs(245)), "4:05");
        assert_eq!(clock(Duration::from_secs(3723)), "1:02:03");
    }
}
