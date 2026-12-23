//! The text of a conversation as it was meant: titles, lists, tables, code and pictures, with the
//! link, code or picture in focus marked; and a picture over the whole screen.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Galley, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2,
};

use super::panel_view::{ago, empty, state_mark};
use super::pictures::{self, Picture};
use super::switcher_view::{elide, glide, legend};
use crate::changes::{Mark, Row};
use crate::page::{Block, Message, Page, Span, Who};
use crate::panel::{Chat, Viewer, page_id};
use crate::sessions::State;
use crate::steps::{Did, Step, Went};
use crate::subagents::{self, Agent};
use crate::ui::theme::{
    self, AMBER, BORDER, CYAN, FAINT, GREEN, MUTED, PANEL, PANEL_HI, RED, TEXT, WELL, accent,
};

const BODY: f32 = 14.5;
/// Between two messages, and between two blocks of one.
const APART: f32 = 16.0;
const BLOCKS: f32 = 10.0;
/// How big a picture is in the conversation.
const PICTURE: Vec2 = Vec2::new(190.0, 119.0);
const ROUND: CornerRadius = CornerRadius::same(10);
const SQUARE: CornerRadius = CornerRadius::ZERO;

enum Ink {
    Text(Pos2, Arc<Galley>, Color32),
    Box(Rect, CornerRadius, Color32, Color32),
    Picture(Rect, PathBuf),
    State(Pos2, subagents::State),
}

/// A message ready to paint, from its own corner.
#[derive(Default)]
pub(super) struct Sheet {
    inks: Vec<Ink>,
    /// Where each thing is, piece by piece.
    things: Vec<(usize, Rect)>,
    width: f32,
    pub(super) height: f32,
    /// The most rows a text takes, if there is a limit.
    rows: Option<usize>,
}

impl Sheet {
    fn text(&mut self, painter: &Painter, at: Pos2, job: Job, color: Color32) -> Vec2 {
        let mut layout = job.job;
        layout.wrap.max_rows = self.rows.unwrap_or(usize::MAX);
        let galley = painter.layout_job(layout);
        for (thing, range) in job.links {
            for rect in places(&galley, &range) {
                self.things.push((thing, rect.translate(at.to_vec2())));
            }
        }
        let size = galley.size();
        self.width = self.width.max(at.x + size.x);
        self.inks.push(Ink::Text(at, galley, color));
        size
    }

