//! The Claude panel (double LB), floating over any app like the switcher: the open sessions and
//! what they ask, the past conversations, a new agent, and the text of a conversation. It only
//! draws; `panel` and `sessions` decide.

use std::sync::Arc;
use std::time::Instant;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Galley, Painter, Pos2, Rect, Shape, Stroke, StrokeKind,
    Vec2,
};

use super::chat_view::{Sheet, draw_lines, draw_viewer, paint, preview};
use super::switcher_view::{
    elide, focus, glide, legend, letter_column, overlay, panel_card, scroll_for,
};
use crate::console::{End, Part};
use crate::floating::{self, Dock, MARGIN, Spot};
use crate::history::Away;
use crate::page::Thing;
use crate::panel::{About, Chat, Day, Kind, Pick, Purpose, Screen, View, Written};
use crate::sessions::{Ask, Board, HOLD, Panel, Session, State, Wish};
use crate::shot::Shot;
use crate::status::{Checks, EFFORTS, Mode, effort_name};
use crate::talk::{Phase, Way};
use crate::ui::glyphs;
use crate::ui::symbols::symbol;
use crate::ui::theme::{
    self, AMBER, BLUE, BORDER, CYAN, FAINT, GREEN, MUTED, PANEL, PANEL_HI, RED, TEXT, WELL, accent,
};

const CARD: Vec2 = Vec2::new(680.0, 640.0);
/// A conversation needs more room: code and tables are wide.
const CHAT: Vec2 = Vec2::new(900.0, 800.0);
const PAD: f32 = 20.0;
const HEADER: f32 = 62.0;
const FOOTER: f32 = 56.0;
/// Row heights: with its second line, and on one line when there are many sessions.
const ROW: f32 = 60.0;
pub(super) const SLIM: f32 = 42.0;
const MANY: usize = 6;
/// Where a row's text starts, after its state mark.
pub(super) const INDENT: f32 = 44.0;
const GAP: f32 = 8.0;

/// Shows the panel while it is open (call every frame).
pub fn show(ctx: &egui::Context, open: Option<&(Screen, Board, Option<String>)>, dock: Dock) {
    let Some((panel, board, error)) = open else {
        super::pictures::forget();
        return;
    };
    if panel.hidden {
        return;
    }
    if let Some(selection) = &panel.zone {
        show_zone(ctx, selection, false);
        return;
    }
    if let Some(viewer) = panel.showing().and_then(|c| c.viewer.as_ref()) {
        whole_screen(ctx, |ui, _| {
            draw_viewer(ui, viewer, panel.note.as_deref());
        });
        return;
    }
    let monitor = super::switcher_view::main_screen(ctx);
    // Always as large as the largest card, which is drawn in the middle: a window that changes its
    // size flickers.
    let mut largest = CHAT.min(monitor - Vec2::new(80.0, 130.0));
    if dock != Dock::Center {
        // At a side it leaves room to use the page.
        largest.x = largest.x.min((monitor.x / 2.0).max(CARD.x));
    }
    let size = largest + Vec2::splat(MARGIN * 2.0);
    let position = dock.place(monitor, size);
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("claude-panel"),
        // It lets the clicks through to what is behind, but over the card or while it is written in.
        overlay(t!("panel_view.window_title"), position, size)
            .with_mouse_passthrough(!(panel.keyboard || crate::typing::hovers())),
        |ctx, _| {
            super::writing_view::keys(ctx, panel, board);
            if !panel.keyboard && ctx.input(|i| i.pointer.primary_clicked()) {
                crate::typing::push(crate::typing::Event::Start);
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
                .show(ctx, |ui| {
                    draw(ui, dock, panel, board, error.as_deref());
                    floating::end();
                });
        },
    );
}

/// The whole screen, dark except the part that will be the picture.
/// `alone`, outside the panel, it also offers the window and the whole screen.
pub fn show_zone(ctx: &egui::Context, selection: &crate::panel::Selection, alone: bool) {
    let (zone, cursor) = (selection.zone, selection.cursor);
    whole_screen(ctx, |ui, (origin, size)| {
        let part = Rect::from_min_size(
            Pos2::new(zone.x * size.x, zone.y * size.y) - origin,
            Vec2::new(zone.width * size.x, zone.height * size.y),
        );
        let cursor = Pos2::new(cursor.0 * size.x, cursor.1 * size.y) - origin;
        let all = ui.ctx().content_rect();
        draw_zone(ui.painter(), all, part, cursor, alone);
    });
}

/// A window over the whole screen. It draws with where the window is, and the screen's size.
fn whole_screen(ctx: &egui::Context, draw: impl Fn(&egui::Ui, (Vec2, Vec2))) {
    floating::clear();
    let (width, height) = crate::shot::screen();
    let size = Vec2::new(width as f32, height as f32);
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("claude-zone"),
        overlay(t!("panel_view.window_title"), Pos2::ZERO, size),
        |ui, _| {
            let ctx = &ui.ctx().clone();
            // macOS makes a new window fit between the menu bar and the Dock.
            if ctx.content_rect().size() != size {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(Pos2::ZERO));
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
                .show(ui, |ui| {
                    // Where the window really is: macOS may leave it under the menu bar.
                    let window = ctx.input(|i| i.viewport().inner_rect);
                    let origin = window.map_or(Vec2::ZERO, |r| r.min.to_vec2());
                    draw(ui, (origin, size));
                });
        },
    );
}

