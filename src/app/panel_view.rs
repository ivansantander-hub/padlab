//! The Claude panel (double LB): every Claude Code session open, what each one is doing, and what
//! it asks, floating over any app like the switcher. It only draws; `sessions` decides.

use std::sync::Arc;
use std::time::Instant;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Galley, Painter, Pos2, Rect, Shape, Stroke, StrokeKind,
    Vec2,
};

use super::switcher_view::{elide, focus, glide, legend, overlay, scroll_for};
use crate::sessions::{Ask, Board, HOLD, Panel, Session, State, Wish};
use crate::talk::Phase;
use crate::ui::theme::{
    self, ACCENT, AMBER, BLUE, BORDER, CYAN, FAINT, GREEN, MUTED, PANEL, RED, TEXT, WELL,
};

const MARGIN: f32 = 40.0;
const CARD: Vec2 = Vec2::new(640.0, 580.0);
const PAD: f32 = 20.0;
const HEADER: f32 = 62.0;
const FOOTER: f32 = 56.0;
/// Row heights: with its second line, and on one line when there are many sessions.
const ROW: f32 = 60.0;
const SLIM: f32 = 42.0;
const MANY: usize = 6;
/// Where a row's text starts, after its state mark.
const INDENT: f32 = 44.0;
const GAP: f32 = 8.0;

/// Shows the panel while it is open (call every frame).
pub fn show(ctx: &egui::Context, open: Option<&(Panel, Board, Option<String>)>) {
    let Some((panel, board, error)) = open else {
        return;
    };
    let monitor = ctx
        .input(|i| i.viewport().monitor_size)
        .unwrap_or(Vec2::new(1512.0, 982.0));
    let size = CARD + Vec2::splat(MARGIN * 2.0);
    let position = ((monitor - size) / 2.0).to_pos2();
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("claude-panel"),
        overlay(t!("panel_view.window_title"), position, size),
        |ctx, _| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
                .show(ctx, |ui| draw(ui, panel, board, error.as_deref()));
        },
    );
}

fn draw(ui: &egui::Ui, panel: &Panel, board: &Board, error: Option<&str>) {
    let card = Rect::from_min_size(Pos2::new(MARGIN, MARGIN), CARD);
    let painter = ui.painter().clone();
    painter.add(
        egui::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(110),
        }
        .as_shape(card, CornerRadius::same(22)),
    );
    painter.rect(
        card,
        CornerRadius::same(22),
        PANEL,
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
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
    painter.text(
        Pos2::new(header.min.x + PAD, header.center().y),
        Align2::LEFT_CENTER,
        t!("panel_view.title"),
        theme::heavy(21.0),
        TEXT,
    );
    let waiting = match board.waiting() {
        0 => t!("panel_view.nothing_waiting").to_string(),
        n => crate::i18n::plural("panel_view.waiting", n),
    };
    let (summary, color) = match error {
        Some(error) => (elide(error, 60), RED),
        None => (
            format!(
                "{waiting} · {}",
                crate::i18n::plural("panel_view.sessions", board.sessions.len())
            ),
            MUTED,
        ),
    };
    painter.text(
        Pos2::new(header.max.x - PAD, header.center().y),
        Align2::RIGHT_CENTER,
        summary,
        theme::semibold(13.0),
        color,
    );
    let list = Rect::from_min_max(
        Pos2::new(card.min.x + 12.0, header.max.y + 8.0),
        Pos2::new(card.max.x - 12.0, footer.min.y - 8.0),
    );
    if panel.order.is_empty() {
        for (text, font, color, dy) in [
            (
                t!("panel_view.empty_title"),
                theme::heavy(17.0),
                TEXT,
                -14.0,
            ),
            (
                t!("panel_view.empty_hint"),
                theme::semibold(13.0),
                MUTED,
                14.0,
            ),
        ] {
            let at = list.center() + Vec2::new(0.0, dy);
            painter.text(at, Align2::CENTER_CENTER, text, font, color);
        }
    } else {
        rows(ui, &painter.with_clip_rect(list), list, panel, board);
    }
    draw_legend(&painter, footer, panel, board);
}

