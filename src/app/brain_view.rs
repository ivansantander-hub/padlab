//! The brain: its part of the panel, what it says over everything, and its section in the window.
//! [`crate::brain`] does the work.

use std::f32::consts::TAU;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Painter, Pos2, Rect, RichText, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2,
};

use super::panel_view::{empty, scrolled};
use super::switcher_view::{elide, legend, main_screen, overlay};
use super::{GUTTER, TesterApp, glass, place};
use crate::brain::remote::Remote;
use crate::brain::{self, About, Agent, Ask, Card, Mode, Note, Skill, State, View};
use crate::ui::theme::{
    self, AMBER, BLUE, BORDER, CYAN, FAINT, GREEN, GROUP, MUTED, PANEL_HI, RED, TEXT, accent,
};
use crate::ui::widgets::{self, arc};

type Buttons = Vec<(&'static str, Color32, &'static str)>;

const fn color(state: State) -> Color32 {
    match state {
        State::Working => CYAN,
        State::Asks => AMBER,
        State::Done => GREEN,
        State::Failed => RED,
        State::Queued | State::Stopped => MUTED,
    }
}

/// How it goes, in a word or in minutes.
fn fact(agent: &Agent) -> String {
    match agent.state {
        State::Queued => t!("brain_view.queued").into(),
        State::Working => t!("brain_view.minutes", count = agent.minutes()),
        State::Asks => t!("brain_view.asks").into(),
        State::Done => t!("brain_view.done").into(),
        State::Failed => t!("brain_view.failed").into(),
        State::Stopped => t!("brain_view.stopped").into(),
    }
}