fn draw_zone(painter: &Painter, all: Rect, part: Rect, cursor: Pos2, alone: bool) {
    let shade = Color32::from_black_alpha(130);
    for dark in [
        Rect::from_min_max(all.min, Pos2::new(all.max.x, part.min.y)),
        Rect::from_min_max(Pos2::new(all.min.x, part.max.y), all.max),
        Rect::from_min_max(
            Pos2::new(all.min.x, part.min.y),
            Pos2::new(part.min.x, part.max.y),
        ),
        Rect::from_min_max(
            Pos2::new(part.max.x, part.min.y),
            Pos2::new(all.max.x, part.max.y),
        ),
    ] {
        painter.rect_filled(dark, CornerRadius::ZERO, shade);
    }
    painter.rect_stroke(
        part,
        CornerRadius::same(4),
        Stroke::new(2.0_f32, CYAN),
        StrokeKind::Outside,
    );
    // A cross with a dark edge, to see it over anything.
    for (width, color) in [
        (4.0_f32, Color32::from_black_alpha(160)),
        (2.0, Color32::WHITE),
    ] {
        for arm in [Vec2::new(13.0, 0.0), Vec2::new(0.0, 13.0)] {
            painter.line_segment([cursor - arm, cursor + arm], Stroke::new(width, color));
        }
    }
    // Away from the part, so it is never in the way.
    let y = if part.max.y > all.max.y - 150.0 {
        all.min.y + 60.0
    } else {
        all.max.y - 130.0
    };
    let bar = Rect::from_center_size(
        Pos2::new(all.center().x, y),
        Vec2::new(if alone { 960.0 } else { 700.0 }, FOOTER),
    );
    painter.rect(
        bar,
        CornerRadius::same(16),
        PANEL,
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    let mut items = vec![
        ("R", MUTED, t!("panel_view.zone_cursor")),
        ("RT", MUTED, t!("panel_view.zone_draw")),
        ("L", MUTED, t!("panel_view.zone_move")),
        ("A", GREEN, t!("panel_view.capture")),
    ];
    if alone {
        items.push(("Y", AMBER, t!("panel_view.capture_window")));
        items.push(("X", BLUE, t!("panel_view.capture_screen")));
        items.push(("B", RED, t!("panel_view.cancel")));
    } else {
        items.push(("B", RED, t!("panel_view.back")));
    }
    legend(painter, bar, &items);
}

fn draw(ui: &mut egui::Ui, dock: Dock, screen: &Screen, board: &Board, error: Option<&str>) {
    let room = ui.ctx().content_rect().shrink(MARGIN);
    let size = if screen.chat.is_some() { CHAT } else { CARD };
    let card = dock.card(room, size);
    let painter = panel_card(ui, card);
    let header = Rect::from_min_size(card.min, Vec2::new(card.width(), HEADER));
    let footer = Rect::from_min_max(Pos2::new(card.min.x, card.max.y - FOOTER), card.max);
    for y in [header.max.y, footer.min.y] {
        painter.line_segment(
            [
                Pos2::new(card.min.x + PAD, y),
                Pos2::new(card.max.x - PAD, y),
            ],
            Stroke::new(1.0_f32, BORDER),
        );
    }
    draw_header(&painter, header, screen, board);
    let mut list = Rect::from_min_max(
        Pos2::new(card.min.x + 12.0, header.max.y + 8.0),
        Pos2::new(card.max.x - 12.0, footer.min.y - 8.0),
    );
    let wide = card.width() - PAD * 2.0;
    let high = super::writing_view::height(ui, screen, board, wide);
    let mut floor = footer.min.y;
    if high > 0.0 {
        let place = Rect::from_min_size(
            Pos2::new(card.min.x + PAD, footer.min.y - high - 10.0),
            Vec2::new(wide, high),
        );
        super::writing_view::draw(ui, &painter, place, screen, board);
        floor = place.min.y - 2.0;
        list.max.y = floor - 6.0;
    }
    let menu = screen.menu.as_ref();
    let browser = menu.is_some_and(|m| m.view().asks_browser());
    let note = match error {
        Some(error) => Some((elide(error, 92), RED)),
        None if screen.note.is_some() => screen.note.as_ref().map(|n| (elide(n, 92), AMBER)),
        None if browser => Some((t!("panel_view.browser_hint").to_string(), AMBER)),
        None if screen.view == View::Tv => super::tv_view::note(),
        None if screen.looking => Some((t!("panel_view.looking").to_string(), CYAN)),
        None if menu.is_some() => None,
        None if screen.sending => Some((t!("panel_view.sending").to_string(), CYAN)),
        None => screen
            .starting
            .then(|| (t!("panel_view.starting").to_string(), CYAN)),
    };
    if let Some((text, color)) = note {
        list.max.y -= 26.0;
        painter.text(
            Pos2::new(card.min.x + PAD, floor - 16.0),
            Align2::LEFT_CENTER,
            text,
            theme::semibold(13.0),
            color,
        );
    }
    let clipped = painter.with_clip_rect(list);
    if let Some(chat) = &screen.chat {
        if chat.reader.is_none() && menu.is_none() {
            draw_status(&painter, list, screen, board.get(&chat.id));
            list.min.y += STATUS;
        }
        draw_chat(ui, &painter, list, screen, chat, board);
    } else if screen.talks() && screen.purpose().is_some() {
        let blocks = voice_blocks(&painter, screen, list.width() - 28.0);
        stack(
            &painter,
            &blocks,
            list.min + Vec2::splat(14.0),
            list.width() - 28.0,
            &screen.list,
        );
    } else if let Some(menu) = menu {
        draw_menu(&painter, list, &menu.view());
    } else if screen.sheet.is_some() {
        draw_sheet(ui, &painter, list, screen);
    } else {
        match screen.view {
            View::Open if screen.list.order.is_empty() => {
                let hint = t!("panel_view.empty_hint");
                empty(&painter, list, t!("panel_view.empty_title"), hint);
            }
            View::Open => rows(ui, &clipped, list, screen, board),
            View::History => draw_history(ui, &clipped, list, screen, board),
            View::New => draw_folders(ui, &clipped, list, screen),
            View::Browse => draw_browse(ui, &clipped, list, screen),
            View::Brain => super::brain_view::draw(ui, &clipped, list, &screen.agents),
            View::Tv => super::tv_view::draw(ui, &clipped, list, &screen.remote),
        }
    }
    legend(&painter, footer, &buttons(screen, board));
}

/// How high the line about the conversation is.
const STATUS: f32 = 24.0;

/// What this conversation may do, its model, how full its context is, and where its work is.
fn draw_status(painter: &Painter, list: Rect, screen: &Screen, session: Option<&Session>) {
    let mut parts: Vec<(String, Color32)> = Vec::new();
    if let Some(status) = screen.status() {
        if let Some(mode) = screen.mode().filter(|_| session.is_some()) {
            parts.push((mode.name().into(), TEXT));
        }
        if !status.model.is_empty() {
            parts.push((status.model_name(), MUTED));
        }
        if !status.effort.is_empty() {
            let level = effort_name(&status.effort);
            parts.push((t!("panel_view.effort_is", level = level), MUTED));
        }
        if let Some(percent) = status.percent() {
            let color = if percent >= 80 { AMBER } else { MUTED };
            parts.push((t!("panel_view.context_is", percent = percent), color));
        }
        if !status.branch.is_empty() {
            let branch = elide(&status.branch, 30);
            parts.push((t!("panel_view.branch_is", branch = branch), MUTED));
        }
    }
    if let Some(pull) = session.and_then(|s| s.pulls.first()) {
        let checks = screen.checks.iter().find(|(url, _)| *url == pull.url);
        let color = match checks.map(|(_, c)| c) {
            Some(Checks::Passed | Checks::Merged) => GREEN,
            Some(Checks::Failed) => RED,
            _ => MUTED,
        };
        parts.push((screen.pull(pull), color));
    }
    let y = list.min.y + STATUS / 2.0 - 3.0;
    let mut x = list.min.x + 14.0;
    for (i, (text, color)) in parts.into_iter().enumerate() {
        let font = theme::semibold(12.5);
        if i > 0 {
            let dot = Pos2::new(x, y);
            x = painter
                .text(dot, Align2::LEFT_CENTER, "·", font.clone(), FAINT)
                .max
                .x
                + 7.0;
        }
        let at = Pos2::new(x, y);
        x = painter
            .text(at, Align2::LEFT_CENTER, text, font, color)
            .max
            .x
            + 7.0;
    }
}

pub(super) fn empty(painter: &Painter, list: Rect, title: &str, hint: &str) {
    for (text, font, color, dy) in [
        (title, theme::heavy(17.0), TEXT, -14.0),
        (hint, theme::semibold(13.0), MUTED, 14.0),
    ] {
        let at = list.center() + Vec2::new(0.0, dy);
        painter.text(at, Align2::CENTER_CENTER, text, font, color);
    }
}

fn draw_header(painter: &Painter, header: Rect, screen: &Screen, board: &Board) {
    let left = Pos2::new(header.min.x + PAD, header.center().y);
    let right = Pos2::new(header.max.x - PAD, header.center().y);
    let title =
        |text: &str| painter.text(left, Align2::LEFT_CENTER, text, theme::heavy(19.0), TEXT);
    if let Some(chat) = &screen.chat {
        if let Some(about) = chat.reader.as_ref().and_then(|r| r.about.as_ref()) {
            let (name, fact, color) = match about {
                About::Steps => (t!("panel_view.steps_title"), None, MUTED),
                About::Changes => (t!("panel_view.changes_title"), None, MUTED),
                About::Run(run) => {
                    let (fact, color) = match run.end() {
                        End::Running => (t!("panel_view.run_running").into(), CYAN),
                        End::Passed => (t!("panel_view.run_passed").into(), GREEN),
                        End::Failed(code) => (t!("panel_view.run_failed", code = code), RED),
                        End::Stopped => (t!("panel_view.run_stopped").into(), MUTED),
                    };
                    (t!("panel_view.run_title"), Some(fact), color)
                }
            };
            title(name);
            let session = board.get(&chat.id);
            let folder = session.map(|s| s.folder.clone()).unwrap_or_default();
            painter.text(
                right,
                Align2::RIGHT_CENTER,
                fact.unwrap_or(folder),
                theme::semibold(13.0),
                color,
            );
            return;
        }
        if let Some(file) = chat.reader.as_ref().and_then(|r| r.file.as_ref()) {
            let agent = chat.reader.as_ref().and_then(|r| r.agent.as_ref());
            let name = agent
                .cloned()
                .unwrap_or_else(|| crate::agents::file_name(file));
            let name = title(&elide(&name, 44));
            let folder = match agent {
                Some(_) => t!("panel_view.subagent").into(),
                None => file.parent().unwrap_or(file).to_string_lossy(),
            };
            let room = ((right.x - name.max.x - 24.0) / 7.2).max(0.0) as usize;
            let font = theme::semibold(12.5);
            painter.text(
                right,
                Align2::RIGHT_CENTER,
                elide(&folder, room),
                font,
                FAINT,
            );
            return;
        }
        let session = board.get(&chat.id);
        let (name, folder) = match (&chat.past, session) {
            (Some(past), _) => (past.title.clone(), crate::agents::file_name(&past.folder)),
            (None, Some(s)) => (s.title(), s.folder.clone()),
            (None, None) => Default::default(),
        };
        let state = session.map(|s| state_name(s.state()));
        let space = screen.spaces.of(&chat.id, &chat.config);
        let edge = space_tag(painter, right, screen, space, state);
        let name = title(&elide(&name, 36));
        let room = ((edge - name.max.x - 24.0) / 7.2).max(0.0) as usize;
        if room > 6 {
            painter.text(
                Pos2::new(name.max.x + 10.0, left.y),
                Align2::LEFT_CENTER,
                elide(&folder, room),
                theme::semibold(12.5),
                FAINT,
            );
        }
        return;
    }
    let hint = match screen.view {
        View::New => Some((t!("panel_view.new_title"), t!("panel_view.new_hint"))),
        View::Browse => Some((t!("panel_view.browse_title"), t!("panel_view.browse_hint"))),
        View::Open | View::Brain | View::History | View::Tv => None,
    };
    if let Some((text, hint)) = hint {
        title(text);
        painter.text(
            right,
            Align2::RIGHT_CENTER,
            hint,
            theme::semibold(13.0),
            MUTED,
        );
        return;
    }
    // LT, the trigger at the left, goes to the left: from Open to the brain, History, and the TV
    // when it is on.
    let mut tabs = vec![(t!("panel_view.tab_open"), View::Open)];
    if screen.brain {
        tabs.push((t!("panel_view.tab_brain"), View::Brain));
    }
    tabs.push((t!("panel_view.tab_history"), View::History));
    if screen.tv {
        tabs.push((t!("panel_view.tab_tv"), View::Tv));
    }
    tabs.reverse();
    let mut x = left.x - 6.0;
    for (i, (text, view)) in tabs.into_iter().enumerate() {
        let on = screen.view == view;
        let first = i == 0;
        let color = if on { TEXT } else { MUTED };
        let galley = painter.layout_no_wrap(text.to_string(), theme::semibold(15.5), color);
        let trigger = crate::pads::spell("LT");
        let name = painter.layout_no_wrap(trigger, theme::heavy(10.5), MUTED);
        let cap = (name.size().x + 11.0).max(26.0);
        let width = galley.size().x + if first { cap + 28.0 } else { 20.0 };
        let tab = Rect::from_min_size(Pos2::new(x, left.y - 18.0), Vec2::new(width, 36.0));
        floating::spot(painter, tab, Spot::Tab(view));
        if on {
            painter.rect_filled(tab, CornerRadius::same(10), PANEL_HI);
        }
        let badge = Pos2::new(tab.min.x + 9.0 + cap / 2.0, left.y);
        let badge = Rect::from_center_size(badge, Vec2::new(cap, 18.0));
        if first {
            painter.rect_filled(badge, CornerRadius::same(9), BORDER);
            painter.galley(badge.center() - name.size() / 2.0, name, MUTED);
        }
        let start = if first {
            badge.max.x + 6.0
        } else {
            tab.min.x + 10.0
        };
        painter.galley(
            Pos2::new(start, left.y - galley.size().y / 2.0),
            galley,
            color,
        );
        x = tab.max.x + 4.0;
    }
    if screen.view == View::Brain {
        super::brain_view::header(painter, right);
    } else if screen.view == View::Tv {
        super::tv_view::header(painter, right);
    } else if screen.many_spaces() {
        filters(painter, x + 12.0, right, screen, board);
    } else if screen.view == View::Open {
        let waiting = match board.waiting() {
            0 => t!("panel_view.nothing_waiting").to_string(),
            n => crate::i18n::plural("panel_view.waiting", n),
        };
        painter.text(
            right,
            Align2::RIGHT_CENTER,
            waiting,
            theme::semibold(13.0),
            MUTED,
        );
    }
}

/// The spaces, «all» first, each with how many of its sessions wait for you. When they do not fit
/// after `left`, only the chosen one, between arrows. The last one opens their list.
fn filters(painter: &Painter, left: f32, right: Pos2, screen: &Screen, board: &Board) {
    let list = &screen.spaces;
    let mut waiting = vec![0; list.list.len()];
    for s in &board.sessions {
        if s.state() == State::Waiting
            && let Some(at) = list.of(&s.id, &s.config)
        {
            waiting[at] += 1;
        }
    }
    let chip = |which: Option<usize>| {
        let on = screen.filter == which;
        let name = which.map_or_else(
            || t!("panel_view.all_accounts").to_string(),
            |i| elide(&list.list[i].name, 14),
        );
        let color = if on { TEXT } else { MUTED };
        let galley = painter.layout_no_wrap(name, theme::semibold(13.0), color);
        let count = which.map_or(0, |i| waiting[i]);
        let badge = if count > 0 { 22.0 } else { 0.0 };
        let width = galley.size().x + 20.0 + badge;
        (which, galley, color, count, width)
    };
    let mut chips = vec![chip(None)];
    chips.extend((0..list.list.len()).map(|i| chip(Some(i))));
    let edge = right.x - 30.0;
    let all: f32 = chips.iter().map(|c| c.4 + 2.0).sum();
    let fits = edge - all >= left;
    let manage = Rect::from_center_size(Pos2::new(right.x - 12.0, right.y), Vec2::splat(26.0));
    floating::spot(painter, manage, Spot::Spaces);
    if !symbol(painter, "square.grid.2x2", manage.center(), 13.0, MUTED) {
        for (x, y) in [(-3.5, -3.5), (3.5, -3.5), (-3.5, 3.5), (3.5, 3.5)] {
            let dot = Rect::from_center_size(manage.center() + Vec2::new(x, y), Vec2::splat(5.0));
            painter.rect_filled(dot, CornerRadius::same(1), MUTED);
        }
    }
    let mut x = edge;
    if !fits {
        let last = list.list.len();
        let now = screen.filter.map_or(0, |i| i + 1);
        chips.retain(|c| c.0 == screen.filter);
        let next = Rect::from_min_size(Pos2::new(x - 18.0, right.y - 14.0), Vec2::new(18.0, 28.0));
        let before = next.translate(Vec2::new(-22.0 - chips[0].4, 0.0));
        for (place, name, to) in [(next, "›", now + 1), (before, "‹", now.wrapping_sub(1))] {
            if to <= last {
                floating::spot(painter, place, Spot::Account(to));
                let font = theme::semibold(15.0);
                painter.text(place.center(), Align2::CENTER_CENTER, name, font, MUTED);
            }
        }
        x = next.min.x - 2.0;
    }
    for (which, galley, color, count, width) in chips.into_iter().rev() {
        let chip =
            Rect::from_min_size(Pos2::new(x - width, right.y - 14.0), Vec2::new(width, 28.0));
        let at = which.map_or(0, |i| i + 1);
        floating::spot(painter, chip, Spot::Account(at));
        if screen.filter == which {
            painter.rect(
                chip,
                CornerRadius::same(9),
                PANEL_HI,
                Stroke::new(1.0_f32, BORDER),
                StrokeKind::Inside,
            );
        }
        painter.galley(
            Pos2::new(chip.min.x + 10.0, right.y - galley.size().y / 2.0),
            galley,
            color,
        );
        if count > 0 {
            let at = Pos2::new(chip.max.x - 15.0, right.y);
            painter.circle_filled(at, 8.0, RED);
            let ink = Color32::from_rgb(12, 14, 18);
            painter.text(at, Align2::CENTER_CENTER, count, theme::heavy(11.0), ink);
        }
        x = chip.min.x - 2.0;
    }
}

/// The space's mark and name (when there are several) and a fact, ending at `right`. Returns
/// where it starts.
fn space_tag(
    painter: &Painter,
    right: Pos2,
    screen: &Screen,
    space: Option<usize>,
    fact: Option<&str>,
) -> f32 {
    let space = space.filter(|_| screen.many_spaces());
    let space = space.and_then(|at| screen.spaces.list.get(at));
    let name = space.map(|s| s.name.as_str());
    let text: Vec<&str> = name.into_iter().chain(fact).collect();
    let text = painter.text(
        right,
        Align2::RIGHT_CENTER,
        text.join(" · "),
        theme::semibold(12.5),
        MUTED,
    );
    let Some(space) = space else {
        return text.min.x;
    };
    let center = Pos2::new(text.min.x - 13.0, right.y);
    space_mark(painter, center, &space.icon);
    center.x - 7.0
}

/// A space's mark. Without the system's symbols, a briefcase, a house or a card.
fn space_mark(painter: &Painter, center: Pos2, name: &str) {
    if symbol(painter, name, center, 12.0, MUTED) {
        return;
    }
    let line = Stroke::new(1.4_f32, MUTED);
    let at = |x: f32, y: f32| center + Vec2::new(x, y);
    if name == "briefcase" {
        let body = Rect::from_min_max(at(-6.0, -2.5), at(6.0, 5.0));
        painter.rect_stroke(body, CornerRadius::same(2), line, StrokeKind::Middle);
        let handle = [at(-2.5, -2.5), at(-2.5, -5.0), at(2.5, -5.0), at(2.5, -2.5)];
        painter.add(Shape::line(handle.to_vec(), line));
    } else if name == "house" {
        let house = [
            at(-6.0, -0.5),
            at(0.0, -5.5),
            at(6.0, -0.5),
            at(4.2, -0.5),
            at(4.2, 5.0),
            at(-4.2, 5.0),
            at(-4.2, -0.5),
        ];
        painter.add(Shape::closed_line(house.to_vec(), line));
    } else {
        let card = Rect::from_center_size(center, Vec2::new(12.0, 9.0));
        painter.rect_stroke(card, CornerRadius::same(2), line, StrokeKind::Middle);
    }
}

fn state_name(state: State) -> &'static str {
    match state {
        State::Waiting => t!("panel_view.state_waiting"),
        State::Done => t!("panel_view.state_done"),
        State::Working => t!("panel_view.state_working"),
        State::Idle => t!("panel_view.state_idle"),
    }
}