fn rows(ui: &egui::Ui, painter: &Painter, list: Rect, panel: &Panel, board: &Board) {
    let slim = panel.order.len() > MANY;
    let width = list.width() - INDENT - 14.0;
    let sessions: Vec<&Session> = panel.order.iter().filter_map(|id| board.get(id)).collect();
    let body = sessions
        .get(panel.selected)
        .map(|s| body(painter, s, panel, width))
        .unwrap_or_default();
    let open: f32 = SLIM + body.iter().map(|b| b.height() + GAP).sum::<f32>() + 6.0;
    let closed = if slim { SLIM } else { ROW };
    let height = |i: usize| if i == panel.selected { open } else { closed };
    let total: f32 = (0..sessions.len()).map(height).sum();
    let top: f32 = (0..panel.selected).map(height).sum();
    let scroll = glide(
        ui,
        "claude-scroll",
        scroll_for(top, open, list.height(), total),
    );
    let mark = glide(ui, "claude-focus", top);
    focus(
        painter,
        Rect::from_min_size(
            Pos2::new(list.min.x, list.min.y + mark - scroll),
            Vec2::new(list.width(), open),
        ),
        false,
    );
    let mut y = list.min.y - scroll;
    for (i, session) in sessions.iter().enumerate() {
        let selected = i == panel.selected;
        head(ui, painter, list, y, session);
        if selected {
            let mut at = Pos2::new(list.min.x + INDENT, y + SLIM);
            for block in &body {
                block.paint(painter, at, width, panel);
                at.y += block.height() + GAP;
            }
        } else if !slim {
            painter.text(
                Pos2::new(list.min.x + INDENT, y + 41.0),
                Align2::LEFT_CENTER,
                elide(&summary(session), 74),
                theme::semibold(12.5),
                MUTED,
            );
        }
        y += height(i);
    }
}

/// A row's first line: state, folder, title and since when.
fn head(ui: &egui::Ui, painter: &Painter, list: Rect, y: f32, session: &Session) {
    let center = y + 21.0;
    state_mark(
        ui,
        painter,
        Pos2::new(list.min.x + 24.0, center),
        session.state(),
    );
    let name = painter.text(
        Pos2::new(list.min.x + INDENT, center),
        Align2::LEFT_CENTER,
        elide(&session.title(), 44),
        theme::semibold(15.5),
        TEXT,
    );
    let mut facts = Vec::new();
    if session.agents() > 0 {
        facts.push(crate::i18n::plural("panel_view.agents", session.agents()));
    }
    facts.push(
        match session.state() {
            State::Waiting => t!("panel_view.state_waiting"),
            State::Done => t!("panel_view.state_done"),
            State::Working => t!("panel_view.state_working"),
            State::Idle => t!("panel_view.state_idle"),
        }
        .to_string(),
    );
    facts.push(ago(crate::sessions::unix_ms().saturating_sub(session.since)));
    let right = painter.text(
        Pos2::new(list.max.x - 14.0, center),
        Align2::RIGHT_CENTER,
        facts.join(" · "),
        theme::semibold(12.5),
        MUTED,
    );
    // Without a title yet, what was last said tells it apart.
    let beside = if session.name.is_empty() {
        summary(session)
    } else {
        session.folder.clone()
    };
    let room = ((right.min.x - name.max.x - 24.0) / 7.2).max(0.0) as usize;
    if room > 8 {
        painter.text(
            Pos2::new(name.max.x + 10.0, center),
            Align2::LEFT_CENTER,
            elide(&beside, room),
            theme::semibold(12.5),
            FAINT,
        );
    }
}