/// What it does now, what it asks or what it answered.
fn line(agent: &Agent, ask: Option<&Ask>) -> String {
    let step = agent.steps.last().map(String::as_str);
    let said = crate::page::plain(&brain::cut(&agent.said, 300));
    let text = match (agent.state, ask) {
        (_, Some(ask)) => &ask.text,
        (State::Working, _) => step.unwrap_or(t!("brain_view.starts")),
        (State::Queued, _) => &agent.task,
        _ if agent.said.is_empty() => step.unwrap_or(&agent.task),
        _ => &said,
    };
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A small ring: it turns while the agent works.
fn mark(painter: &Painter, center: Pos2, state: State) {
    const RADIUS: f32 = 7.5;
    let stroke = |color| Stroke::new(2.4_f32, color);
    if state == State::Working {
        crate::pace::soon(crate::pace::TURNING);
        let from = painter.ctx().input(|i| i.time) as f32 * 3.0 % TAU;
        painter.circle_stroke(center, RADIUS, stroke(BORDER));
        painter.add(Shape::line(
            arc(center, RADIUS, from, from + TAU * 0.35),
            stroke(CYAN),
        ));
        return;
    }
    painter.circle_stroke(center, RADIUS, stroke(color(state)));
    if matches!(state, State::Asks | State::Done) {
        painter.circle_filled(center, 3.0, color(state));
    }
}

/// The heart of the brain: rings that turn while there is work, and rest when there is none.
fn core(painter: &Painter, center: Pos2, radius: f32, view: &View) {
    let works = view.count(State::Working) > 0;
    let tone = if view.count(State::Asks) > 0 {
        AMBER
    } else {
        CYAN
    };
    let time = if works {
        crate::pace::soon(crate::pace::TURNING);
        painter.ctx().input(|i| i.time) as f32
    } else {
        0.0
    };
    painter.circle_filled(center, radius * 0.42, tone.gamma_multiply(0.10));
    painter.circle_filled(center, radius * 0.16, tone.gamma_multiply(0.85));
    for (share, wide, turn, parts, long) in [
        (0.42, 1.5, 0.0, 1.0, 1.0),
        (0.62, 3.0, 0.9, 3.0, 0.62),
        (0.80, 2.0, -0.5, 2.0, 0.40),
        (0.98, 1.5, 0.25, 24.0, 0.35),
    ] {
        let each = TAU / parts;
        for part in 0..parts as usize {
            let from = time * turn + part as f32 * each;
            let line = arc(center, radius * share, from, from + each * long);
            let fade = if works { 0.95 } else { 0.55 } * (1.15 - share * 0.5);
            let stroke = Stroke::new(wide, tone.gamma_multiply(fade));
            painter.add(Shape::line(line, stroke));
        }
    }
}

fn summary(view: &View) -> String {
    let voice = |state| usize::from(view.voice.as_ref().is_some_and(|v| v.state == state));
    let working = view.count(State::Working) + view.count(State::Queued);
    let asking = view.count(State::Asks) + voice(State::Asks);
    let words = |key, count| crate::i18n::plural(key, count);
    match (working, asking) {
        (0, 0) => t!("brain_view.calm").into(),
        (_, 0) => words("brain_view.working", working),
        (0, _) => words("brain_view.asking", asking),
        _ => t!(
            "brain_view.both",
            working = words("brain_view.working", working),
            asking = words("brain_view.asking", asking)
        ),
    }
}

fn wrapped(
    painter: &Painter,
    at: Pos2,
    text: &str,
    font: egui::FontId,
    tone: Color32,
    room: Vec2,
) -> f32 {
    let galley = painter.layout(text.to_string(), font, tone, room.x);
    let high = galley.size().y.min(room.y);
    let clip = Rect::from_min_size(at, Vec2::new(room.x, high));
    painter
        .with_clip_rect(clip.intersect(painter.clip_rect()))
        .galley(at, galley, tone);
    high
}

// The panel.

/// How they go, at the right of the panel's header.
pub(super) fn header(painter: &Painter, right: Pos2) {
    let text = summary(&brain::view());
    let font = theme::semibold(13.0);
    painter.text(right, Align2::RIGHT_CENTER, text, font, MUTED);
}

pub(super) fn draw(ui: &Ui, painter: &Painter, list: Rect, remote: &Remote) {
    const ROW: f32 = 60.0;
    let view = brain::view();
    let agents = view.rows();
    if agents.is_empty() {
        let hint = t!("brain_view.empty_hint");
        empty(painter, list, t!("brain_view.empty"), hint);
        return;
    }
    let row = remote.row(&view);
    if remote.open {
        draw_agent(
            ui,
            painter,
            list,
            remote,
            agents[row],
            view.asks.get(&agents[row].id),
        );
        return;
    }
    let heights = vec![(0.0, ROW); agents.len()];
    scrolled(
        ui,
        painter,
        list,
        "brain",
        &heights,
        row,
        false,
        |i, rect| {
            let agent = agents[i];
            mark(
                painter,
                Pos2::new(rect.min.x + 26.0, rect.center().y),
                agent.state,
            );
            let left = Pos2::new(rect.min.x + 50.0, rect.min.y + 21.0);
            let font = theme::semibold(15.5);
            painter.text(
                left,
                Align2::LEFT_CENTER,
                elide(&agent.title, 52),
                font,
                TEXT,
            );
            let under = Pos2::new(left.x, rect.min.y + 41.0);
            let text = elide(&line(agent, view.asks.get(&agent.id)), 78);
            painter.text(
                under,
                Align2::LEFT_CENTER,
                text,
                theme::regular(13.0),
                MUTED,
            );
            let right = Pos2::new(rect.max.x - 14.0, left.y);
            let font = theme::semibold(13.0);
            painter.text(
                right,
                Align2::RIGHT_CENTER,
                fact(agent),
                font,
                color(agent.state),
            );
        },
    );
}

/// One agent: what it was asked, what it asks and what it did.
fn draw_agent(
    ui: &Ui,
    painter: &Painter,
    list: Rect,
    remote: &Remote,
    agent: &Agent,
    ask: Option<&Ask>,
) {
    let left = list.min.x + 14.0;
    let wide = list.width() - 28.0;
    mark(
        painter,
        Pos2::new(left + 10.0, list.min.y + 18.0),
        agent.state,
    );
    painter.text(
        Pos2::new(left + 30.0, list.min.y + 18.0),
        Align2::LEFT_CENTER,
        elide(&agent.title, 50),
        theme::heavy(17.0),
        TEXT,
    );
    painter.text(
        Pos2::new(left + wide, list.min.y + 18.0),
        Align2::RIGHT_CENTER,
        fact(agent),
        theme::semibold(13.0),
        color(agent.state),
    );
    let mut room = Rect::from_min_max(Pos2::new(list.min.x, list.min.y + 40.0), list.max);
    if let Some(ask) = ask {
        room.max.y = draw_question(ui, painter, room, ask, remote.at) - 8.0;
    }
    if let Some(chat) = &remote.chat {
        let (shown, works) = match &chat.reader {
            Some(reader) => (&**reader, false),
            None => (chat, agent.state == State::Working),
        };
        super::chat_view::draw_lines(ui, painter, room, shown, works);
    }
}

/// What it asks, under its conversation. Where it starts.
fn draw_question(ui: &Ui, painter: &Painter, room: Rect, ask: &Ask, at: usize) -> f32 {
    const OPTION: f32 = 38.0;
    /// It leaves as much for what was said before.
    const MOST: f32 = 0.6;
    let left = room.min.x + 14.0;
    let font = theme::semibold(16.0);
    let wide = room.width() - 28.0;
    let text = painter.layout(ask.text.clone(), font.clone(), TEXT, wide);
    let text = text.size().y.min(104.0);
    let options = OPTION * ask.options.len() as f32;
    let high = options.min(room.height() * MOST - text);
    let top = room.max.y - high - text - 12.0;
    painter.hline(
        room.x_range(),
        top - 4.0,
        Stroke::new(1.0_f32, theme::BORDER),
    );
    let size = Vec2::new(wide, text);
    wrapped(
        painter,
        Pos2::new(left, top + 4.0),
        &ask.text,
        font,
        TEXT,
        size,
    );
    let area = Rect::from_min_max(Pos2::new(room.min.x, room.max.y - high), room.max);
    let heights = vec![(0.0, OPTION); ask.options.len()];
    let at = at.min(ask.options.len().saturating_sub(1));
    scrolled(
        ui,
        painter,
        area,
        "brain-ask",
        &heights,
        at,
        false,
        |i, rect| {
            let place = Pos2::new(rect.min.x + 16.0, rect.center().y);
            let text = elide(&ask.options[i], 76);
            let font = theme::semibold(14.5);
            painter.text(place, Align2::LEFT_CENTER, text, font, TEXT);
        },
    );
    top
}

/// The last ones of a list of steps, the one being done with a ring.
fn steps(painter: &Painter, at: Pos2, list: &[String], state: State, letters: usize) {
    for (i, step) in list.iter().enumerate() {
        let center = Pos2::new(at.x + 6.0, at.y + 24.0 * i as f32);
        let now = i + 1 == list.len() && !state.is_over();
        if now {
            painter.circle_stroke(center, 4.0, Stroke::new(2.0_f32, color(state)));
        } else {
            painter.circle_filled(center, 4.0, GREEN);
        }
        let tone = if now { TEXT } else { MUTED };
        painter.text(
            center + Vec2::X * 16.0,
            Align2::LEFT_CENTER,
            elide(step, letters),
            theme::regular(13.5),
            tone,
        );
    }
}

/// What each button does now, for the panel's footer.
pub(super) fn buttons(remote: &Remote) -> Buttons {
    let view = brain::view();
    let agents = view.rows();
    let back = ("B", RED, t!("brain_view.b_back"));
    let Some(agent) = agents.get(remote.row(&view)) else {
        return vec![("A", GREEN, t!("brain_view.b_new")), back];
    };
    let ends = if agent.state.is_over() {
        t!("brain_view.b_drop")
    } else {
        t!("brain_view.b_stop")
    };
    let does = if !remote.open {
        Some(t!("brain_view.b_open"))
    } else if view.asks.contains_key(&agent.id) {
        Some(t!("brain_view.b_answer"))
    } else if matches!(agent.state, State::Stopped | State::Failed) {
        Some(t!("brain_view.b_go_on"))
    } else {
        None
    };
    let talk = if remote.open {
        t!("brain_view.b_talk")
    } else {
        t!("brain_view.b_new")
    };
    let mut items = Vec::new();
    if remote.chat.as_ref().is_some_and(|c| c.reader.is_some()) {
        return vec![("L", MUTED, t!("panel_view.scroll")), back];
    }
    if remote.open {
        items.push(("L", MUTED, t!("panel_view.scroll")));
        if view.asks.contains_key(&agent.id) {
            items.push(("→", MUTED, t!("brain_view.b_change")));
        }
    }
    items.extend(does.map(|does| ("A", GREEN, does)));
    if agent.id == brain::VOICE {
        if !remote.open {
            items.push(("Y", AMBER, talk));
        }
        items.extend([("X", BLUE, t!("brain_view.b_talk")), back]);
        return items;
    }
    items.extend([("Y", AMBER, talk), ("X", BLUE, ends)]);
    if agent.state.is_over() && agent.learns.is_none() && agent.session.is_some() {
        items.push(("LT+MENU", MUTED, t!("brain_view.b_move")));
    }
    items.push(back);
    items
}

// Over everything.

pub(super) fn show_card(ctx: &egui::Context, card: &Card) {
    match card {
        Card::Ask {
            title, ask, ready, ..
        } => show_ask(ctx, title, ask, *ready),
        Card::News => show_news(ctx),
    }
}

fn show_ask(ctx: &egui::Context, title: &str, ask: &Ask, ready: bool) {
    const WIDE: f32 = 680.0;
    crate::pace::soon(std::time::Duration::from_millis(200));
    let layout =
        |text: &str, font, wrap| ctx.fonts_mut(|f| f.layout(text.to_string(), font, TEXT, wrap));
    let text = layout(&ask.text, theme::semibold(17.0), WIDE - 40.0);
    let options: Vec<_> = ask
        .options
        .iter()
        .map(|o| layout(&elide(o, 60), theme::semibold(14.0), f32::INFINITY))
        .collect();
    // As many lines of options as they need.
    let mut places = Vec::new();
    let (mut x, mut y) = (0.0, 0.0);
    for option in &options {
        let wide = option.size().x + 32.0;
        if x > 0.0 && x + wide > WIDE - 40.0 {
            (x, y) = (0.0, y + 42.0);
        }
        places.push((Vec2::new(x, y), Vec2::new(wide, 34.0)));
        x += wide + 8.0;
    }
    let head = 44.0 + text.size().y;
    let size = Vec2::new(WIDE, head + 14.0 + y + 34.0 + 56.0);
    let monitor = main_screen(ctx);
    let position = Pos2::new((monitor.x - size.x) / 2.0, monitor.y - size.y - 110.0);
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("brain-ask"),
        overlay(t!("brain_view.card_title"), position, size),
        |ctx, _| {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(position));
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
                .show(ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    let painter = ui.painter_at(rect);
                    glass::card(ui, rect.shrink(1.0), 16.0, 1.0);
                    mark(&painter, rect.min + Vec2::new(28.0, 24.0), State::Asks);
                    painter.text(
                        rect.min + Vec2::new(46.0, 24.0),
                        Align2::LEFT_CENTER,
                        elide(title, 60),
                        theme::semibold(13.0),
                        MUTED,
                    );
                    painter.galley(rect.min + Vec2::new(20.0, 42.0), text.clone(), TEXT);
                    let from = rect.min + Vec2::new(20.0, head + 14.0);
                    for (i, (place, size)) in places.iter().enumerate() {
                        let cap = Rect::from_min_size(from + *place, *size);
                        let on = i == ask.at;
                        let fill = if on { accent() } else { PANEL_HI };
                        painter.rect_filled(cap, 17.0, fill);
                        let at = cap.center() - options[i].size() / 2.0;
                        let tone = if on { Color32::WHITE } else { TEXT };
                        painter.galley_with_override_text_color(at, options[i].clone(), tone);
                    }
                    if ready {
                        let foot =
                            Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - 50.0), rect.max);
                        let keys = [
                            ("A", GREEN, t!("brain_view.b_choose")),
                            ("→", MUTED, t!("brain_view.b_change")),
                            ("X", BLUE, t!("brain_view.b_voice")),
                            ("B", RED, t!("brain_view.b_no")),
                        ];
                        legend(&painter, foot, &keys);
                    }
                });
        },
    );
}