/// Lays rows out with the selected one in view, its mark behind, and calls `paint` for each with
/// where it goes.
#[allow(clippy::too_many_arguments)]
pub(super) fn scrolled(
    ui: &egui::Ui,
    painter: &Painter,
    list: Rect,
    id: &str,
    heights: &[(f32, f32)],
    selected: usize,
    closing: bool,
    mut paint: impl FnMut(usize, Rect),
) {
    // Each row: the space above it (a section's title) and its own height.
    let tops: Vec<f32> = heights
        .iter()
        .scan(0.0, |y, (above, height)| {
            let top = *y + above;
            *y = top + height;
            Some(top)
        })
        .collect();
    let total = heights.iter().map(|(a, h)| a + h).sum();
    let (Some(top), Some((_, open))) = (tops.get(selected), heights.get(selected)) else {
        return;
    };
    let wanted = scroll_for(*top, *open, list.height(), total);
    let scroll = glide(ui, &format!("{id}-scroll"), wanted);
    let mark = glide(ui, &format!("{id}-focus"), *top);
    let row = |top: f32, height: f32| {
        Rect::from_min_size(
            Pos2::new(list.min.x, list.min.y + top - scroll),
            Vec2::new(list.width(), height),
        )
    };
    focus(painter, row(mark, *open), closing);
    for (i, (top, (above, height))) in tops.iter().zip(heights).enumerate() {
        let rect = row(*top, *height);
        if rect.max.y > list.min.y && rect.min.y - above < list.max.y {
            floating::spot(&painter.with_clip_rect(list), rect, Spot::Row(i));
            paint(i, rect);
        }
    }
}

fn quoted(words: &str) -> String {
    t!("panel_view.quoted", words = elide(words, 50))
}

fn draw_history(ui: &egui::Ui, painter: &Painter, list: Rect, screen: &Screen, board: &Board) {
    let past = screen.shown_past(board);
    if past.is_empty() {
        let title = match screen.past {
            _ if let Some(found) = &screen.found => match found.list {
                None => t!("panel_view.searching"),
                Some(_) => t!("panel_view.not_found"),
            },
            None => t!("panel_view.loading"),
            Some(_) if screen.away(board) > 0 => t!("panel_view.all_hidden"),
            Some(_) => t!("panel_view.no_history"),
        };
        let words = screen.found.as_ref().map(|f| quoted(&f.words));
        empty(painter, list, title, &words.unwrap_or_default());
        return;
    }
    let width = list.width() - 28.0;
    let small = |text: String, lines: usize| {
        let mut job = egui::text::LayoutJob::simple(text, theme::semibold(13.0), MUTED, width);
        job.wrap.max_rows = lines;
        painter.layout_job(job)
    };
    let selected = screen.past_selected;
    let open = past.get(selected).map(|p| {
        let you = (!p.you.is_empty()).then(|| t!("panel_view.you_said", text = elide(&p.you, 200)));
        let you = you.map(|text| Block::Text(small(text.replace('\n', " "), 1), TEXT));
        let text: String = p.claude.chars().take(1500).collect();
        let claude = (!text.is_empty()).then(|| Block::Said(preview(painter, &text, width)));
        [you, claude].into_iter().flatten().collect::<Vec<_>>()
    });
    let open = open.unwrap_or_default();
    let new_day = |i: usize| i == 0 || Day::of(past[i].at) != Day::of(past[i - 1].at);
    let heights: Vec<(f32, f32)> = (0..past.len())
        .map(|i| {
            let above = if new_day(i) { 28.0 } else { 0.0 };
            let text: f32 = open.iter().map(|b| b.height() + 8.0).sum();
            (
                above,
                if i == selected {
                    SLIM + text + 6.0
                } else {
                    ROW
                },
            )
        })
        .collect();
    let hidden = if screen.with_away || screen.found.is_some() {
        0
    } else {
        screen.away(board)
    };
    let now = crate::sessions::unix_ms();
    scrolled(
        ui,
        painter,
        list,
        "history",
        &heights,
        selected,
        false,
        |i, row| {
            let p = past[i];
            if new_day(i) {
                let day = match Day::of(p.at) {
                    Day::Today => t!("panel_view.today"),
                    Day::Yesterday => t!("panel_view.yesterday"),
                    Day::Week => t!("panel_view.this_week"),
                    Day::Before => t!("panel_view.before"),
                };
                painter.text(
                    Pos2::new(row.min.x + 14.0, row.min.y - 11.0),
                    Align2::LEFT_CENTER,
                    day,
                    theme::semibold(12.5),
                    FAINT,
                );
                let found = screen.found.as_ref().map(|f| quoted(&f.words));
                let hides = (hidden > 0).then(|| crate::i18n::plural("panel_view.hidden", hidden));
                if let Some(text) = found.or(hides).filter(|_| i == 0) {
                    painter.text(
                        Pos2::new(row.max.x - 14.0, row.min.y - 11.0),
                        Align2::RIGHT_CENTER,
                        text,
                        theme::semibold(12.5),
                        FAINT,
                    );
                }
            }
            let title = elide(&p.title, 42);
            let folder = crate::agents::file_name(&p.folder);
            let since = ago(now.saturating_sub(p.at));
            let since = match p.away {
                None => since,
                Some(Away::Archived) => format!("{} · {since}", t!("panel_view.archived")),
                Some(Away::Removed) => format!("{} · {since}", t!("panel_view.removed")),
            };
            let mut painter = painter.clone();
            if p.away.is_some() && i != selected {
                painter.multiply_opacity(0.6);
            }
            let painter = &painter;
            let space = screen.space_of(p);
            title_row(painter, row, 14.0, screen, &title, &folder, space, &since);
            let mut at = Pos2::new(row.min.x + 14.0, row.min.y + 36.0);
            if i == selected {
                for block in &open {
                    block.paint(painter, at, width, &screen.list);
                    at.y += block.height() + 8.0;
                }
            } else {
                let last = elide(&one_line(&p.claude), 200);
                painter.galley(at - Vec2::new(0.0, 2.0), small(last, 1), MUTED);
            }
        },
    );
}

/// A row's first line: a title, its folder beside, and its account and a fact at the right.
#[allow(clippy::too_many_arguments)]
fn title_row(
    painter: &Painter,
    row: Rect,
    indent: f32,
    screen: &Screen,
    title: &str,
    beside: &str,
    space: Option<usize>,
    fact: &str,
) {
    let y = row.min.y + 21.0;
    let name = painter.text(
        Pos2::new(row.min.x + indent, y),
        Align2::LEFT_CENTER,
        title,
        theme::semibold(15.5),
        TEXT,
    );
    let right = Pos2::new(row.max.x - 14.0, y);
    let edge = space_tag(painter, right, screen, space, Some(fact));
    let room = ((edge - name.max.x - 24.0) / 7.2).max(0.0) as usize;
    if room > 6 {
        painter.text(
            Pos2::new(name.max.x + 10.0, y),
            Align2::LEFT_CENTER,
            elide(beside, room),
            theme::semibold(12.5),
            FAINT,
        );
    }
}

pub(super) fn folder_mark(painter: &Painter, center: Pos2) {
    let shape = [
        (-8.0, 6.0),
        (-8.0, -6.0),
        (-2.5, -6.0),
        (-0.5, -3.5),
        (8.0, -3.5),
        (8.0, 6.0),
    ];
    let shape = shape.map(|(x, y)| center + Vec2::new(x, y));
    painter.add(Shape::closed_line(
        shape.to_vec(),
        Stroke::new(1.5_f32, MUTED),
    ));
}

/// Text blocks one under the other.
fn stack(painter: &Painter, blocks: &[Block], mut at: Pos2, width: f32, panel: &Panel) {
    for block in blocks {
        block.paint(painter, at, width, panel);
        at.y += block.height() + GAP;
    }
}

fn stack_height(blocks: &[Block]) -> f32 {
    blocks.iter().map(|b| b.height() + GAP).sum()
}

fn draw_folders(ui: &egui::Ui, painter: &Painter, list: Rect, screen: &Screen) {
    if screen.past.is_none() {
        empty(painter, list, t!("panel_view.loading"), "");
        return;
    }
    let width = list.width() - INDENT - 14.0;
    let at = screen.folder;
    let text = |text: String, color| {
        let galley = painter.layout(text, theme::semibold(13.5), color, width);
        Block::Text(galley, color)
    };
    let closing = screen.sure.is_some();
    let folder = screen.folders.get(at);
    let open: Vec<Block> = match folder {
        Some(_) if screen.talks() => {
            let mut blocks = vec![text(t!("panel_view.what_to_do").into(), TEXT)];
            blocks.extend(voice_blocks(painter, screen, width));
            blocks
        }
        Some(_) if closing => vec![text(t!("panel_view.remove_folder").into(), TEXT)],
        Some(folder) => {
            let note = if folder.fresh {
                t!("panel_view.fresh_folder").to_string()
            } else {
                elide(&folder.path.to_string_lossy(), 78)
            };
            vec![text(note, MUTED)]
        }
        None => vec![text(t!("panel_view.add_hint").into(), MUTED)],
    };
    let chips = folder.is_some() && !screen.talks() && !closing && screen.many_spaces();
    let extra = stack_height(&open) + if chips { 44.0 } else { 0.0 };
    let heights: Vec<(f32, f32)> = (0..=screen.folders.len())
        .map(|i| (0.0, if i == at { SLIM + extra + 6.0 } else { SLIM }))
        .collect();
    scrolled(
        ui,
        painter,
        list,
        "folders",
        &heights,
        at,
        closing,
        |i, row| {
            let mark = Pos2::new(row.min.x + 24.0, row.min.y + 21.0);
            if let Some(folder) = screen.folders.get(i) {
                folder_mark(painter, mark);
                let name = elide(&crate::agents::file_name(&folder.path), 50);
                painter.text(
                    Pos2::new(row.min.x + INDENT, mark.y),
                    Align2::LEFT_CENTER,
                    name,
                    theme::semibold(15.5),
                    TEXT,
                );
                let right = Pos2::new(row.max.x - 14.0, mark.y);
                space_tag(painter, right, screen, Some(folder.space), None);
            } else {
                let line = Stroke::new(1.8_f32, MUTED);
                painter.line_segment([mark - Vec2::X * 6.0, mark + Vec2::X * 6.0], line);
                painter.line_segment([mark - Vec2::Y * 6.0, mark + Vec2::Y * 6.0], line);
                painter.text(
                    Pos2::new(row.min.x + INDENT, mark.y),
                    Align2::LEFT_CENTER,
                    t!("panel_view.add_folder"),
                    theme::semibold(15.5),
                    if i == at { TEXT } else { MUTED },
                );
            }
            if i != at {
                return;
            }
            let mut y = row.min.y + SLIM;
            if chips {
                let mut x = row.min.x + INDENT;
                for (which, space) in screen.spaces.list.iter().enumerate() {
                    let on = folder.is_some_and(|f| f.space == which);
                    let color = if on { Color32::WHITE } else { TEXT };
                    let name = elide(&space.name, 24);
                    let galley = painter.layout_no_wrap(name, theme::semibold(13.5), color);
                    let size = Vec2::new(galley.size().x + 28.0, 34.0);
                    let chip = Rect::from_min_size(Pos2::new(x, y), size);
                    painter.rect(
                        chip,
                        CornerRadius::same(9),
                        if on { accent() } else { WELL },
                        Stroke::new(1.0_f32, BORDER),
                        StrokeKind::Inside,
                    );
                    painter.galley(chip.center() - galley.size() / 2.0, galley, color);
                    x = chip.max.x + 6.0;
                }
                y += 44.0;
            }
            let start = Pos2::new(row.min.x + INDENT, y);
            stack(painter, &open, start, width, &screen.list);
        },
    );
}