    fn block(&mut self, painter: &Painter, block: &Block, page: &Page, look: Look) {
        let (width, y) = (look.width, self.height);
        match block {
            Block::Text(text) => {
                let job = job(text, look.size, look.color, width);
                self.height += self.text(painter, Pos2::new(0.0, y), job, look.color).y;
            }
            Block::Heading(level, text) => {
                let size = match level {
                    1 => 20.0,
                    2 => 17.5,
                    _ => 15.5,
                };
                let bold = |s: &Span| Span {
                    bold: true,
                    ..s.clone()
                };
                let text: Vec<Span> = text.iter().map(bold).collect();
                // Closer to what it names than to what came before.
                let y = if y > 0.0 { y + 6.0 } else { y };
                let job = job(&text, size, TEXT, width);
                self.height = y + self.text(painter, Pos2::new(0.0, y), job, TEXT).y - 2.0;
            }
            Block::Item { depth, mark, text } => {
                let x = (*depth as f32 - 1.0) * 20.0;
                let bullet = painter.layout_no_wrap(mark.clone(), theme::semibold(BODY), MUTED);
                let left = x + 20.0_f32.max(bullet.size().x + 7.0);
                self.inks.push(Ink::Text(Pos2::new(x, y), bullet, MUTED));
                let job = job(text, look.size, look.color, width - left);
                self.height += self.text(painter, Pos2::new(left, y), job, look.color).y;
            }
            Block::Quote(text) => {
                let job = job(text, look.size, MUTED, width - 16.0);
                let size = self.text(painter, Pos2::new(16.0, y), job, MUTED);
                let bar = Rect::from_min_size(Pos2::new(2.0, y), Vec2::new(3.0, size.y));
                self.inks
                    .push(Ink::Box(bar, SQUARE, FAINT, Color32::TRANSPARENT));
                self.height += size.y;
            }
            Block::Code {
                language,
                text,
                thing,
            } => {
                let name = match &**language {
                    "" => t!("panel_view.code_name"),
                    name => name,
                };
                let code = painter.layout(text.clone(), theme::mono(13.0), TEXT, width - 28.0);
                let size = Vec2::new(width, code.size().y + 44.0);
                let rect = Rect::from_min_size(Pos2::new(0.0, y), size);
                self.inks.push(Ink::Box(rect, ROUND, WELL, BORDER));
                let name = painter.layout_no_wrap(elide(name, 40), theme::semibold(11.5), MUTED);
                let corner = Pos2::new(14.0, y + 9.0);
                self.inks.push(Ink::Text(corner, name, MUTED));
                let corner = Pos2::new(14.0, y + 32.0);
                self.inks.push(Ink::Text(corner, code, TEXT));
                self.things.push((*thing, rect));
                self.width = width;
                self.height += size.y;
            }
            Block::Lines(text) => {
                let code = painter.layout(text.clone(), theme::mono(13.0), TEXT, width);
                self.height += code.size().y;
                self.inks.push(Ink::Text(Pos2::new(0.0, y), code, TEXT));
            }
            Block::Agent(agent, thing) => self.agent(painter, agent, *thing, width),
            Block::More(count) => {
                let text = crate::i18n::plural("panel_view.more_agents", *count);
                let more = painter.layout_no_wrap(text, theme::regular(12.5), MUTED);
                self.height += more.size().y;
                self.inks.push(Ink::Text(Pos2::new(14.0, y), more, MUTED));
            }
            Block::Table(rows) => self.table(painter, rows, width),
            Block::Steps(steps, thing) => self.steps(painter, steps, *thing, width),
            Block::Diff(rows, thing) => self.diff(painter, rows, *thing, width),
            Block::File {
                path,
                added,
                removed,
                note,
            } => {
                let mut x = 0.0;
                let mut tall = 0.0_f32;
                for (text, font, color) in counted(path, *added, *removed, note, 15.0) {
                    let galley = painter.layout_no_wrap(text, font, color);
                    let size = galley.size();
                    tall = tall.max(size.y);
                    self.inks.push(Ink::Text(Pos2::new(x, y), galley, color));
                    x += size.x + 10.0;
                }
                self.width = self.width.max(x);
                self.height += tall;
            }
            Block::Rule => {
                let rect = Rect::from_min_size(Pos2::new(0.0, y + 3.0), Vec2::new(width, 1.0));
                self.inks
                    .push(Ink::Box(rect, SQUARE, BORDER, Color32::TRANSPARENT));
                self.height += 7.0;
            }
            Block::Pictures(things) => {
                let mut at = Pos2::new(0.0, y);
                for thing in things {
                    let Some(crate::page::Thing::Picture(file)) = page.things.get(*thing) else {
                        continue;
                    };
                    if at.x > 0.0 && at.x + PICTURE.x > width {
                        at = Pos2::new(0.0, at.y + PICTURE.y + 8.0);
                    }
                    let rect = Rect::from_min_size(at, PICTURE);
                    self.inks.push(Ink::Picture(rect, file.clone()));
                    self.things.push((*thing, rect));
                    self.width = self.width.max(rect.max.x);
                    self.height = rect.max.y;
                    at.x += PICTURE.x + 8.0;
                }
            }
        }
    }