/// How the agents go, in a corner and out of the way.
fn show_news(ctx: &egui::Context) {
    const ROW: f32 = 46.0;
    const MOST: usize = 4;
    crate::pace::soon(std::time::Duration::from_millis(250));
    let view = brain::view();
    let recent = |a: &&Agent| a.ended.is_none_or(|at| brain::now() - at < 12);
    let agents: Vec<&Agent> = view
        .agents()
        .into_iter()
        .filter(recent)
        .take(MOST)
        .collect();
    if agents.is_empty() {
        return;
    }
    let size = Vec2::new(360.0, ROW * agents.len() as f32 + 18.0);
    let monitor = main_screen(ctx);
    let position = Pos2::new(monitor.x - size.x - 18.0, 40.0);
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("brain-news"),
        overlay(t!("brain_view.card_title"), position, size),
        |ctx, _| {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
                .show(ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    let painter = ui.painter_at(rect);
                    glass::card(ui, rect.shrink(1.0), 16.0, 1.0);
                    for (i, agent) in agents.iter().enumerate() {
                        let top = rect.min.y + 9.0 + ROW * i as f32;
                        mark(
                            &painter,
                            Pos2::new(rect.min.x + 28.0, top + ROW / 2.0),
                            agent.state,
                        );
                        let left = Pos2::new(rect.min.x + 50.0, top + 15.0);
                        let font = theme::semibold(14.0);
                        painter.text(
                            left,
                            Align2::LEFT_CENTER,
                            elide(&agent.title, 36),
                            font,
                            TEXT,
                        );
                        let text = elide(&line(agent, view.asks.get(&agent.id)), 46);
                        let under = left + Vec2::Y * 17.0;
                        painter.text(
                            under,
                            Align2::LEFT_CENTER,
                            text,
                            theme::regular(12.5),
                            MUTED,
                        );
                    }
                });
        },
    );
}