fn draw_browse(ui: &egui::Ui, painter: &Painter, list: Rect, screen: &Screen) {
    let browse = &screen.browse;
    let home = crate::folders::home();
    let path = match browse.path.strip_prefix(&home) {
        Ok(inside) => std::path::Path::new(t!("panel_view.home")).join(inside),
        Err(_) => browse.path.clone(),
    };
    let steps: Vec<_> = path.iter().map(|s| s.to_string_lossy()).collect();
    painter.text(
        Pos2::new(list.min.x + 12.0, list.min.y + 14.0),
        Align2::LEFT_CENTER,
        elide(&steps.join(" › "), 86),
        theme::semibold(13.0),
        MUTED,
    );
    let list = Rect::from_min_max(Pos2::new(list.min.x, list.min.y + 30.0), list.max);
    let painter = &painter.with_clip_rect(list);
    let names = browse.names.as_deref().unwrap_or_default();
    if names.is_empty() {
        let title = match browse.names {
            None => t!("panel_view.loading"),
            Some(_) => t!("panel_view.no_folders"),
        };
        empty(painter, list, title, "");
        return;
    }
    let heights = vec![(0.0, SLIM); names.len()];
    scrolled(
        ui,
        painter,
        list,
        "browse",
        &heights,
        browse.selected,
        false,
        |i, row| {
            let center = row.min.y + SLIM / 2.0;
            folder_mark(painter, Pos2::new(row.min.x + 24.0, center));
            painter.text(
                Pos2::new(row.min.x + INDENT, center),
                Align2::LEFT_CENTER,
                elide(&names[i], 56),
                theme::semibold(15.0),
                TEXT,
            );
            let fact = if screen.is_listed(&names[i]) {
                t!("panel_view.listed")
            } else {
                "›"
            };
            painter.text(
                Pos2::new(row.max.x - 14.0, center),
                Align2::RIGHT_CENTER,
                fact,
                theme::semibold(12.5),
                MUTED,
            );
        },
    );
}

/// The conversation, its end at the bottom, over what it asks or what you are saying.
fn draw_chat(
    ui: &egui::Ui,
    painter: &Painter,
    list: Rect,
    screen: &Screen,
    chat: &Chat,
    board: &Board,
) {
    let session = board.get(&chat.id).filter(|_| chat.past.is_none());
    let width = list.width() - 28.0;
    let state = session.map(Session::state);
    if let Some(file) = &chat.reader {
        let steps = file.page.as_ref().is_some_and(|p| p.now.is_some());
        let runs = file.run().is_some_and(|r| r.end() == End::Running);
        draw_lines(
            ui,
            painter,
            list,
            file,
            (file.agent.is_some() && steps) || runs,
        );
        return;
    }
    if let Some(menu) = &screen.menu {
        draw_menu(painter, list, &menu.view());
        return;
    }
    if screen.sheet.is_some() {
        let height = sheet_height(screen).min(list.height() * 0.72);
        let under = Rect::from_min_max(Pos2::new(list.min.x, list.max.y - height), list.max);
        draw_sheet(ui, painter, under, screen);
        let view = Rect::from_min_max(list.min, Pos2::new(list.max.x, under.min.y - 6.0));
        draw_lines(ui, painter, view, chat, state == Some(State::Working));
        return;
    }
    // What needs an answer, or the voice, stays under the conversation.
    let mut below = if screen.talks() {
        voice_blocks(painter, screen, width)
    } else if let Some(s) = session.filter(|s| s.state() == State::Waiting) {
        body(painter, s, &screen.list, width)
    } else {
        Vec::new()
    };
    if let Some(shot) = screen
        .shot
        .clone()
        .filter(|_| state != Some(State::Waiting))
    {
        let hint = t!("panel_view.shot_hint").to_string();
        let hint = painter.layout(hint, theme::semibold(13.5), MUTED, width - SHOT.x - 14.0);
        below.insert(0, Block::Picture(texture(ui.ctx(), &shot), hint));
    }
    let prompt = below.is_empty();
    // The box says it already.
    if prompt && (screen.writes() || screen.adds().is_some()) {
        draw_lines(ui, painter, list, chat, state == Some(State::Working));
        return;
    }
    if prompt {
        let hint = if chat.past.is_some() {
            t!("panel_view.continue_hint")
        } else {
            t!("panel_view.reply_hint")
        };
        let galley = painter.layout(hint.into(), theme::semibold(14.0), MUTED, width);
        below.push(Block::Text(galley, MUTED));
    }
    let height = stack_height(&below) + 14.0;
    let under = Rect::from_min_max(Pos2::new(list.min.x, list.max.y - height), list.max);
    painter.line_segment(
        [
            Pos2::new(list.min.x + 8.0, under.min.y),
            Pos2::new(list.max.x - 8.0, under.min.y),
        ],
        Stroke::new(1.0_f32, BORDER),
    );
    let mut start = under.min + Vec2::new(14.0, 14.0);
    if prompt {
        let center = Pos2::new(start.x, start.y + 8.5);
        glyphs::token(painter, center, "Y", AMBER);
        start.x += glyphs::width(painter, "Y") + 7.0;
        let mut help = help(chat);
        // With long names of buttons, what is left out is what matters least: the first.
        let words = match &below[0] {
            Block::Text(galley, _) => galley.size().x,
            _ => 0.0,
        };
        let room = list.max.x - 14.0 - start.x - words - 24.0;
        let wide = |text: &str| {
            let font = theme::semibold(13.0);
            painter.layout_no_wrap(text.into(), font, MUTED).size().x
        };
        while wide(&help) > room
            && let Some((_, rest)) = help.split_once(" · ")
        {
            help = rest.into();
        }
        if !help.is_empty() {
            let right = Pos2::new(list.max.x - 14.0, center.y);
            painter.text(
                right,
                Align2::RIGHT_CENTER,
                help,
                theme::semibold(13.0),
                MUTED,
            );
        }
    }
    stack(painter, &below, start, width, &screen.list);

    let view = Rect::from_min_max(list.min, Pos2::new(list.max.x, under.min.y - 6.0));
    draw_lines(ui, painter, view, chat, state == Some(State::Working));
}

/// What the arrows and LT do in this conversation. With a link in focus, where it really leads:
/// its text may say something else.
fn help(chat: &Chat) -> String {
    match chat.thing() {
        Some(Thing::Link(to)) => format!("{} · {}", elide(to, 62), t!("panel_view.copy_this")),
        Some(Thing::File(file)) => {
            let file = file.to_string_lossy();
            format!("{} · {}", elide(&file, 62), t!("panel_view.copy_this"))
        }
        Some(Thing::Picture(_)) => t!("panel_view.copy_this").into(),
        Some(Thing::Code(_) | Thing::Steps(_)) => String::new(),
        Some(Thing::Agent(_)) => t!("panel_view.copy_answer").into(),
        None => {
            let any = chat.page.as_ref().is_some_and(|p| !p.things.is_empty());
            let parts = [
                any.then(|| t!("panel_view.choose_things")),
                chat.past.is_none().then(|| t!("panel_view.copy_paste")),
                chat.past.is_none().then(|| t!("panel_view.more")),
            ];
            parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
        }
    }
}

/// A row of a list over the conversation.
struct Row {
    /// The title of the section it starts.
    section: Option<&'static str>,
    title: String,
    note: String,
    /// Written as Claude's commands are.
    code: bool,
    /// Its mark, at the left.
    icon: Option<String>,
    /// What it does needs its two lines, in focus.
    warns: bool,
}

const SECTION: f32 = 28.0;
const SHEET_TITLE: f32 = 38.0;

fn sheet_title(screen: &Screen, kind: Kind) -> &str {
    match kind {
        Kind::Commands => t!("panel_view.sheet_commands"),
        Kind::Models => t!("panel_view.sheet_models"),
        Kind::Shots => t!("panel_view.sheet_shots"),
        Kind::Messages => t!("panel_view.sheet_messages"),
        Kind::Ways => t!("panel_view.sheet_ways"),
        Kind::Options => t!("panel_view.sheet_options"),
        Kind::Modes => t!("panel_view.option_mode"),
        Kind::Efforts => t!("panel_view.option_effort"),
        Kind::Console => t!("panel_view.option_console"),
        Kind::Scheduled => t!("panel_view.option_scheduled"),
        Kind::Space => screen.space().map_or("", |s| s.name.as_str()),
        Kind::Spaces => t!("spaces.title"),
        Kind::Accounts => t!("spaces.which_account"),
        Kind::Move => t!("spaces.move_to"),
    }
}

/// A row of the list of what can be done with a conversation, and how that is now.
fn option_row(screen: &Screen, pick: Pick) -> (String, String) {
    let status = screen.status();
    let session = screen.session.as_ref();
    let folder = session.map(|s| s.folder.clone()).unwrap_or_default();
    let (title, note) = match pick {
        Pick::Mode => {
            let mode = screen.mode().map_or(t!("panel_view.unknown"), Mode::name);
            (t!("panel_view.option_mode"), mode.to_string())
        }
        Pick::Model => {
            let model = status.map(crate::status::Status::model_name);
            (t!("panel_view.option_model"), model.unwrap_or_default())
        }
        Pick::Effort => {
            let effort = status.map(|s| effort_name(&s.effort).to_string());
            (t!("panel_view.option_effort"), effort.unwrap_or_default())
        }
        Pick::Compact => {
            let full = status.and_then(|s| Some((s.percent()?, s.used, s.room)));
            let note = full.map(|(percent, used, room)| {
                let (used, room) = (used / 1000, room / 1000);
                t!(
                    "panel_view.context_note",
                    percent = percent,
                    used = used,
                    room = room
                )
            });
            (t!("panel_view.option_compact"), note.unwrap_or_default())
        }
        Pick::Changes => {
            let branch = status.map(|s| s.branch.clone()).filter(|b| !b.is_empty());
            (t!("panel_view.option_changes"), branch.unwrap_or(folder))
        }
        Pick::Console => (t!("panel_view.option_console"), folder),
        Pick::Pull(at) => {
            let pull = session.and_then(|s| s.pulls.get(at));
            let title = pull.map(|p| t!("panel_view.option_pull", number = p.number));
            let checks = pull.and_then(|p| screen.checks.iter().find(|(u, _)| *u == p.url));
            let note = checks.map_or(t!("panel_view.pull_note"), |(_, c)| c.name());
            return (title.unwrap_or_default(), note.into());
        }
        Pick::Aside => (
            t!("panel_view.option_aside"),
            t!("panel_view.aside_note").into(),
        ),
        Pick::Fork => (
            t!("panel_view.option_fork"),
            t!("panel_view.fork_note").into(),
        ),
        Pick::Rename => {
            let name = session.map(Session::title).unwrap_or_default();
            (t!("panel_view.option_rename"), elide(&name, 70))
        }
        Pick::Pin if session.is_some_and(|s| s.pinned) => (
            t!("panel_view.option_unpin"),
            t!("panel_view.unpin_note").into(),
        ),
        Pick::Pin => (
            t!("panel_view.option_pin"),
            t!("panel_view.pin_note").into(),
        ),
        Pick::Listen => (
            t!("panel_view.option_listen"),
            t!("panel_view.listen_note").into(),
        ),
        Pick::Move => {
            let at = session.and_then(|s| screen.spaces.of(&s.id, &s.config));
            let name = at.map(|at| screen.spaces.list[at].name.clone());
            (t!("spaces.option_move"), name.unwrap_or_default())
        }
        Pick::Scheduled => {
            let note = t!("panel_view.scheduled_note").to_string();
            (t!("panel_view.option_scheduled"), note)
        }
    };
    (title.into(), note)
}