    /// What it was asked and its kind; and under it, the step it is in or how it went.
    fn agent(&mut self, painter: &Painter, agent: &Agent, thing: Option<usize>, width: f32) {
        let y = self.height;
        let rect = Rect::from_min_size(Pos2::new(0.0, y), Vec2::new(width.min(620.0), 54.0));
        self.inks.push(Ink::Box(rect, ROUND, WELL, BORDER));
        self.inks
            .push(Ink::State(Pos2::new(24.0, y + 27.0), agent.state));
        let line = |text: String, font, color| painter.layout_no_wrap(text, font, color);
        let name = line(elide(&agent.name, 52), theme::semibold(14.0), TEXT);
        let kind = line(elide(&agent.kind, 24), theme::semibold(12.0), FAINT);
        let time = line(
            ago(agent.time.as_millis() as u64),
            theme::semibold(12.0),
            MUTED,
        );
        let state = match agent.state {
            subagents::State::Running => t!("panel_view.working"),
            subagents::State::Done => t!("panel_view.agent_done"),
            subagents::State::Stopped => t!("panel_view.agent_stopped"),
        };
        let step = agent.step.as_deref().unwrap_or(state);
        let step = line(elide(step, 78), theme::regular(12.5), MUTED);
        let beside = 44.0 + name.size().x + 10.0;
        let right = rect.max.x - 14.0 - time.size().x;
        self.inks
            .push(Ink::Text(Pos2::new(44.0, y + 9.0), name, TEXT));
        self.inks
            .push(Ink::Text(Pos2::new(beside, y + 11.0), kind, FAINT));
        self.inks
            .push(Ink::Text(Pos2::new(right, y + 11.0), time, MUTED));
        self.inks
            .push(Ink::Text(Pos2::new(44.0, y + 30.0), step, MUTED));
        self.things.extend(thing.map(|t| (t, rect)));
        self.width = self.width.max(rect.width());
        self.height += rect.height();
    }

    /// What Claude did in short, and its last commands and edits with how each one went.
    fn steps(&mut self, painter: &Painter, steps: &[Step], thing: usize, width: f32) {
        /// How many are shown: the rest is inside.
        const LAST: usize = 3;
        let top = self.height;
        let line = |text: String, font, color| painter.layout_no_wrap(text, font, color);
        let shown = |s: &&Step| matches!(s.did, Did::Ran | Did::Edited);
        let shown: Vec<&Step> = steps.iter().filter(shown).collect();
        let last = &shown[shown.len().saturating_sub(LAST)..];
        let summary = crate::steps::summary(steps);
        let title = line(elide(&summary, 90), theme::semibold(12.5), MUTED);
        self.inks
            .push(Ink::Text(Pos2::new(14.0, top + 9.0), title, MUTED));
        let failed = shown.iter().filter(|s| s.went == Went::Failed).count();
        let width = width.min(680.0);
        if failed > 0 {
            let text = crate::i18n::plural("panel_view.failed", failed);
            let text = line(text, theme::semibold(12.5), RED);
            let x = width - 14.0 - text.size().x;
            self.inks
                .push(Ink::Text(Pos2::new(x, top + 9.0), text, RED));
        }
        let mut y = top + 32.0;
        for step in last {
            let color = match step.went {
                Went::Running => CYAN,
                Went::Done => GREEN,
                Went::Failed => RED,
            };
            let dot = Rect::from_center_size(Pos2::new(20.0, y + 8.5), Vec2::splat(7.0));
            let round = CornerRadius::same(4);
            self.inks
                .push(Ink::Box(dot, round, color, Color32::TRANSPARENT));
            let mut x = 34.0;
            let (added, removed) = crate::changes::count(&step.rows);
            let parts = match step.did {
                Did::Edited => counted(&step.title(), added, removed, "", 13.0),
                _ => vec![(elide(&step.title(), 76), theme::mono(12.5), TEXT)],
            };
            for (text, font, color) in parts {
                let text = line(text, font, color);
                let wide = text.size().x;
                self.inks.push(Ink::Text(Pos2::new(x, y), text, color));
                x += wide + 8.0;
            }
            y += 21.0;
            // Why it failed is usually its last line.
            let said = step.out.lines().rev().find(|l| !l.trim().is_empty());
            if let Some(said) = said.filter(|_| step.went == Went::Failed) {
                let said = line(elide(said.trim(), 84), theme::regular(12.0), MUTED);
                self.inks.push(Ink::Text(Pos2::new(34.0, y), said, MUTED));
                y += 19.0;
            }
        }
        let rect = Rect::from_min_max(Pos2::new(0.0, top), Pos2::new(width, y + 6.0));
        self.behind(rect);
        self.things.push((thing, rect));
        self.width = self.width.max(width);
        self.height = rect.max.y;
    }