// The window.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Part {
    #[default]
    Now,
    Skills,
    Memory,
    Settings,
}

impl Part {
    const ALL: [Self; 4] = [Self::Now, Self::Skills, Self::Memory, Self::Settings];

    fn name(self) -> &'static str {
        match self {
            Self::Now => t!("brain_view.now"),
            Self::Skills => t!("brain_view.skills"),
            Self::Memory => t!("brain_view.memory"),
            Self::Settings => t!("brain_view.settings"),
        }
    }

    fn from_flag(flag: &str) -> Self {
        match flag {
            "skills" | "teach" => Self::Skills,
            "memory" => Self::Memory,
            "settings" => Self::Settings,
            _ => Self::Now,
        }
    }
}

/// What is chosen and written in the section.
#[derive(Default)]
pub(super) struct Desk {
    part: Part,
    agent: Option<u64>,
    skill: Option<String>,
    /// The page to add a skill, with the ones your Claude has.
    teaches: bool,
    others: Option<Vec<Skill>>,
    taught: bool,
    app: String,
    words: String,
    /// The rules of a skill while they are being written.
    rules: Option<(String, String)>,
    private: Option<String>,
}

impl Desk {
    /// Open at a part, for the previews (`--brain=skills`).
    pub(super) fn at(flag: &str) -> Self {
        Self {
            part: Part::from_flag(flag),
            teaches: flag == "teach",
            // One that was taught, in the samples.
            skill: (flag == "skills").then(|| "premiere".into()),
            ..Self::default()
        }
    }
}

fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::heavy(19.0)).color(TEXT));
}

fn small(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::regular(13.0)).color(MUTED));
}

fn told(ui: &mut Ui, text: &str) {
    ui.add_space(12.0);
    ui.label(RichText::new(text).font(theme::semibold(12.5)).color(FAINT));
}

fn field(ui: &mut Ui, text: &mut String, hint: &str, wide: f32) -> egui::Response {
    ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(hint)
            .font(theme::regular(14.0))
            .desired_width(wide)
            .margin(egui::Margin::symmetric(10, 8)),
    )
}