fn sheet_rows(screen: &Screen) -> Vec<Row> {
    let row = |title: &str, note: &str| Row {
        section: None,
        title: title.into(),
        note: note.into(),
        code: false,
        icon: None,
        warns: false,
    };
    let Some(sheet) = screen.sheet else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    match sheet.kind {
        Kind::Shots => rows.extend([
            row(
                t!("panel_view.shot_window"),
                t!("panel_view.shot_window_note"),
            ),
            row(
                t!("panel_view.shot_screen"),
                t!("panel_view.shot_screen_note"),
            ),
            row(t!("panel_view.shot_zone"), t!("panel_view.shot_zone_note")),
            row(t!("panel_view.shot_last"), t!("panel_view.shot_last_note")),
        ]),
        Kind::Messages => {
            let now = crate::sessions::unix_ms();
            let part = |w: &Written| match (w.here, w.sent.waits) {
                (_, true) => t!("panel_view.messages_waiting"),
                (true, _) => t!("panel_view.messages_here"),
                (false, _) => t!("panel_view.messages_before"),
            };
            for (i, w) in screen.written.iter().enumerate() {
                let section = part(w);
                let starts = i == 0 || part(&screen.written[i - 1]) != section;
                let mut note = ago(now.saturating_sub(w.sent.at));
                if w.sent.edits {
                    note = format!("{note} · {}", t!("panel_view.message_edits"));
                }
                rows.push(Row {
                    section: starts.then_some(section),
                    ..row(&elide(&one_line(&w.sent.text), 84), &note)
                });
            }
        }
        Kind::Ways => rows.extend(screen.ways().iter().map(|way| match way {
            Way::Talk => row(t!("panel_view.way_talk"), t!("panel_view.way_talk_note")),
            Way::Both => row(t!("panel_view.way_both"), t!("panel_view.way_both_note")),
            Way::Code => row(t!("panel_view.way_code"), t!("panel_view.way_code_note")),
            Way::From => row(t!("panel_view.way_from"), t!("panel_view.way_from_note")),
            Way::UpTo => row(t!("panel_view.way_up_to"), t!("panel_view.way_up_to_note")),
        })),
        Kind::Options => {
            let part = |pick: Pick| match pick {
                Pick::Mode | Pick::Model | Pick::Effort | Pick::Compact => {
                    t!("panel_view.options_now")
                }
                Pick::Changes | Pick::Console | Pick::Pull(_) => t!("panel_view.options_work"),
                _ => t!("panel_view.options_chat"),
            };
            for (i, pick) in screen.options.iter().enumerate() {
                let (title, note) = option_row(screen, *pick);
                let starts = i == 0 || part(screen.options[i - 1]) != part(*pick);
                rows.push(Row {
                    section: starts.then(|| part(*pick)),
                    ..row(&title, &note)
                });
            }
        }
        Kind::Spaces | Kind::Space | Kind::Accounts | Kind::Move => {
            return space_rows(screen, sheet.kind);
        }
        Kind::Modes => rows.extend(Mode::ALL.iter().map(|m| row(m.name(), m.note()))),
        Kind::Efforts => rows.extend(EFFORTS.iter().map(|level| {
            let name = effort_name(level);
            row(&t!("panel_view.effort_is", level = name), level)
        })),
        Kind::Console => {
            if let Some(run) = screen.last_run() {
                let note = match run.end() {
                    End::Running => t!("panel_view.run_running").to_string(),
                    End::Passed => t!("panel_view.run_passed").into(),
                    End::Failed(code) => t!("panel_view.run_failed", code = code),
                    End::Stopped => t!("panel_view.run_stopped").into(),
                };
                rows.push(Row {
                    section: Some(t!("panel_view.console_last")),
                    code: true,
                    ..row(&elide(&run.command, 90), &note)
                });
            }
            let mut before = None;
            for choice in &screen.console {
                let section = match choice.part {
                    Part::Before => t!("panel_view.console_before"),
                    Part::Project => t!("panel_view.console_project"),
                    Part::Git => "Git",
                };
                let mut note = choice.note.clone();
                if choice.firm {
                    let join = if note.is_empty() { "" } else { " · " };
                    note = format!("{note}{join}{}", t!("panel_view.console_firm"));
                }
                rows.push(Row {
                    section: (before.replace(choice.part) != Some(choice.part)).then_some(section),
                    code: true,
                    ..row(&elide(&choice.command, 92), &note)
                });
            }
        }
        Kind::Scheduled => {
            let Some(list) = &screen.scheduled else {
                return rows;
            };
            for (i, task) in list.iter().enumerate() {
                let from = match &task.from {
                    Some((_, title)) => elide(title, 40),
                    None => t!("panel_view.scheduled_desktop").into(),
                };
                let note = [task.when.as_str(), &from]
                    .into_iter()
                    .filter(|t| !t.is_empty());
                rows.push(Row {
                    section: (i == 0).then(|| t!("panel_view.scheduled_now")),
                    ..row(
                        &elide(&task.title, 84),
                        &note.collect::<Vec<_>>().join(" · "),
                    )
                });
            }
            rows.push(Row {
                section: Some(t!("panel_view.scheduled_more")),
                ..row(
                    t!("panel_view.scheduled_new"),
                    t!("panel_view.scheduled_new_note"),
                )
            });
            rows.push(row(
                t!("panel_view.scheduled_cloud"),
                t!("panel_view.scheduled_cloud_note"),
            ));
        }
        Kind::Models => {
            let models = screen.commands.iter().flat_map(|c| &c.models);
            rows.extend(models.map(|m| row(&m.name, &m.note)));
        }
        Kind::Commands => {
            let Some(commands) = &screen.commands else {
                return rows;
            };
            for (i, command) in commands.list.iter().enumerate() {
                let note = if command.note.is_empty() {
                    t!("panel_view.own_menu")
                } else {
                    &command.note
                };
                rows.push(Row {
                    section: match i {
                        _ if i == commands.used => Some(t!("panel_view.all_commands")),
                        0 => Some(t!("panel_view.used_commands")),
                        _ => None,
                    },
                    code: true,
                    ..row(&format!("/{}", command.name), note)
                });
            }
        }
    }
    rows
}

/// The rows of the lists about spaces.
fn space_rows(screen: &Screen, kind: Kind) -> Vec<Row> {
    let row = |icon: &str, title: &str, note: String| Row {
        section: None,
        title: title.into(),
        note,
        code: false,
        icon: Some(icon.into()),
        warns: false,
    };
    let spaces = &screen.spaces.list;
    match kind {
        Kind::Spaces => {
            let known = spaces
                .iter()
                .map(|s| row(&s.icon, &s.name, screen.account_name(&s.config)));
            let new = row("plus", t!("spaces.new"), t!("spaces.new_note").into());
            known.chain([new]).collect()
        }
        Kind::Accounts => {
            let known = screen.accounts.iter().map(|a| {
                let used = spaces.iter().filter(|s| s.config == a.config);
                let used: Vec<_> = used.map(|s| s.name.as_str()).collect();
                let name = screen.account_name(&a.config);
                row("person.crop.circle", &name, used.join(" · "))
            });
            let another = t!("spaces.another_note").to_string();
            let another = row("plus", t!("spaces.another"), another);
            known.chain([another]).collect()
        }
        Kind::Space => {
            let Some(space) = screen.space() else {
                return Vec::new();
            };
            let mut same = spaces
                .iter()
                .filter(|s| s.config == space.config && s.id != space.id);
            let goes = same.next().map_or_else(
                || t!("spaces.remove_last_note").to_string(),
                |s| t!("spaces.remove_note", name = s.name),
            );
            vec![
                row("pencil", t!("spaces.rename"), space.name.clone()),
                row(
                    &space.icon,
                    t!("spaces.icon"),
                    t!("spaces.icon_note").into(),
                ),
                Row {
                    warns: true,
                    ..row("trash", t!("spaces.remove"), goes)
                },
            ]
        }
        _ => {
            let moving = screen.moving.as_ref();
            let here = screen.moving_from();
            let from = moving.and_then(|m| screen.owner(&m.config));
            let rows = spaces.iter().enumerate().map(|(i, s)| {
                if Some(i) == here {
                    return row(&s.icon, &s.name, t!("spaces.here").into());
                }
                if !screen.leaves_account(s) {
                    return row(&s.icon, &s.name, t!("spaces.same_account").into());
                }
                let to = screen.account_name(&s.config);
                let theirs = |o: Option<&crate::spaces::Owner>| o.is_some_and(|o| o.company);
                let note = if theirs(screen.owner(&s.config)) {
                    t!("spaces.to_company", account = to)
                } else if theirs(from) {
                    t!("spaces.from_company", account = to)
                } else {
                    t!("spaces.to_account", account = to)
                };
                Row {
                    warns: true,
                    ..row(&s.icon, &s.name, note)
                }
            });
            rows.collect()
        }
    }
}

/// Commands are many, so only the one in focus says what it does.
fn sheet_heights(rows: &[Row], at: usize) -> Vec<(f32, f32)> {
    let of = |(i, row): (usize, &Row)| {
        let above = if row.section.is_some() { SECTION } else { 0.0 };
        let height = match (row.code, i == at) {
            (false, true) if row.warns => 74.0,
            (false, _) => 56.0,
            (true, _) if row.note.is_empty() => 36.0,
            (true, true) if row.note.chars().count() > 85 => 78.0,
            (true, true) => 60.0,
            (true, false) => 36.0,
        };
        (above, height)
    };
    rows.iter().enumerate().map(of).collect()
}

fn sheet_height(screen: &Screen) -> f32 {
    let rows = sheet_rows(screen);
    let at = screen.sheet.map_or(0, |s| s.at);
    let all: f32 = sheet_heights(&rows, at).iter().map(|(a, h)| a + h).sum();
    SHEET_TITLE + all.max(110.0) + 6.0
}

/// One of Claude's own menus, letter by letter as in its terminal.
fn draw_menu(painter: &Painter, area: Rect, view: &crate::menu::View) {
    let (rows, columns) = crate::menu::SIZE;
    let area = area.shrink2(Vec2::new(8.0, 4.0));
    let cell = Vec2::new(
        area.width() / f32::from(columns),
        area.height() / view.rows.len().max(usize::from(rows)) as f32,
    );
    // The letters of the app's monospaced font are 0.6 of their size wide.
    let size = (cell.x / 0.6).min(cell.y / 1.2);
    for (i, row) in view.rows.iter().enumerate() {
        for piece in row {
            let at = area.min + Vec2::new(f32::from(piece.column) * cell.x, i as f32 * cell.y);
            let width = piece.text.chars().count() as f32 * cell.x;
            if let Some(back) = terminal_color(piece.back) {
                let rect = Rect::from_min_size(at, Vec2::new(width, cell.y));
                painter.rect_filled(rect, CornerRadius::ZERO, back);
            }
            let plain = if piece.dim { MUTED } else { TEXT };
            let mut color = terminal_color(piece.color).unwrap_or(plain);
            if piece.dim && color != plain {
                color = color.gamma_multiply(0.7);
            }
            // Each in its cell, so columns and bars line up.
            for (n, letter) in piece.text.chars().enumerate() {
                let place = Rect::from_min_size(at + Vec2::new(n as f32 * cell.x, 0.0), cell);
                draw_letter(painter, place, letter, size, color, piece.bold);
            }
        }
    }
}