    /// A box behind what was just drawn over it.
    fn behind(&mut self, rect: Rect) {
        let over = |ink: &Ink| match ink {
            Ink::Text(at, ..) | Ink::State(at, _) => at.y >= rect.min.y,
            Ink::Box(other, ..) | Ink::Picture(other, _) => other.min.y >= rect.min.y,
        };
        let first = self.inks.iter().position(over).unwrap_or(self.inks.len());
        self.inks.insert(first, Ink::Box(rect, ROUND, WELL, BORDER));
    }

    /// Rows of a file: what was added over green, and what was removed over red.
    fn diff(&mut self, painter: &Painter, rows: &[Row], thing: Option<usize>, width: f32) {
        let top = self.height;
        let mut y = top + 6.0;
        for same in rows.chunk_by(|a, b| a.mark == b.mark) {
            let (color, back) = match same[0].mark {
                Mark::Same => (MUTED, Color32::TRANSPARENT),
                Mark::Added => (TEXT, GREEN.gamma_multiply(0.16)),
                Mark::Removed => (TEXT, RED.gamma_multiply(0.18)),
                Mark::Place => (FAINT, Color32::TRANSPARENT),
            };
            let text: Vec<String> = same.iter().map(Row::line).collect();
            let text = painter.layout(text.join("\n"), theme::mono(12.5), color, width - 28.0);
            let rect =
                Rect::from_min_size(Pos2::new(1.0, y), Vec2::new(width - 2.0, text.size().y));
            self.inks
                .push(Ink::Box(rect, SQUARE, back, Color32::TRANSPARENT));
            self.inks.push(Ink::Text(Pos2::new(14.0, y), text, color));
            y = rect.max.y;
        }
        let rect = Rect::from_min_max(Pos2::new(0.0, top), Pos2::new(width, y + 6.0));
        self.behind(rect);
        self.things.extend(thing.map(|t| (t, rect)));
        self.width = width;
        self.height = rect.max.y;
    }

    fn table(&mut self, painter: &Painter, rows: &[Vec<Vec<Span>>], width: f32) {
        const SIDE: f32 = 10.0;
        let count = rows.iter().map(Vec::len).max().unwrap_or(0);
        if count == 0 {
            return;
        }
        let bold = |head: bool, cell: &[Span]| -> Vec<Span> {
            let style = |s: &Span| Span {
                bold: s.bold || head,
                ..s.clone()
            };
            cell.iter().map(style).collect()
        };
        let mut natural = vec![0.0_f32; count];
        for (i, row) in rows.iter().enumerate() {
            for (column, cell) in row.iter().enumerate() {
                let job = job(&bold(i == 0, cell), 13.5, TEXT, f32::INFINITY);
                let wide = painter.layout_job(job.job).size().x.ceil() + 1.0;
                natural[column] = natural[column].max(wide);
            }
        }
        let columns = fit(&natural, width - SIDE * 2.0 * count as f32);
        let whole = columns.iter().sum::<f32>() + SIDE * 2.0 * count as f32;
        let (top, back) = (self.height, self.inks.len());
        for (i, row) in rows.iter().enumerate() {
            let (mut x, mut tall) = (0.0, 0.0_f32);
            let y = self.height;
            for (column, cell) in row.iter().enumerate() {
                let job = job(&bold(i == 0, cell), 13.5, TEXT, columns[column]);
                let size = self.text(painter, Pos2::new(x + SIDE, y + 7.0), job, TEXT);
                tall = tall.max(size.y);
                x += columns[column] + SIDE * 2.0;
            }
            self.height += tall.max(13.0) + 14.0;
            if i + 1 < rows.len() {
                let line = Rect::from_min_size(
                    Pos2::new(1.0, self.height - 0.5),
                    Vec2::new(whole - 2.0, 1.0),
                );
                self.inks
                    .push(Ink::Box(line, SQUARE, BORDER, Color32::TRANSPARENT));
            }
            if i == 0 {
                let top_only = CornerRadius {
                    sw: 0,
                    se: 0,
                    ..ROUND
                };
                let head = Rect::from_min_max(Pos2::new(0.0, y), Pos2::new(whole, self.height));
                self.inks.insert(
                    back,
                    Ink::Box(head, top_only, PANEL_HI, Color32::TRANSPARENT),
                );
            }
        }
        let all = Rect::from_min_max(Pos2::new(0.0, top), Pos2::new(whole, self.height));
        self.inks
            .push(Ink::Box(all, ROUND, Color32::TRANSPARENT, BORDER));
        self.width = self.width.max(whole);
    }
}