fn entered(ui: &Ui, field: &egui::Response) -> bool {
    field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

/// A row that can be clicked, with a frame when it is chosen.
fn tile(ui: &Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug, on: bool) -> bool {
    let answer = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    let fill = if on || answer.hovered() {
        PANEL_HI
    } else {
        GROUP
    };
    ui.painter().rect_filled(rect, CornerRadius::same(12), fill);
    if on {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(12),
            Stroke::new(1.0_f32, accent()),
            StrokeKind::Inside,
        );
    }
    answer
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

impl TesterApp {
    /// The four parts, next to the section's name.
    fn brain_parts(&mut self, ui: &mut Ui, at: Rect) {
        let names = Part::ALL.map(Part::name);
        let chosen = Part::ALL.iter().position(|p| *p == self.desk.part);
        place(ui, at, |ui| {
            let chosen = widgets::segmented(ui, &names, chosen.unwrap_or_default(), at.width());
            if let Some(part) = chosen {
                (self.desk.part, self.desk.teaches) = (Part::ALL[part], false);
            }
        });
    }

    pub(super) fn brain_view(&mut self, ui: &mut Ui, area: Rect) {
        const PARTS: Vec2 = Vec2::new(420.0, 32.0);
        self.brain_parts(ui, Rect::from_min_size(area.min, PARTS));
        let area = area.with_min_y(area.min.y + PARTS.y + GUTTER);
        match self.desk.part {
            Part::Now => self.now_part(ui, area),
            Part::Skills if self.desk.teaches => self.teach_part(ui, area),
            Part::Skills => self.skills_part(ui, area),
            Part::Memory => memory_part(ui, area),
            Part::Settings => self.voice_view(ui, area),
        }
    }

    fn now_part(&mut self, ui: &mut Ui, area: Rect) {
        let view = brain::view();
        let top_h = 160.0;
        let top = Rect::from_min_size(area.min, Vec2::new(area.width(), top_h));
        place(ui, top, |ui| {
            widgets::card(ui, top.size(), "", |ui| {
                let rect = ui.max_rect();
                let center = Pos2::new(rect.min.x + 62.0, top.center().y);
                core(ui.painter(), center, 58.0, &view);
                let beside =
                    Rect::from_min_max(Pos2::new(rect.min.x + 150.0, top.min.y + 36.0), rect.max);
                place(ui, beside, |ui| {
                    ui.label(
                        RichText::new(summary(&view))
                            .font(theme::heavy(22.0))
                            .color(TEXT),
                    );
                    ui.add_space(4.0);
                    small(ui, t!("brain_view.about"));
                });
                let keys = Rect::from_min_size(
                    Pos2::new(beside.min.x - 12.0, top.max.y - 54.0),
                    Vec2::new(390.0, 40.0),
                );
                legend(
                    ui.painter(),
                    keys,
                    &[
                        ("X", BLUE, t!("brain_view.ask")),
                        ("LB LB", MUTED, t!("brain_view.see")),
                        ("B", RED, t!("brain_view.stop")),
                    ],
                );
            });
        });
        let rest = area.height() - top_h - GUTTER;
        let wide = (area.width() - GUTTER) * 0.58;
        let y = top.max.y + GUTTER;
        let left = Rect::from_min_size(Pos2::new(area.min.x, y), Vec2::new(wide, rest));
        let right = Rect::from_min_max(Pos2::new(left.max.x + GUTTER, y), area.max);
        let agents = view.agents();
        let chosen = agents.iter().find(|a| Some(a.id) == self.desk.agent);
        let chosen = chosen.or_else(|| agents.first()).copied();
        place(ui, left, |ui| {
            widgets::card(ui, left.size(), t!("brain_view.agents"), |ui| {
                if agents.is_empty() {
                    ui.add_space(6.0);
                    small(ui, t!("brain_view.empty_hint"));
                }
                egui::ScrollArea::vertical()
                    .id_salt("agents")
                    .show(ui, |ui| {
                        for agent in &agents {
                            let on = chosen.is_some_and(|c| c.id == agent.id);
                            if agent_tile(ui, agent, &view, on) {
                                self.desk.agent = Some(agent.id);
                            }
                        }
                    });
            });
        });
        let Some(agent) = chosen else { return };
        place(ui, right, |ui| {
            widgets::card(ui, right.size(), "", |ui| {
                self.agent_card(ui, agent, view.asks.get(&agent.id));
            });
        });
    }

    fn agent_card(&mut self, ui: &mut Ui, agent: &Agent, ask: Option<&Ask>) {
        let id = agent.id;
        let bottom = ui.max_rect().max.y;
        title(ui, &agent.title);
        ui.add_space(2.0);
        if agent.task != agent.title {
            small(ui, &elide(&agent.task, 260));
        }
        if let Some(ask) = ask {
            ui.add_space(12.0);
            ui.label(
                RichText::new(&ask.text)
                    .font(theme::semibold(15.0))
                    .color(TEXT),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for (i, option) in ask.options.iter().enumerate() {
                    let text = elide(option, 44);
                    let wide = 34.0 + 7.6 * text.chars().count() as f32;
                    if widgets::ghost_button(ui, &text, Vec2::new(wide, 32.0)).clicked() {
                        brain::answer(id, i);
                    }
                }
            });
        }
        egui::ScrollArea::vertical()
            .id_salt("agent")
            .max_height(bottom - ui.cursor().min.y - 100.0)
            .show(ui, |ui| {
                if !agent.said.is_empty() && ask.is_none() {
                    told(ui, t!("brain_view.answer"));
                    let said =
                        RichText::new(crate::page::plain(&agent.said)).font(theme::regular(14.0));
                    ui.add(egui::Label::new(said.color(TEXT)).selectable(true));
                }
                if !agent.steps.is_empty() {
                    told(ui, t!("brain_view.steps"));
                    ui.add_space(4.0);
                    let last = &agent.steps[agent.steps.len().saturating_sub(14)..];
                    let size = Vec2::new(ui.available_width(), 24.0 * last.len() as f32);
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    let from = rect.min + Vec2::new(0.0, 12.0);
                    steps(ui.painter(), from, last, agent.state, 54);
                }
            });
        let foot = Rect::from_min_max(
            Pos2::new(ui.max_rect().min.x, bottom - 84.0),
            Pos2::new(ui.max_rect().max.x, bottom),
        );
        place(ui, foot, |ui| {
            ui.horizontal(|ui| {
                let wide = foot.width() - 130.0;
                let line = field(ui, &mut self.desk.words, t!("brain_view.tell"), wide);
                let enter = entered(ui, &line);
                let size = Vec2::new(90.0, 32.0);
                let send = widgets::primary_button(ui, t!("brain_view.send"), size, accent());
                if (send.clicked() || enter) && !self.desk.words.trim().is_empty() {
                    brain::reply(id, &std::mem::take(&mut self.desk.words));
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let size = Vec2::new(110.0, 32.0);
                if matches!(agent.state, State::Stopped | State::Failed)
                    && widgets::ghost_button(ui, t!("brain_view.b_go_on"), size).clicked()
                {
                    brain::go_on(id);
                }
                if agent.state.is_over() {
                    if widgets::ghost_button(ui, t!("brain_view.b_drop"), size).clicked() {
                        brain::dismiss(id);
                    }
                } else if widgets::ghost_button(ui, t!("brain_view.b_stop"), size).clicked() {
                    brain::stop(id);
                }
            });
        });
    }

    fn skills_part(&mut self, ui: &mut Ui, area: Rect) {
        const TILE: f32 = 84.0;
        let view = brain::view();
        let top_h = 92.0;
        let top = Rect::from_min_size(area.min, Vec2::new(area.width(), top_h));
        place(ui, top, |ui| {
            widgets::card(ui, top.size(), "", |ui| {
                title(ui, t!("brain_view.skills_title"));
                small(ui, t!("brain_view.skills_about"));
                let size = Vec2::new(170.0, 38.0);
                let at = Pos2::new(top.max.x - 18.0 - size.x, top.center().y - size.y / 2.0);
                place(ui, Rect::from_min_size(at, size), |ui| {
                    if widgets::primary_button(ui, t!("brain_view.new"), size, accent()).clicked() {
                        (self.desk.teaches, self.desk.taught) = (true, false);
                        self.desk.others = None;
                    }
                });
            });
        });
        let skills = &view.saved.skills;
        let chosen = skills
            .iter()
            .find(|s| Some(&s.id) == self.desk.skill.as_ref());
        let chosen = chosen.or_else(|| skills.first());
        let y = top.max.y + GUTTER;
        let wide = (area.width() - GUTTER) * 0.58;
        let left = Rect::from_min_size(Pos2::new(area.min.x, y), Vec2::new(wide, area.max.y - y));
        place(ui, left, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("skills")
                .show(ui, |ui| {
                    let half = (wide - GUTTER) / 2.0;
                    let rows = skills.len().div_ceil(2) as f32;
                    let size = Vec2::new(wide, rows * (TILE + GUTTER));
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    for (i, skill) in skills.iter().enumerate() {
                        let at = Vec2::new(
                            (i % 2) as f32 * (half + GUTTER),
                            (i / 2) as f32 * (TILE + GUTTER),
                        );
                        let rect = Rect::from_min_size(rect.min + at, Vec2::new(half, TILE));
                        let on = chosen.is_some_and(|c| c.id == skill.id);
                        if tile(ui, rect, ("skill", &skill.id), on) {
                            self.desk.skill = Some(skill.id.clone());
                        }
                        skill_tile(ui.painter(), rect, skill);
                    }
                });
        });
        let Some(skill) = chosen else { return };
        let right = Rect::from_min_max(Pos2::new(left.max.x + GUTTER, y), area.max);
        place(ui, right, |ui| {
            widgets::card(ui, right.size(), "", |ui| self.skill_card(ui, skill));
        });
    }

    fn skill_card(&mut self, ui: &mut Ui, skill: &Skill) {
        title(ui, skill.name());
        ui.add_space(2.0);
        small(ui, skill.about());
        told(ui, t!("brain_view.how"));
        let text = |ui: &mut Ui, text: &str| {
            ui.label(RichText::new(text).font(theme::semibold(13.5)).color(TEXT));
        };
        if skill.is_own() {
            text(ui, t!("brain_view.own"));
            return;
        }
        if !skill.window.is_empty() {
            text(ui, t!("brain_view.in_window"));
        }
        if skill.way != brain::Way::Screen || skill.window.is_empty() {
            text(ui, skill.way.text());
        }
        if skill.needs_you {
            small(ui, t!("brain_view.needs_you"));
        }
        told(ui, t!("brain_view.rules"));
        ui.add_space(4.0);
        let kept = self.desk.rules.take().filter(|(id, _)| *id == skill.id);
        let mut rules = kept.map_or_else(|| skill.rules.clone(), |(_, rules)| rules);
        let wide = ui.available_width() - 24.0;
        let line = ui.add(
            egui::TextEdit::multiline(&mut rules)
                .hint_text(t!("brain_view.rules_hint"))
                .font(theme::regular(14.0))
                .desired_rows(3)
                .desired_width(wide)
                .margin(egui::Margin::symmetric(10, 8)),
        );
        if line.lost_focus() && rules != skill.rules {
            brain::set_skill(Skill {
                rules: rules.trim().chars().take(600).collect(),
                ..skill.clone()
            });
        } else if line.has_focus() {
            self.desk.rules = Some((skill.id.clone(), rules));
        }
        told(ui, t!("brain_view.permission"));
        ui.add_space(4.0);
        let names = Mode::ALL.map(Mode::name);
        let at = Mode::ALL.iter().position(|m| *m == skill.mode);
        if let Some(mode) = widgets::segmented(ui, &names, at.unwrap_or_default(), 300.0) {
            brain::set_skill(Skill {
                mode: Mode::ALL[mode],
                ..skill.clone()
            });
        }
        ui.add_space(6.0);
        small(
            ui,
            match skill.mode {
                Mode::Look => t!("brain_view.permission_look"),
                Mode::Ask => t!("brain_view.permission_ask"),
                Mode::Act => t!("brain_view.permission_act"),
            },
        );
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            let size = Vec2::new(110.0, 34.0);
            let label = if skill.on {
                t!("brain_view.turn_off")
            } else {
                t!("brain_view.turn_on")
            };
            if widgets::ghost_button(ui, label, size).clicked() {
                brain::set_skill(Skill {
                    on: !skill.on,
                    ..skill.clone()
                });
            }
            if !skill.is_first()
                && widgets::ghost_button(ui, t!("brain_view.remove"), size).clicked()
            {
                brain::drop_skill(&skill.id);
            }
        });
        // One that came from a lesson, and not one that your Claude has.
        if !skill.is_first() && !skill.guide.contains("with the Skill tool") {
            ui.add_space(8.0);
            let size = Vec2::new(228.0, 34.0);
            let again = widgets::ghost_button(ui, t!("brain_view.learn_again"), size);
            if again.clicked() {
                brain::learn(&skill.name, skill.places.last().map(String::as_str));
            }
        }
    }

    fn teach_part(&mut self, ui: &mut Ui, area: Rect) {
        let top = Rect::from_min_size(area.min, Vec2::new(area.width(), 188.0));
        place(ui, top, |ui| {
            widgets::card(ui, top.size(), "", |ui| {
                title(ui, t!("brain_view.teach"));
                ui.add_space(2.0);
                small(ui, t!("brain_view.teach_about"));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let hint = t!("brain_view.teach_field");
                    let line = field(ui, &mut self.desk.app, hint, 360.0);
                    let enter = entered(ui, &line);
                    let size = Vec2::new(120.0, 34.0);
                    let teach = t!("brain_view.teach_button");
                    let learn = widgets::primary_button(ui, teach, size, accent()).clicked();
                    if (learn || enter) && !self.desk.app.trim().is_empty() {
                        brain::learn(&std::mem::take(&mut self.desk.app), None);
                        self.desk.taught = true;
                    }
                    if widgets::ghost_button(ui, t!("brain_view.close"), size).clicked() {
                        self.desk.teaches = false;
                    }
                });
                if self.desk.taught {
                    ui.add_space(8.0);
                    let text = RichText::new(t!("brain_view.teaching"));
                    ui.label(text.font(theme::semibold(13.0)).color(CYAN));
                }
            });
        });
        let rest = Rect::from_min_max(Pos2::new(area.min.x, top.max.y + GUTTER), area.max);
        let demo = self.demo.is_some();
        let others = self.desk.others.get_or_insert_with(|| {
            if demo {
                return Vec::new();
            }
            brain::skills::others(&brain::view().saved)
        });
        let mut brought = None;
        place(ui, rest, |ui| {
            widgets::card(ui, rest.size(), t!("brain_view.bring"), |ui| {
                if others.is_empty() {
                    small(ui, t!("brain_view.bring_none"));
                }
                egui::ScrollArea::vertical()
                    .id_salt("others")
                    .show(ui, |ui| {
                        for (i, skill) in others.iter().enumerate() {
                            let size = Vec2::new(ui.available_width() - 14.0, 52.0);
                            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                            two_lines(ui.painter(), rect, &skill.name, &skill.about, 110);
                            let size = Vec2::new(84.0, 30.0);
                            let at = Pos2::new(rect.max.x - size.x, rect.center().y - size.y / 2.0);
                            place(ui, Rect::from_min_size(at, size), |ui| {
                                let label = t!("brain_view.bring_button");
                                if widgets::ghost_button(ui, label, size).clicked() {
                                    brought = Some(i);
                                }
                            });
                            rule(ui.painter(), rect);
                        }
                    });
            });
        });
        if let Some(at) = brought {
            let skill = others.remove(at);
            self.desk.skill = Some(skill.id.clone());
            brain::bring(skill);
        }
    }

    /// The brain's own settings, next to the ones of the voice.
    pub(super) fn brain_settings(&mut self, ui: &mut Ui) {
        let saved = brain::view().saved;
        let name = |ui: &mut Ui, name: &str, about: &str| {
            ui.label(RichText::new(name).font(theme::semibold(13.5)).color(TEXT));
            widgets::faint_text(ui, about);
        };
        ui.horizontal(|ui| {
            let wide = (ui.available_width() - 236.0).max(120.0);
            ui.vertical(|ui| {
                ui.set_width(wide);
                name(ui, t!("brain_view.most"), t!("brain_view.most_about"));
            });
            let chosen = saved.most.saturating_sub(1);
            let counts = ["1", "2", "3", "4", "5"];
            if let Some(most) = widgets::segmented(ui, &counts, chosen, 200.0) {
                brain::set_most(most + 1);
            }
        });
        ui.add_space(8.0);
        self.speech_settings(ui);
        ui.add_space(8.0);
        name(ui, t!("brain_view.private"), t!("brain_view.private_about"));
        ui.add_space(4.0);
        let mut words = self.desk.private.take();
        let mut text = words.take().unwrap_or_else(|| saved.private.join(", "));
        let wide = ui.available_width() - 24.0;
        let line = field(ui, &mut text, t!("brain_view.private_hint"), wide);
        if line.lost_focus() {
            let words = text.split(',').map(str::trim).filter(|w| !w.is_empty());
            brain::set_private(words.map(str::to_string).collect());
        } else if line.has_focus() {
            self.desk.private = Some(text);
        }
        ui.add_space(8.0);
        name(ui, t!("brain_view.words"), t!("brain_view.words_about"));
        ui.add_space(4.0);
        if let Ok(mut config) = self.controller.config.lock() {
            let line = field(
                ui,
                &mut config.dictation_words,
                t!("brain_view.words_hint"),
                wide,
            );
            if line.lost_focus() && self.demo.is_none() {
                config.save();
            }
        }
        ui.add_space(8.0);
        name(ui, t!("brain_view.always"), t!("brain_view.always_about"));
    }
}