fn draw_letter(painter: &Painter, cell: Rect, letter: char, size: f32, color: Color32, bold: bool) {
    let code = letter as u32;
    let part = |left: f32, top: f32, right: f32, bottom: f32| {
        let at = |x: f32, y: f32| cell.min + Vec2::new(x, y) * cell.size();
        let rect = Rect::from_min_max(at(left, top), at(right, bottom));
        // Bars are thinner than the row, as terminals with some space between lines.
        painter.rect_filled(rect, CornerRadius::ZERO, color);
    };
    match code {
        0x20 => {}
        // ▀ ▁…█ ▉…▏ ▐ ▔: whole and partial blocks.
        0x2580 => part(0.0, 0.0, 1.0, 0.5),
        0x2581..=0x2588 => part(0.0, 1.0 - (code - 0x2580) as f32 / 8.0, 1.0, 1.0),
        0x2589..=0x258F => part(0.0, 0.0, (0x2590 - code) as f32 / 8.0, 1.0),
        0x2590 => part(0.5, 0.0, 1.0, 1.0),
        0x2594 => part(0.0, 0.0, 1.0, 0.125),
        // Braille: dots 1-3 and 7 at the left, 4-6 and 8 at the right.
        0x2800..=0x28FF => {
            for (bit, (x, y)) in [
                (0, 0),
                (0, 1),
                (0, 2),
                (1, 0),
                (1, 1),
                (1, 2),
                (0, 3),
                (1, 3),
            ]
            .into_iter()
            .enumerate()
            {
                if (code >> bit) & 1 == 1 {
                    let at = Vec2::new(0.28 + x as f32 * 0.44, 0.14 + y as f32 * 0.24);
                    painter.circle_filled(cell.min + at * cell.size(), cell.width() * 0.13, color);
                }
            }
        }
        _ => {
            // The magnifying glass is not in the font.
            let letter = if letter == '⌕' { '/' } else { letter };
            let font = theme::mono(size);
            let at = cell.center();
            painter.text(at, Align2::CENTER_CENTER, letter, font.clone(), color);
            if bold {
                // The font has one weight: twice, a hair apart.
                let at = at + Vec2::new(0.4, 0.0);
                painter.text(at, Align2::CENTER_CENTER, letter, font, color);
            }
        }
    }
}

/// A terminal's color; `None` for the one it uses by default.
fn terminal_color(color: vt100::Color) -> Option<Color32> {
    /// The sixteen with a name, in the app's tones.
    const NAMED: [Color32; 16] = [
        Color32::from_rgb(20, 24, 33),
        Color32::from_rgb(255, 95, 86),
        Color32::from_rgb(63, 207, 110),
        Color32::from_rgb(255, 190, 60),
        Color32::from_rgb(77, 148, 255),
        Color32::from_rgb(178, 132, 255),
        Color32::from_rgb(62, 207, 240),
        Color32::from_rgb(205, 212, 224),
        Color32::from_rgb(110, 120, 140),
        Color32::from_rgb(255, 130, 122),
        Color32::from_rgb(110, 228, 148),
        Color32::from_rgb(255, 212, 110),
        Color32::from_rgb(125, 178, 255),
        Color32::from_rgb(202, 168, 255),
        Color32::from_rgb(120, 226, 250),
        Color32::from_rgb(240, 243, 250),
    ];
    Some(match color {
        vt100::Color::Default => return None,
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        vt100::Color::Idx(i @ 0..=15) => NAMED[usize::from(i)],
        // A cube of six steps per color, and then grays.
        vt100::Color::Idx(i @ 16..=231) => {
            let step = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
            let i = i - 16;
            Color32::from_rgb(step(i / 36), step(i / 6 % 6), step(i % 6))
        }
        vt100::Color::Idx(i) => Color32::from_gray(8 + 10 * (i - 232)),
    })
}

fn draw_sheet(ui: &egui::Ui, painter: &Painter, under: Rect, screen: &Screen) {
    let Some(sheet) = screen.sheet else { return };
    if screen.chat.is_some() {
        painter.line_segment(
            [
                Pos2::new(under.min.x + 8.0, under.min.y),
                Pos2::new(under.max.x - 8.0, under.min.y),
            ],
            Stroke::new(1.0_f32, BORDER),
        );
    }
    painter.text(
        Pos2::new(under.min.x + 14.0, under.min.y + 21.0),
        Align2::LEFT_CENTER,
        sheet_title(screen, sheet.kind),
        theme::semibold(14.5),
        TEXT,
    );
    let list = Rect::from_min_max(under.min + Vec2::new(0.0, SHEET_TITLE), under.max);
    let rows = sheet_rows(screen);
    if rows.is_empty() {
        let text = match sheet.kind {
            Kind::Messages => t!("panel_view.no_messages"),
            _ => t!("panel_view.loading"),
        };
        empty(painter, list, text, "");
        return;
    }
    let letters = match sheet.kind {
        Kind::Commands => screen.letters(),
        _ => Vec::new(),
    };
    let list = letter_column(ui, painter, list, &letters, sheet.letters, "commands");
    let painter = &painter.with_clip_rect(list);
    let heights = sheet_heights(&rows, sheet.at);
    let id = format!("sheet-{:?}", sheet.kind);
    scrolled(
        ui,
        painter,
        list,
        &id,
        &heights,
        sheet.at,
        false,
        |i, rect| {
            let row = &rows[i];
            let mut x = rect.min.x + 14.0;
            // Held A fills the row until it runs.
            if let Some(since) = screen.firm.filter(|_| i == sheet.at) {
                let part = Instant::now().duration_since(since).as_secs_f32() / HOLD.as_secs_f32();
                let size = Vec2::new(rect.width() * part.min(1.0), rect.height());
                let fill = GREEN.gamma_multiply(0.3);
                painter.rect_filled(
                    Rect::from_min_size(rect.min, size),
                    CornerRadius::same(10),
                    fill,
                );
            }
            if let Some(section) = row.section {
                painter.text(
                    Pos2::new(x, rect.min.y - 11.0),
                    Align2::LEFT_CENTER,
                    section,
                    theme::semibold(12.5),
                    FAINT,
                );
            }
            if let Some(icon) = &row.icon {
                space_mark(painter, Pos2::new(x + 9.0, rect.min.y + 28.0), icon);
                x += 32.0;
            }
            let font = if row.code {
                theme::mono(14.5)
            } else {
                theme::semibold(15.0)
            };
            let color = if i == sheet.at || !row.code {
                TEXT
            } else {
                MUTED
            };
            painter.text(
                Pos2::new(x, rect.min.y + 18.0),
                Align2::LEFT_CENTER,
                &row.title,
                font,
                color,
            );
            if i == sheet.at || !row.code {
                let mut job = egui::text::LayoutJob::simple(
                    row.note.clone(),
                    theme::semibold(13.0),
                    MUTED,
                    rect.max.x - 14.0 - x,
                );
                let whole = row.code || (row.warns && i == sheet.at);
                job.wrap.max_rows = if whole { 2 } else { 1 };
                let galley = painter.layout_job(job);
                painter.galley(Pos2::new(x, rect.min.y + 32.0), galley, MUTED);
            }
        },
    );
}

/// How big a picture is shown.
const SHOT: Vec2 = Vec2::new(128.0, 80.0);

fn texture(ctx: &egui::Context, shot: &Shot) -> egui::TextureHandle {
    let id = egui::Id::unique("panel-shot");
    type Kept = (std::path::PathBuf, egui::TextureHandle);
    if let Some((file, handle)) = ctx.data(|d| d.get_temp::<Kept>(id))
        && file == shot.file
    {
        return handle;
    }
    let image = egui::ColorImage::from_rgba_unmultiplied(shot.size, &shot.pixels);
    let handle = ctx.load_texture("panel-shot", image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, (shot.file.clone(), handle.clone())));
    handle
}

fn rows(ui: &egui::Ui, painter: &Painter, list: Rect, screen: &Screen, board: &Board) {
    let panel = &screen.list;
    let slim = panel.order.len() > MANY;
    let width = list.width() - INDENT - 14.0;
    let sessions: Vec<&Session> = panel.order.iter().filter_map(|id| board.get(id)).collect();
    let closing = screen.sure.is_some();
    let mut open = if screen.talks() {
        voice_blocks(painter, screen, width)
    } else {
        let session = sessions.get(panel.selected);
        session.map_or_else(Vec::new, |s| body(painter, s, panel, width))
    };
    if closing {
        let text = t!("panel_view.close_note").to_string();
        let galley = painter.layout(text, theme::semibold(13.0), TEXT, width);
        open.push(Block::Text(galley, TEXT));
    }
    let closed = if slim { SLIM } else { ROW };
    let heights: Vec<(f32, f32)> = (0..sessions.len())
        .map(|i| {
            let open = SLIM + stack_height(&open) + 6.0;
            (0.0, if i == panel.selected { open } else { closed })
        })
        .collect();
    scrolled(
        ui,
        painter,
        list,
        "claude",
        &heights,
        panel.selected,
        closing,
        |i, row| {
            let session = sessions[i];
            head(painter, row, screen, session);
            if i == panel.selected {
                let at = row.min + Vec2::new(INDENT, SLIM);
                stack(painter, &open, at, width, panel);
            } else if !slim {
                painter.text(
                    row.min + Vec2::new(INDENT, 41.0),
                    Align2::LEFT_CENTER,
                    elide(&summary(session), 78),
                    theme::semibold(12.5),
                    MUTED,
                );
            }
        },
    );
}

/// A session's first line: state, title, folder, account and since when.
fn head(painter: &Painter, row: Rect, screen: &Screen, session: &Session) {
    let mark = row.min + Vec2::new(24.0, 21.0);
    state_mark(painter, mark, session.state());
    let mut facts = Vec::new();
    if session.agents() > 0 {
        facts.push(crate::i18n::plural("panel_view.agents", session.agents()));
    }
    facts.push(state_name(session.state()).to_string());
    if session.background && session.state() != State::Working {
        facts.push(t!("panel_view.background_task").to_string());
    }
    if let Some(pull) = session.pulls.first() {
        facts.push(pull.number.clone());
    }
    if session.pinned {
        facts.push(t!("panel_view.pinned").to_string());
    }
    facts.push(ago(crate::sessions::unix_ms().saturating_sub(session.since)));
    // Without a title yet, what was last said tells it apart.
    let beside = if session.name.is_empty() {
        summary(session)
    } else {
        session.folder.clone()
    };
    title_row(
        painter,
        row,
        INDENT,
        screen,
        &elide(&session.title(), 38),
        &beside,
        screen.spaces.of(&session.id, &session.config),
        &facts.join(" · "),
    );
}

pub(super) fn state_mark(painter: &Painter, center: Pos2, state: State) {
    let ink = Color32::from_rgb(12, 14, 18);
    match state {
        State::Waiting => {
            painter.circle_filled(center, 9.5, RED);
            painter.text(center, Align2::CENTER_CENTER, "!", theme::heavy(13.0), ink);
        }
        State::Done => {
            painter.circle_filled(center, 9.5, GREEN);
            let tick = [(-4.0, 0.3), (-1.2, 3.2), (4.2, -3.0)]
                .map(|(x, y)| center + Vec2::new(x, y))
                .to_vec();
            painter.add(Shape::line(tick, Stroke::new(2.0_f32, ink)));
        }
        State::Working => {
            crate::pace::soon(crate::pace::TURNING);
            let start = painter.ctx().input(|i| i.time) as f32 * 4.0;
            let arc: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let a = start + i as f32 / 16.0 * 1.9;
                    center + Vec2::new(a.cos(), a.sin()) * 8.0
                })
                .collect();
            let faint = Stroke::new(2.6_f32, CYAN.gamma_multiply(0.22));
            painter.circle_stroke(center, 8.0, faint);
            painter.add(Shape::line(arc, Stroke::new(2.6_f32, CYAN)));
        }
        State::Idle => {
            painter.circle_stroke(center, 7.5, Stroke::new(1.8_f32, FAINT));
        }
    }
}