/// A file's name, what was added to it and removed, and a note.
fn counted(
    name: &str,
    added: usize,
    removed: usize,
    note: &str,
    size: f32,
) -> Vec<(String, egui::FontId, Color32)> {
    let small = theme::semibold(size - 1.5);
    let mut parts = vec![(elide(name, 80), theme::semibold(size), TEXT)];
    if added > 0 {
        parts.push((format!("+{added}"), small.clone(), GREEN));
    }
    if removed > 0 {
        parts.push((format!("−{removed}"), small.clone(), RED));
    }
    if !note.is_empty() {
        parts.push((note.into(), small, MUTED));
    }
    parts
}

/// How wide each column is: the narrow ones as they are, the others share what is left.
fn fit(natural: &[f32], room: f32) -> Vec<f32> {
    let mut order: Vec<usize> = (0..natural.len()).collect();
    order.sort_by(|a, b| natural[*a].total_cmp(&natural[*b]));
    let mut widths = natural.to_vec();
    let mut left = room.max(natural.len() as f32 * 30.0);
    for (done, column) in order.into_iter().enumerate() {
        let share = left / (natural.len() - done) as f32;
        widths[column] = natural[column].min(share);
        left -= widths[column];
    }
    widths
}

#[derive(Clone, Copy)]
struct Look {
    size: f32,
    color: Color32,
    width: f32,
}

/// Text to lay out, and which of its letters lead to a thing.
struct Job {
    job: LayoutJob,
    links: Vec<(usize, std::ops::Range<usize>)>,
}

fn job(text: &[Span], size: f32, color: Color32, width: f32) -> Job {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let mut links = Vec::new();
    let mut letters = 0;
    for span in text {
        let font = if span.code {
            theme::mono(size - 1.0)
        } else if span.bold {
            theme::semibold(size)
        } else {
            theme::regular(size)
        };
        let ink = if span.thing.is_some() { CYAN } else { color };
        let line = |on: bool| Stroke::new(if on { 1.0_f32 } else { 0.0 }, ink);
        let count = span.text.chars().count();
        if let Some(thing) = span.thing {
            links.push((thing, letters..letters + count));
        }
        letters += count;
        let format = TextFormat {
            font_id: font,
            color: ink,
            background: if span.code {
                PANEL_HI
            } else {
                Color32::TRANSPARENT
            },
            expand_bg: 2.0,
            italics: span.italic,
            underline: line(span.thing.is_some()),
            strikethrough: line(span.strike),
            ..TextFormat::default()
        };
        job.append(&span.text, 0.0, format);
    }
    Job { job, links }
}

/// Where these letters are: a rectangle for each row they take.
fn places(galley: &Galley, letters: &std::ops::Range<usize>) -> Vec<Rect> {
    let mut first = 0;
    let mut found = Vec::new();
    for row in &galley.rows {
        let count = row.row.glyphs.len();
        let inside = |i: usize| letters.contains(&(first + i));
        let mut inside = (0..count).filter(|i| inside(*i));
        if let Some(from) = inside.next() {
            let to = &row.row.glyphs[inside.next_back().unwrap_or(from)];
            let from = &row.row.glyphs[from];
            let rect = row.rect();
            found.push(Rect::from_min_max(
                Pos2::new(row.pos.x + from.pos.x, rect.min.y),
                Pos2::new(row.pos.x + to.pos.x + to.advance_width, rect.max.y),
            ));
        }
        first += count + usize::from(row.ends_with_newline);
    }
    found
}