fn rule(painter: &Painter, rect: Rect) {
    let line = [rect.left_bottom(), rect.right_bottom()];
    painter.line_segment(line, Stroke::new(1.0_f32, BORDER));
}

fn two_lines(painter: &Painter, rect: Rect, name: &str, about: &str, letters: usize) {
    let left = Pos2::new(rect.min.x, rect.center().y - 9.0);
    painter.text(left, Align2::LEFT_CENTER, name, theme::semibold(14.0), TEXT);
    let under = left + Vec2::Y * 18.0;
    let about = elide(about, letters);
    painter.text(
        under,
        Align2::LEFT_CENTER,
        about,
        theme::regular(13.0),
        MUTED,
    );
}

fn agent_tile(ui: &mut Ui, agent: &Agent, view: &View, on: bool) -> bool {
    let size = Vec2::new(ui.available_width() - 14.0, 84.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let clicked = tile(ui, rect, ("agent", agent.id), on);
    let painter = ui.painter();
    mark(
        painter,
        Pos2::new(rect.min.x + 26.0, rect.center().y),
        agent.state,
    );
    let left = Pos2::new(rect.min.x + 52.0, rect.min.y + 18.0);
    let font = theme::semibold(14.5);
    painter.text(
        left,
        Align2::LEFT_CENTER,
        elide(&agent.title, 48),
        font,
        TEXT,
    );
    let text = elide(&line(agent, view.asks.get(&agent.id)), 72);
    let under = left + Vec2::Y * 19.0;
    painter.text(
        under,
        Align2::LEFT_CENTER,
        text,
        theme::regular(13.0),
        MUTED,
    );
    let mut x = left.x;
    for skill in agent.skills.iter().take(4) {
        let Some(skill) = view.saved.skill(skill) else {
            continue;
        };
        let name = painter.layout_no_wrap(skill.name().into(), theme::semibold(11.5), TEXT);
        let cap = Rect::from_min_size(
            Pos2::new(x, rect.max.y - 30.0),
            Vec2::new(name.size().x + 16.0, 20.0),
        );
        painter.rect_filled(cap, 10.0, PANEL_HI);
        painter.galley(cap.center() - name.size() / 2.0, name, TEXT);
        x = cap.max.x + 6.0;
    }
    let right = Pos2::new(rect.max.x - 14.0, rect.center().y);
    let font = theme::semibold(12.5);
    painter.text(
        right,
        Align2::RIGHT_CENTER,
        fact(agent),
        font,
        color(agent.state),
    );
    ui.add_space(2.0);
    clicked
}

fn skill_tile(painter: &Painter, rect: Rect, skill: &Skill) {
    let inner = rect.shrink2(Vec2::new(14.0, 0.0));
    let left = Pos2::new(inner.min.x, inner.min.y + 24.0);
    let tone = if skill.on { TEXT } else { MUTED };
    let font = theme::semibold(14.5);
    painter.text(
        left,
        Align2::LEFT_CENTER,
        elide(skill.name(), 24),
        font,
        tone,
    );
    wrapped(
        painter,
        left + Vec2::Y * 14.0,
        skill.about(),
        theme::regular(13.0),
        MUTED,
        Vec2::new(inner.width(), 34.0),
    );
    let (word, tone) = if skill.on {
        (t!("brain_view.on"), GREEN)
    } else {
        (t!("brain_view.off"), MUTED)
    };
    let right = Pos2::new(inner.max.x, left.y);
    painter.text(
        right,
        Align2::RIGHT_CENTER,
        word,
        theme::semibold(12.5),
        tone,
    );
}

/// What it remembers, in four cards, each thing with a way to forget it.
fn memory_part(ui: &mut Ui, area: Rect) {
    let notes = brain::view().saved.notes;
    let half = (area.size() - Vec2::splat(GUTTER)) / 2.0;
    let card = |i: usize| {
        let step = Vec2::new((i % 2) as f32, (i / 2) as f32) * (half + Vec2::splat(GUTTER));
        Rect::from_min_size(area.min + step, half)
    };
    let kinds = [
        (About::You, t!("brain_view.you"), t!("brain_view.you_about")),
        (
            About::Place,
            t!("brain_view.places"),
            t!("brain_view.places_about"),
        ),
        (
            About::Recipe,
            t!("brain_view.recipes"),
            t!("brain_view.recipes_about"),
        ),
    ];
    for (i, (about, name, hint)) in kinds.into_iter().enumerate() {
        let rect = card(i);
        let own: Vec<&Note> = notes.iter().filter(|n| n.about == about).collect();
        place(ui, rect, |ui| {
            widgets::card(ui, rect.size(), name, |ui| {
                small(ui, hint);
                ui.add_space(6.0);
                if own.is_empty() {
                    widgets::faint_text(ui, t!("brain_view.nothing"));
                }
                egui::ScrollArea::vertical().id_salt(name).show(ui, |ui| {
                    for note in own.iter().rev() {
                        if note_row(ui, note) {
                            brain::forget(note.id);
                        }
                    }
                });
            });
        });
    }
    let rect = card(3);
    place(ui, rect, |ui| {
        widgets::card(ui, rect.size(), t!("brain_view.diary"), |ui| {
            small(ui, t!("brain_view.diary_about"));
            ui.add_space(6.0);
            let last = crate::measure::last(((rect.height() - 160.0) / 46.0).max(1.0) as usize);
            if last.is_empty() {
                widgets::faint_text(ui, t!("brain_view.nothing_done"));
                return;
            }
            for entry in last {
                let size = Vec2::new(ui.available_width(), 40.0);
                let (row, _) = ui.allocate_exact_size(size, Sense::hover());
                let words = elide(&entry.words, 60);
                two_lines(ui.painter(), row, &words, &entry.result, 74);
            }
            ui.add_space(4.0);
            let size = Vec2::new(140.0, 30.0);
            if widgets::ghost_button(ui, t!("brain_view.forget_all"), size).clicked() {
                let _ = crate::measure::erase();
                let _ = crate::conversation::erase();
            }
        });
    });
}

fn note_row(ui: &mut Ui, note: &Note) -> bool {
    let size = Vec2::new(ui.available_width() - 14.0, 38.0);
    let (row, _) = ui.allocate_exact_size(size, Sense::hover());
    let middle = Pos2::new(row.min.x, row.center().y);
    let text = elide(&note.text, 62);
    ui.painter().text(
        middle,
        Align2::LEFT_CENTER,
        text,
        theme::semibold(13.5),
        TEXT,
    );
    let right = Pos2::new(row.max.x, middle.y);
    let label = t!("brain_view.forget");
    let font = theme::semibold(12.5);
    let word = ui
        .painter()
        .text(right, Align2::RIGHT_CENTER, label, font, RED);
    rule(ui.painter(), row);
    let area = word.expand(8.0);
    let answer = ui.interact(
        area,
        ui.scope_id().with(("forget", note.id)),
        Sense::click(),
    );
    answer
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}