fn state_mark(ui: &egui::Ui, painter: &Painter, center: Pos2, state: State) {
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
            let start = ui.input(|i| i.time) as f32 * 4.0;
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
fn summary(session: &Session) -> String {
    match session.request().map(|r| &r.ask) {
        Some(Ask::Tool { wish: w, text, .. }) => {
            format!("{}: {}", wish(w), text.lines().next().unwrap_or_default())
        }
        Some(Ask::Plan(_)) => t!("panel_view.wants_plan").into(),
        Some(Ask::Questions(list)) => list.first().map(|q| q.text.clone()).unwrap_or_default(),
        None if session.state() == State::Waiting => {
            t!("panel_view.waiting_in_terminal").to_string()
        }
        None => session.message.clone(),
    }
}

/// A measured piece of the selected row.
enum Block {
    Text(Arc<Galley>, Color32),
    /// A command or a path; with an amber edge when it is risky.
    Code(Arc<Galley>, bool),
    /// A question's options, each at its place.
    Options(Vec<(Rect, Arc<Galley>)>),
}

impl Block {
    fn height(&self) -> f32 {
        match self {
            Block::Text(galley, _) => galley.size().y,
            Block::Code(galley, _) => galley.size().y + 20.0,
            Block::Options(list) => list.iter().map(|(r, _)| r.max.y).fold(0.0, f32::max),
        }
    }

    fn paint(&self, painter: &Painter, at: Pos2, width: f32, panel: &Panel) {
        match self {
            Block::Text(galley, color) => {
                painter.galley(at, Arc::clone(galley), *color);
            }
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
            Block::Options(list) => {
                for (i, (rect, galley)) in list.iter().enumerate() {
                    let rect = rect.translate(at.to_vec2());
                    let (on, marked) = (i == panel.option, panel.marked.contains(&i));
                    let edge = if marked { GREEN } else { BORDER };
                    painter.rect(
                        rect,
                        CornerRadius::same(9),
                        if on { ACCENT } else { WELL },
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
    if let Some(talk) = &panel.talk {
        let view = talk.view();
        let (label, color) = match view.phase {
            Phase::Opening => (t!("panel_view.talk_opening"), MUTED),
            Phase::Listening => (t!("panel_view.talk_listening"), GREEN),
            Phase::Transcribing => (t!("panel_view.talk_transcribing"), CYAN),
            Phase::Ready => (t!("panel_view.talk_ready"), TEXT),
            Phase::Silent => (t!("panel_view.talk_silent"), AMBER),
            Phase::Sent => (t!("panel_view.talk_sent"), GREEN),
            Phase::Failed => (t!("panel_view.talk_failed"), AMBER),
        };
        let mut blocks = vec![text(label.into(), 14.5, color)];
        if !view.text.is_empty() {
            blocks.push(text(view.text, 16.0, TEXT));
        }
        return blocks;
    }
    let Some(request) = session.request() else {
        return if session.state() == State::Waiting {
            vec![text(
                t!("panel_view.waiting_in_terminal").into(),
                14.0,
                MUTED,
            )]
        } else if session.message.is_empty() {
            Vec::new()
        } else {
            vec![text(elide(&session.message, 300), 14.0, MUTED)]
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

fn draw_legend(painter: &Painter, footer: Rect, panel: &Panel, board: &Board) {
    let mut items: Vec<(&str, Color32, &str)> = Vec::new();
    if let Some(talk) = &panel.talk {
        let phase = talk.view().phase;
        match phase {
            Phase::Listening | Phase::Ready => {
                items.push(("A", GREEN, t!("panel_view.send")));
            }
            Phase::Failed => items.push(("A", GREEN, t!("panel_view.open_terminal"))),
            _ => {}
        }
        match phase {
            Phase::Listening => items.push(("Y", AMBER, t!("panel_view.stop"))),
            Phase::Ready | Phase::Silent => {
                items.push(("Y", AMBER, t!("panel_view.keep_talking")));
            }
            _ => {}
        }
        items.push(("B", RED, t!("panel_view.cancel")));
        legend(painter, footer, &items);
        return;
    }
    if let Some(session) = panel.session(board) {
        match session.request().map(|r| &r.ask) {
            Some(Ask::Questions(list)) => {
                items.push(("A", GREEN, t!("panel_view.choose")));
                if list.get(panel.question).is_some_and(|q| q.multi) {
                    items.push(("X", BLUE, t!("panel_view.mark")));
                }
            }
            Some(ask) => {
                let label = if ask.needs_hold() {
                    t!("panel_view.hold")
                } else {
                    t!("panel_view.approve")
                };
                items.push(("A", GREEN, label));
                items.push(("X", BLUE, t!("panel_view.reject")));
            }
            None => items.push(("A", GREEN, t!("panel_view.go"))),
        }
        items.push(("Y", AMBER, t!("panel_view.answer")));
        let others = board.waiting() > usize::from(session.state() == State::Waiting);
        if others {
            items.push(("RB", MUTED, t!("panel_view.next")));
        }
    }
    items.push(("B", RED, t!("panel_view.close")));
    legend(painter, footer, &items);
}

fn ago(ms: u64) -> String {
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