fn sheet(painter: &Painter, message: &Message, page: &Page, width: f32) -> Sheet {
    let mut sheet = Sheet::default();
    let look = match message.who {
        Who::You => Look {
            size: BODY,
            color: TEXT,
            width: width * 0.72,
        },
        Who::Claude => Look {
            size: BODY,
            color: TEXT,
            width,
        },
        Who::Work => Look {
            size: 12.5,
            color: MUTED,
            width,
        },
    };
    let mut before: Option<&Block> = None;
    for block in &message.blocks {
        let list = |b: &Block| matches!(b, Block::Item { .. });
        if let Some(before) = before {
            let together = list(before) && list(block);
            sheet.height += if together { 5.0 } else { BLOCKS };
        }
        sheet.block(painter, block, page, look);
        before = Some(block);
    }
    sheet
}

/// What was said, its end at the bottom.
pub(super) fn draw_lines(ui: &egui::Ui, painter: &Painter, view: Rect, chat: &Chat, working: bool) {
    let Some(page) = &chat.page else {
        empty(painter, view, t!("panel_view.loading"), "");
        return;
    };
    if page.lines.is_empty() {
        empty(painter, view, t!("panel_view.no_messages"), "");
        return;
    }
    let painter = painter.with_clip_rect(view);
    let width = view.width() - 32.0;
    let sheets: Vec<(Sheet, &Message)> = page
        .messages
        .iter()
        .map(|m| (sheet(&painter, m, page, width), m))
        .collect();
    let words = |m: &Message| !matches!(m.blocks[..], [Block::Pictures(_)]);
    let bubble = |m: &Message| m.who == Who::You && words(m);
    // Above each one. The pieces of a file go together, close to its name.
    let apart = |i: usize| {
        let before = i.checked_sub(1).map(|i| &page.messages[i].blocks[..]);
        match (before, &page.messages[i].blocks[..]) {
            (None | Some([Block::Lines(_)]), [Block::Lines(_)]) | (_, [Block::Diff(_, None)]) => {
                0.0
            }
            (Some([Block::File { .. }]), [Block::Diff(..)]) => 8.0,
            _ => APART,
        }
    };
    let tall = |s: &Sheet, m: &Message| s.height + if bubble(m) { 20.0 } else { 0.0 };
    let foot = if working { 32.0 } else { 6.0 };
    let talls = sheets.iter().enumerate();
    let total = talls.map(|(i, (s, m))| tall(s, m) + apart(i)).sum::<f32>() + foot;
    let reach = (total - view.height()).max(0.0);

    // Up from the end of the conversation.
    let mut ends = vec![0.0; sheets.len()];
    let mut things = vec![(f32::INFINITY, 0.0_f32); page.things.len()];
    let mut end = foot;
    for (i, (sheet, message)) in sheets.iter().enumerate().rev() {
        ends[i] = end;
        let top = end + tall(sheet, message);
        for (thing, rect) in &sheet.things {
            let pad = if bubble(message) { 10.0 } else { 0.0 };
            let place = &mut things[*thing];
            place.0 = place.0.min(top - pad - rect.max.y);
            place.1 = place.1.max(top - pad - rect.min.y);
        }
        end = top + apart(i);
    }
    let scroll = chat.scrolled(&ends).clamp(0.0, reach);
    // It glides when you move, not when more is said.
    let scroll = glide(ui, &format!("chat-scroll-{}", page_id(page)), scroll);
    // A short conversation starts at the top.
    let bottom = view.max.y.min(view.min.y + total) + scroll;
    if working {
        let center = Pos2::new(view.min.x + 24.0, bottom - 16.0);
        state_mark(&painter, center, State::Working);
        let mut text = t!("panel_view.working").to_string();
        if let Some(now) = &page.now {
            text = format!("{text} · {}", elide(now, 90));
        }
        let at = center + Vec2::new(18.0, 0.0);
        let font = theme::semibold(13.0);
        painter.text(at, Align2::LEFT_CENTER, text, font, MUTED);
    }
    let window = ui.ctx().input(|i| i.viewport().inner_rect);
    let origin = window.map_or(Vec2::ZERO, |r| r.min.to_vec2());
    let mut spots = Vec::new();
    for ((sheet, message), end) in sheets.iter().zip(&ends) {
        let height = tall(sheet, message);
        let y = bottom - end - height;
        if y > view.max.y || y + height < view.min.y {
            continue;
        }
        let mut corner = Pos2::new(view.min.x + 16.0, y);
        if message.who == Who::You {
            let pad = if bubble(message) { 14.0 } else { 0.0 };
            corner.x = view.max.x - 16.0 - sheet.width - pad;
            if bubble(message) {
                corner.y += 10.0;
                let size = Vec2::new(sheet.width, sheet.height);
                let rect = Rect::from_min_size(corner, size).expand2(Vec2::new(14.0, 10.0));
                let fill = accent().gamma_multiply(0.32);
                painter.rect_filled(rect, CornerRadius::same(12), fill);
            }
        }
        paint(&painter, sheet, corner, chat.focus);
        for (thing, rect) in &sheet.things {
            let rect = rect.translate(corner.to_vec2()).expand(3.0).intersect(view);
            if rect.is_positive() {
                let rect = rect.translate(origin);
                let sides = [rect.min.x, rect.min.y, rect.max.x, rect.max.y];
                spots.push((*thing, sides));
            }
        }
    }
    if let Ok(mut laid) = chat.laid.lock() {
        laid.page = page_id(page);
        laid.view = view.height();
        laid.reach = reach;
        laid.lines = ends;
        laid.things = things;
        laid.spots = spots;
    }
}