fn wish(wish: &Wish) -> String {
    match wish {
        Wish::Run => t!("panel_view.wants_run").into(),
        Wish::Edit => t!("panel_view.wants_edit").into(),
        Wish::Fetch => t!("panel_view.wants_fetch").into(),
        Wish::Use(tool) => t!("panel_view.wants_use", tool = elide(tool, 44)),
    }
}

/// One line about a session that is not selected.
fn one_line(text: &str) -> String {
    crate::page::plain(text).replace('\n', " ")
}

fn waiting(session: &Session) -> &'static str {
    if session.asks_elsewhere() {
        t!("panel_view.waiting_here")
    } else {
        t!("panel_view.waiting_in_terminal")
    }
}

fn summary(session: &Session) -> String {
    match session.request().map(|r| &r.ask) {
        Some(Ask::Tool { wish: w, text, .. }) => {
            format!("{}: {}", wish(w), text.lines().next().unwrap_or_default())
        }
        Some(Ask::Plan(_)) => t!("panel_view.wants_plan").into(),
        Some(Ask::Questions(list)) => list.first().map(|q| q.text.clone()).unwrap_or_default(),
        None if session.state() == State::Waiting => waiting(session).to_string(),
        None => one_line(&session.message),
    }
}

/// A measured piece of the selected row.
enum Block {
    Text(Arc<Galley>, Color32),
    /// What Claude said, with its format.
    Said(Sheet),
    /// A command or a path; with an amber edge when it is risky.
    Code(Arc<Galley>, bool),
    /// A question's options, each at its place.
    Options(Vec<(Rect, Arc<Galley>)>),
    /// A picture that will be sent, and what to do with it.
    Picture(egui::TextureHandle, Arc<Galley>),
}

impl Block {
    fn height(&self) -> f32 {
        match self {
            Block::Text(galley, _) => galley.size().y,
            Block::Said(sheet) => sheet.height,
            Block::Code(galley, _) => galley.size().y + 20.0,
            Block::Picture(..) => SHOT.y,
            Block::Options(list) => list.iter().map(|(r, _)| r.max.y).fold(0.0, f32::max),
        }
    }

    fn paint(&self, painter: &Painter, at: Pos2, width: f32, panel: &Panel) {
        match self {
            Block::Text(galley, color) => {
                painter.galley(at, Arc::clone(galley), *color);
            }
            Block::Said(sheet) => paint(painter, sheet, at, None),
            Block::Code(galley, risky) => {
                let rect = Rect::from_min_size(at, Vec2::new(width, self.height()));
                painter.rect(
                    rect,
                    CornerRadius::same(10),
                    WELL,
                    Stroke::new(1.0_f32, if *risky { AMBER } else { BORDER }),
                    StrokeKind::Inside,
                );
                // Held A fills the box until it approves.
                if let Some(since) = panel.hold {
                    let part =
                        Instant::now().duration_since(since).as_secs_f32() / HOLD.as_secs_f32();
                    let size = Vec2::new(rect.width() * part.min(1.0), rect.height());
                    painter.rect_filled(
                        Rect::from_min_size(rect.min, size),
                        CornerRadius::same(10),
                        GREEN.gamma_multiply(0.3),
                    );
                }
                painter.galley(at + Vec2::new(13.0, 10.0), Arc::clone(galley), TEXT);
            }
            Block::Picture(texture, hint) => {
                let frame = Rect::from_min_size(at, SHOT);
                painter.rect_filled(frame, CornerRadius::same(8), WELL);
                // Whole, in the middle of its frame.
                let size = texture.resolution_vec2();
                let size = size * (SHOT.x / size.x).min(SHOT.y / size.y);
                let place = Rect::from_center_size(frame.center(), size);
                let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                painter.add(
                    egui::epaint::RectShape::filled(place, CornerRadius::same(8), Color32::WHITE)
                        .with_texture(texture.id(), whole),
                );
                let edge = Stroke::new(1.0_f32, BORDER);
                painter.rect_stroke(frame, CornerRadius::same(8), edge, StrokeKind::Inside);
                let beside = Pos2::new(frame.max.x + 14.0, frame.center().y - hint.size().y / 2.0);
                painter.galley(beside, Arc::clone(hint), MUTED);
            }
            Block::Options(list) => {
                for (i, (rect, galley)) in list.iter().enumerate() {
                    let rect = rect.translate(at.to_vec2());
                    let (on, marked) = (i == panel.option, panel.marked.contains(&i));
                    let edge = if marked { GREEN } else { BORDER };
                    painter.rect(
                        rect,
                        CornerRadius::same(9),
                        if on { accent() } else { WELL },
                        Stroke::new(if marked { 2.0_f32 } else { 1.0_f32 }, edge),
                        StrokeKind::Inside,
                    );
                    let color = if on { Color32::WHITE } else { TEXT };
                    let galley = Arc::clone(galley);
                    let corner = rect.center() - galley.size() / 2.0;
                    painter.galley_with_override_text_color(corner, galley, color);
                }
            }
        }
    }
}

/// What you are saying, and what the voice is doing.
fn voice_blocks(painter: &Painter, screen: &Screen, width: f32) -> Vec<Block> {
    let Some(voice) = &screen.voice else {
        return Vec::new();
    };
    let text = |text: String, size: f32, color| {
        let galley = painter.layout(text, theme::semibold(size), color, width);
        Block::Text(galley, color)
    };
    let view = voice.talk.view();
    let (label, color) = match view.phase {
        Phase::Opening => (t!("panel_view.talk_opening"), MUTED),
        Phase::Listening => (t!("panel_view.talk_listening"), GREEN),
        Phase::Transcribing => (t!("panel_view.talk_transcribing"), CYAN),
        Phase::Ready => (t!("panel_view.talk_ready"), TEXT),
        Phase::Silent => (t!("panel_view.talk_silent"), AMBER),
        Phase::Sent => (t!("panel_view.talk_sent"), GREEN),
        Phase::Trust => (t!("panel_view.talk_trust"), AMBER),
        Phase::Draft => (t!("controller.draft_in_terminal"), AMBER),
        Phase::Returning => (t!("panel_view.talk_returning"), CYAN),
        Phase::Lost => (t!("controller.message_lost"), AMBER),
        Phase::Taken => (t!("panel_view.talk_taken"), AMBER),
        Phase::Failed if screen.has_terminal() => (t!("panel_view.talk_failed"), AMBER),
        Phase::Failed => (t!("panel_view.talk_failed_new"), AMBER),
    };
    let mut blocks = Vec::new();
    let what = screen.purpose().map(|p| match p {
        Purpose::Search => t!("panel_view.say_search"),
        Purpose::Watch => t!("panel_view.say_watch"),
        Purpose::Agent(None) => t!("panel_view.say_agent"),
        Purpose::Agent(Some(_)) => t!("panel_view.say_to_agent"),
        Purpose::NewSpace(_) | Purpose::NameSpace(_) => t!("panel_view.say_name"),
        Purpose::After("/btw", _) => t!("panel_view.say_aside"),
        Purpose::After("/rename", _) => t!("panel_view.say_name"),
        Purpose::After(..) => t!("panel_view.say_task"),
    });
    blocks.extend(what.map(|w| text(w.into(), 14.5, TEXT)));
    blocks.push(text(label.into(), 14.5, color));
    if !view.text.is_empty() {
        blocks.push(text(view.text, 16.0, TEXT));
    }
    blocks
}

fn body(painter: &Painter, session: &Session, panel: &Panel, width: f32) -> Vec<Block> {
    let text = |text: String, size: f32, color| {
        Block::Text(
            painter.layout(text, theme::semibold(size), color, width),
            color,
        )
    };
    let code = |text: String, risky| {
        Block::Code(
            painter.layout(text, theme::mono(14.0), TEXT, width - 26.0),
            risky,
        )
    };
    let Some(request) = session.request() else {
        return if session.state() == State::Waiting {
            vec![text(waiting(session).into(), 14.0, MUTED)]
        } else if session.message.is_empty() {
            Vec::new()
        } else {
            vec![Block::Said(preview(painter, &session.message, width))]
        };
    };
    let (excerpt, cut) = request.ask.excerpt();
    let mut blocks = Vec::new();
    match &request.ask {
        Ask::Tool {
            wish: w,
            detail,
            risky,
            ..
        } => {
            blocks.push(text(wish(w), 14.5, TEXT));
            blocks.push(code(excerpt, *risky || cut));
            if !detail.is_empty() {
                blocks.push(text(elide(detail, 160), 13.0, MUTED));
            }
            if *risky {
                blocks.push(text(t!("panel_view.risky").into(), 13.0, AMBER));
            }
        }
        Ask::Plan(_) => {
            blocks.push(text(t!("panel_view.wants_plan").into(), 14.5, TEXT));
            blocks.push(code(excerpt, cut));
        }
        Ask::Questions(list) => {
            let Some(q) = list.get(panel.question) else {
                return blocks;
            };
            if list.len() > 1 {
                let (number, total) = (panel.question + 1, list.len());
                let which = t!("panel_view.question_of", number = number, total = total);
                blocks.push(text(which, 12.5, FAINT));
            }
            blocks.push(text(elide(&q.text, 300), 14.5, TEXT));
            let (mut x, mut y) = (0.0, 0.0);
            let mut options = Vec::new();
            for option in &q.options {
                let galley = painter.layout_no_wrap(elide(option, 60), theme::semibold(13.5), TEXT);
                let size = Vec2::new(galley.size().x + 26.0, 34.0);
                if x > 0.0 && x + size.x > width {
                    x = 0.0;
                    y += size.y + 6.0;
                }
                options.push((Rect::from_min_size(Pos2::new(x, y), size), galley));
                x += size.x + 6.0;
            }
            blocks.push(Block::Options(options));
        }
    }
    if cut {
        blocks.push(text(t!("panel_view.cut").into(), 13.0, AMBER));
    }
    blocks
}

/// What A does with it.
fn act(thing: &Thing) -> &'static str {
    match thing {
        Thing::Link(_) => t!("panel_view.open_link"),
        Thing::File(_) => t!("panel_view.read_file"),
        Thing::Code(_) => t!("panel_view.copy"),
        Thing::Picture(_) => t!("panel_view.enlarge"),
        Thing::Agent(_) => t!("panel_view.see_agent"),
        Thing::Steps(_) => t!("panel_view.see_steps"),
    }
}

fn listen_label() -> &'static str {
    if crate::recap::tells() {
        t!("panel_view.silence")
    } else {
        t!("panel_view.option_listen")
    }
}

fn send_label() -> &'static str {
    if crate::speech::by_holding() {
        t!("panel_view.send_or_hold")
    } else {
        t!("panel_view.send")
    }
}