/// The start of what Claude said, with its format, for a list.
pub(super) fn preview(painter: &Painter, text: &str, width: f32) -> Sheet {
    /// It ends at the first block past this height.
    const ENOUGH: f32 = 76.0;
    let (page, mut whole) = crate::page::start(text);
    let look = Look {
        size: 14.0,
        color: MUTED,
        width,
    };
    let mut sheet = Sheet {
        rows: Some(4),
        ..Sheet::default()
    };
    for block in page.messages.iter().flat_map(|m| &m.blocks) {
        if sheet.height > ENOUGH {
            whole = false;
            break;
        }
        if sheet.height > 0.0 {
            sheet.height += 7.0;
        }
        sheet.block(painter, block, &page, look);
    }
    if !whole {
        let more = painter.layout_no_wrap("…".into(), theme::semibold(14.0), MUTED);
        let at = Pos2::new(0.0, sheet.height);
        sheet.height += more.size().y;
        sheet.inks.push(Ink::Text(at, more, MUTED));
    }
    sheet
}

/// The mark of a subagent's state, as those of the sessions.
fn mark(painter: &Painter, center: Pos2, state: subagents::State) {
    let state = match state {
        subagents::State::Running => State::Working,
        subagents::State::Done => State::Done,
        subagents::State::Stopped => State::Idle,
    };
    state_mark(painter, center, state);
}

pub(super) fn paint(painter: &Painter, sheet: &Sheet, corner: Pos2, focus: Option<usize>) {
    let by = corner.to_vec2();
    for ink in &sheet.inks {
        match ink {
            Ink::Text(at, galley, color) => {
                painter.galley(*at + by, Arc::clone(galley), *color);
            }
            Ink::Box(rect, radius, fill, edge) => {
                let edge = Stroke::new(1.0_f32, *edge);
                let rect = rect.translate(by);
                painter.rect(rect, *radius, *fill, edge, StrokeKind::Inside);
            }
            Ink::State(at, state) => mark(painter, *at + by, *state),
            Ink::Picture(rect, file) => {
                let rect = rect.translate(by);
                painter.rect_filled(rect, ROUND, WELL);
                let view = rect.shrink(1.0);
                // Whole, in the middle of its frame.
                show(painter, view, file, false, |size| {
                    let size = size * (view.width() / size.x).min(view.height() / size.y);
                    Rect::from_center_size(view.center(), size)
                });
                let edge = Stroke::new(1.0_f32, BORDER);
                painter.rect_stroke(rect, ROUND, edge, StrokeKind::Inside);
            }
        }
    }
    for (thing, rect) in &sheet.things {
        if focus == Some(*thing) {
            let rect = rect.translate(by).expand(3.0);
            let (radius, edge) = (CornerRadius::same(8), Stroke::new(2.0_f32, accent()));
            let fill = accent().gamma_multiply(0.18);
            painter.rect(rect, radius, fill, edge, StrokeKind::Outside);
        }
    }
}

/// Draws a picture where `place` says for its size, or says why there is none.
fn show(painter: &Painter, view: Rect, file: &Path, large: bool, place: impl Fn(Vec2) -> Rect) {
    // While the large one is read, the small one.
    let small = || pictures::get(painter.ctx(), file, false);
    let picture = match pictures::get(painter.ctx(), file, large) {
        Picture::Loading if large => small(),
        picture => picture,
    };
    let text = match picture {
        Picture::Ready(texture) => {
            let rect = place(texture.resolution_vec2());
            let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            let clipped = painter.with_clip_rect(view.intersect(painter.clip_rect()));
            clipped.image(texture.id(), rect, whole, Color32::WHITE);
            return;
        }
        Picture::Loading => t!("panel_view.loading"),
        Picture::Failed => t!("panel_view.picture_failed"),
    };
    let font = theme::semibold(12.5);
    painter.text(view.center(), Align2::CENTER_CENTER, text, font, MUTED);
}

/// A picture over the whole screen.
pub(super) fn draw_viewer(ui: &egui::Ui, viewer: &Viewer, note: Option<&str>) {
    let all = ui.ctx().content_rect();
    let painter = ui.painter();
    painter.rect_filled(all, CornerRadius::ZERO, Color32::from_black_alpha(225));
    let bar = Rect::from_center_size(
        Pos2::new(all.center().x, all.max.y - 60.0),
        Vec2::new(760.0, 56.0),
    );
    let view = Rect::from_min_max(
        all.min + Vec2::new(30.0, 50.0),
        Pos2::new(all.max.x - 30.0, bar.min.y - 20.0),
    );
    let zoom = glide(ui, "viewer-zoom", viewer.zoom);
    show(painter, view, &viewer.file, true, |size| {
        let whole = (view.width() / size.x).min(view.height() / size.y);
        let size = size * whole * zoom;
        // The part in the middle, without leaving an empty side when it is larger than the view.
        let start = |center: f32, view: f32, size: f32| {
            let free = view - size;
            if free >= 0.0 {
                free / 2.0
            } else {
                (view / 2.0 - center * size).clamp(free, 0.0)
            }
        };
        let (x, y) = viewer.center;
        let corner = Vec2::new(
            start(x, view.width(), size.x),
            start(y, view.height(), size.y),
        );
        Rect::from_min_size(view.min + corner, size)
    });
    painter.rect(
        bar,
        CornerRadius::same(16),
        PANEL,
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    let larger = viewer.zoom > 1.0;
    let mut items = vec![
        ("RT", MUTED, t!("panel_view.zoom_in")),
        ("LT", MUTED, t!("panel_view.zoom_out")),
    ];
    if larger {
        items.push(("L", MUTED, t!("panel_view.move")));
    } else {
        items.push(("←", MUTED, t!("panel_view.previous_thing")));
        items.push(("→", MUTED, t!("panel_view.next_thing")));
    }
    items.push(("A", GREEN, t!("panel_view.whole_double")));
    items.push(("Y", AMBER, t!("panel_view.copy")));
    items.push(("B", RED, t!("panel_view.back")));
    legend(painter, bar, &items);
    if let Some(note) = note {
        let at = Pos2::new(all.center().x, bar.min.y - 10.0);
        let font = theme::semibold(13.0);
        painter.text(at, Align2::CENTER_CENTER, note, font, AMBER);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_columns_keep_their_width() {
        assert_eq!(fit(&[50.0, 40.0], 200.0), [50.0, 40.0]);
        assert_eq!(fit(&[50.0, 900.0, 400.0], 450.0), [50.0, 200.0, 200.0]);
    }
}