/// What each button does now.
fn buttons(screen: &Screen, board: &Board) -> Vec<(&'static str, Color32, &'static str)> {
    let mut items = Vec::new();
    if let Some(voice) = &screen.voice {
        let phase = voice.talk.view().phase;
        match phase {
            Phase::Listening | Phase::Ready => {
                let search = matches!(screen.purpose(), Some(Purpose::Search | Purpose::Watch));
                let label = if search {
                    t!("panel_view.search")
                } else {
                    send_label()
                };
                items.push(("A", GREEN, label));
            }
            Phase::Trust => items.push(("A", GREEN, t!("panel_view.trust"))),
            Phase::Failed | Phase::Draft if screen.has_terminal() => {
                items.push(("A", GREEN, t!("panel_view.open_terminal")));
            }
            _ => {}
        }
        match phase {
            Phase::Listening => items.push(("Y", AMBER, t!("panel_view.stop"))),
            Phase::Ready | Phase::Silent => {
                items.push(("Y", AMBER, t!("panel_view.keep_talking")));
                if !voice.talk.view().text.is_empty() {
                    items.push(("X", BLUE, t!("panel_view.erase_word")));
                }
                if screen.has_terminal() {
                    items.push(("LT+A", MUTED, t!("panel_view.paste")));
                }
            }
            _ => {}
        }
        let ready = matches!(phase, Phase::Ready | Phase::Silent);
        items.push(match phase {
            // Halfway back there is nothing to press.
            Phase::Returning => return Vec::new(),
            Phase::Lost | Phase::Taken => ("B", RED, t!("panel_view.back")),
            _ if voice.taken && ready => ("B", RED, t!("panel_view.discard")),
            _ => ("B", RED, t!("panel_view.cancel")),
        });
        return items;
    }
    let written = screen.aim(board).filter(|_| screen.writes());
    if let Some(aim) = written.filter(|a| !crate::typing::text(&a.key()).is_empty()) {
        let looks = matches!(
            aim,
            crate::panel::Aim::Words(Purpose::Search | Purpose::Watch)
        );
        return vec![
            if looks {
                ("A", GREEN, t!("panel_view.search"))
            } else {
                ("A", GREEN, send_label())
            },
            ("Y", AMBER, t!("panel_view.write_say")),
            ("X", BLUE, t!("panel_view.erase_word")),
            if screen.unsays(board) {
                ("B", RED, t!("panel_view.discard"))
            } else {
                ("B", RED, t!("panel_view.write_leave"))
            },
        ];
    }
    let back = ("B", RED, t!("panel_view.back"));
    if screen.menu.as_ref().is_some_and(|m| m.question) {
        return vec![
            ("L", MUTED, t!("panel_view.menu_move")),
            ("A", GREEN, t!("panel_view.choose")),
            ("X", BLUE, t!("panel_view.menu_space")),
            ("RB", MUTED, t!("panel_view.menu_tab")),
            ("B", RED, t!("panel_view.later")),
        ];
    }
    if screen.menu.is_some() {
        return vec![
            ("L", MUTED, t!("panel_view.menu_move")),
            ("A", GREEN, t!("panel_view.choose")),
            ("X", BLUE, t!("panel_view.menu_space")),
            ("RB", MUTED, t!("panel_view.menu_tab")),
            ("LB", MUTED, t!("panel_view.menu_hide")),
            back,
        ];
    }
    // What is read over the conversation covers its list.
    let reads = screen.chat.as_ref().is_some_and(|c| c.reader.is_some());
    if screen.sheet.is_some() && !reads {
        items = sheet_buttons(screen);
        items.push(back);
        return items;
    }
    let terminal = ("AA", GREEN, t!("panel_view.terminal"));
    let new = ("MENU", MUTED, t!("panel_view.new"));
    if let Some(chat) = &screen.chat {
        if let Some(file) = &chat.reader {
            let act = file.thing().map(act);
            let copy = match file.thing() {
                Some(_) => t!("panel_view.copy"),
                None if file.agent.is_some() => t!("panel_view.copy_its_answer"),
                None => t!("panel_view.copy_all"),
            };
            items.extend(act.map(|act| ("A", GREEN, act)));
            items.push(("L", MUTED, t!("panel_view.scroll")));
            items.push(("Y", AMBER, copy));
            match file.run().map(crate::console::Run::end) {
                Some(End::Running) => items.push(("X", BLUE, t!("panel_view.run_stop"))),
                Some(_) if file.focus.is_none() && screen.can_tell() => {
                    items.insert(0, ("A", GREEN, t!("panel_view.run_tell")));
                }
                _ if file.file.is_some() && file.agent.is_none() => {
                    items.push(("X", BLUE, t!("panel_view.show_file")));
                }
                _ => {}
            }
            items.push(back);
            return items;
        }
        if let Some(thing) = chat.thing() {
            let act = act(thing);
            return vec![
                ("A", GREEN, act),
                ("←", MUTED, t!("panel_view.previous_thing")),
                ("→", MUTED, t!("panel_view.next_thing")),
                ("B", RED, t!("panel_view.let_go")),
            ];
        }
        if chat.past.is_some() {
            items = vec![
                ("Y", AMBER, t!("panel_view.continue")),
                ("LT+MENU", MUTED, t!("spaces.option_move")),
                back,
            ];
            if screen.has_answer() {
                items.insert(1, ("X", BLUE, listen_label()));
            }
            return items;
        }
        let session = board.get(&chat.id);
        items = session.map_or_else(Vec::new, |s| answers(s, &screen.list));
        let waits = session.is_some_and(|s| s.state() == State::Waiting);
        let shoot = ("LT+RT", MUTED, t!("panel_view.picture"));
        if screen.shot.is_some() && !waits {
            items.push(("A", GREEN, t!("panel_view.send")));
            items.push(("Y", AMBER, t!("panel_view.answer")));
            items.push(("X", BLUE, t!("panel_view.remove_picture")));
            items.extend([shoot, back]);
            return items;
        }
        items.push(("Y", AMBER, t!("panel_view.answer")));
        if session.is_some_and(|s| s.state() == State::Working && s.job.is_some()) {
            items.push(("X", BLUE, t!("panel_view.interrupt")));
        } else if !waits && screen.has_answer() {
            items.push(("X", BLUE, listen_label()));
        }
        items.push(terminal);
        if !waits && session.is_some_and(|s| s.job.is_some()) {
            items.push(("MENU", MUTED, t!("panel_view.commands")));
            items.push(shoot);
        }
        if others_wait(board, session) {
            items.push(("RB", MUTED, t!("panel_view.next")));
        }
        items.push(back);
        return items;
    }
    match screen.view {
        View::Open => {
            let Some(session) = screen.list.session(board) else {
                return vec![new, ("B", RED, t!("panel_view.close"))];
            };
            items.push(("A", GREEN, t!("panel_view.open")));
            if let Some(request) = session.request() {
                let asks = matches!(request.ask, Ask::Questions(_));
                let label = if asks {
                    t!("panel_view.hold_choose")
                } else {
                    t!("panel_view.hold")
                };
                items.push(("A", GREEN, label));
                if !asks {
                    items.push(("X", BLUE, t!("panel_view.reject")));
                }
                items.push(("Y", AMBER, t!("panel_view.answer")));
            } else if screen.sure.is_some() {
                items.push(("X", BLUE, t!("panel_view.close_agent_sure")));
            } else {
                items.push(terminal);
                items.push(("Y", AMBER, t!("panel_view.answer")));
                items.push(("X", BLUE, t!("panel_view.close_agent")));
                items.push(new);
                items.push(("LT+VIEW", MUTED, t!("spaces.title")));
            }
            items.push(("B", RED, t!("panel_view.close")));
        }
        View::History => {
            let hides = screen.found.is_none() && screen.away(board) > 0;
            if !screen.shown_past(board).is_empty() {
                items.push(("A", GREEN, t!("panel_view.read")));
                items.push(("Y", AMBER, t!("panel_view.continue")));
                // There is not room for all of them.
                if !hides {
                    items.push(("RB", MUTED, t!("panel_view.next_day")));
                }
            }
            let past = screen.shown_past(board);
            if let Some(past) = past.get(screen.past_selected) {
                let label = match past.away {
                    None => t!("panel_view.put_aside"),
                    Some(_) => t!("panel_view.bring_back"),
                };
                items.push(("X", BLUE, label));
                items.push(("LT+MENU", MUTED, t!("spaces.move_here")));
            }
            // The box says how to search.
            if hides {
                items.push(("LT+X", MUTED, t!("panel_view.hidden_ones")));
            }
            items.extend([new, back]);
        }
        View::New => {
            if screen.folder < screen.folders.len() {
                items.push(("A", GREEN, t!("panel_view.start")));
                let label = if screen.sure.is_some() {
                    t!("panel_view.remove_sure")
                } else {
                    t!("panel_view.remove")
                };
                items.push(("X", BLUE, label));
            } else {
                items.push(("A", GREEN, t!("panel_view.browse")));
            }
            items.push(back);
        }
        View::Browse => {
            items.push(("A", GREEN, t!("panel_view.add")));
            items.push(("→", MUTED, t!("panel_view.enter")));
            items.push(("←", MUTED, t!("panel_view.up")));
            items.push(back);
        }
        View::Brain => return super::brain_view::buttons(&screen.agents),
        View::Tv => return super::tv_view::buttons(&screen.remote),
    }
    items
}

fn sheet_buttons(screen: &Screen) -> Vec<(&'static str, Color32, &'static str)> {
    let Some(sheet) = screen.sheet else {
        return Vec::new();
    };
    let choose = |label| vec![("A", GREEN, label)];
    match sheet.kind {
        Kind::Models | Kind::Options | Kind::Modes | Kind::Efforts => {
            choose(t!("panel_view.choose"))
        }
        Kind::Scheduled => {
            let tasks = screen.scheduled.as_ref().map_or(0, Vec::len);
            choose(match sheet.at {
                at if at < tasks => t!("panel_view.scheduled_run"),
                at if at == tasks => t!("panel_view.say_it"),
                _ => t!("panel_view.open_link"),
            })
        }
        Kind::Console => {
            let last = usize::from(screen.last_run().is_some());
            let choice = sheet.at.checked_sub(last).map(|at| screen.console.get(at));
            choose(match choice {
                None => t!("panel_view.see_steps"),
                Some(choice) if choice.is_some_and(|c| c.firm) => t!("panel_view.hold_run"),
                Some(_) => t!("panel_view.run"),
            })
        }
        Kind::Spaces | Kind::Accounts => choose(t!("panel_view.choose")),
        Kind::Space => match crate::panel::DEEDS.get(sheet.at) {
            Some(crate::panel::Deed::Remove) => choose(t!("spaces.hold_remove")),
            _ => choose(t!("panel_view.change")),
        },
        Kind::Move => {
            let space = screen.spaces.list.get(sheet.at);
            choose(if space.is_some_and(|s| screen.leaves_account(s)) {
                t!("spaces.hold_move")
            } else {
                t!("spaces.move_here")
            })
        }
        Kind::Shots => choose(t!("panel_view.capture")),
        Kind::Ways if screen.sure.is_some() => choose(t!("panel_view.way_code_sure")),
        Kind::Ways => choose(t!("panel_view.choose")),
        Kind::Messages => match screen.written.get(sheet.at) {
            None => Vec::new(),
            Some(w) if w.sent.waits => choose(t!("panel_view.take_back")),
            Some(w) if w.here => vec![
                ("A", GREEN, t!("panel_view.go_back_here")),
                ("Y", AMBER, t!("panel_view.write_again")),
            ],
            Some(_) => choose(t!("panel_view.write_again")),
        },
        Kind::Commands if sheet.letters.is_some() => choose(t!("switcher_view.stay_here")),
        Kind::Commands => {
            let count = screen.commands.as_ref().map_or(0, |c| c.list.len());
            if sheet.at >= count {
                return choose(t!("panel_view.change"));
            }
            vec![
                ("A", GREEN, t!("panel_view.run")),
                ("Y", AMBER, t!("panel_view.with_words")),
                ("DL", MUTED, t!("switcher_view.legend_letters")),
            ]
        }
    }
}

/// The buttons that answer what a session asks, inside its conversation.
fn answers(session: &Session, panel: &Panel) -> Vec<(&'static str, Color32, &'static str)> {
    match session.request().map(|r| &r.ask) {
        Some(Ask::Questions(list)) => {
            let mut items = vec![("A", GREEN, t!("panel_view.choose"))];
            if list.get(panel.question).is_some_and(|q| q.multi) {
                items.push(("X", BLUE, t!("panel_view.mark")));
            }
            items
        }
        Some(ask) => {
            let label = if ask.needs_hold() {
                t!("panel_view.hold")
            } else {
                t!("panel_view.approve")
            };
            vec![("A", GREEN, label), ("X", BLUE, t!("panel_view.reject"))]
        }
        None => Vec::new(),
    }
}

fn others_wait(board: &Board, session: Option<&Session>) -> bool {
    let this = session.is_some_and(|s| s.state() == State::Waiting);
    board.waiting() > usize::from(this)
}

pub(super) fn ago(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0..60 => t!("panel_view.seconds", n = s),
        60..3600 => t!("panel_view.minutes", n = s / 60),
        3600..86400 => t!("panel_view.hours", n = s / 3600),
        _ => t!("panel_view.days", n = s / 86400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_time_in_one_unit() {
        assert_eq!(ago(59_999), "59 s");
        assert_eq!(ago(60_000), "1 min");
        assert_eq!(ago(3_600_000 * 5), "5 h");
        assert_eq!(ago(86_400_000 * 2), "2 d");
    }
}
