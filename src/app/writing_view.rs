//! The box of the panel to write in with the keyboard, over its legend.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Key, KeyboardShortcut, Modifiers, Painter, Pos2, Rect,
    RichText, Stroke, StrokeKind, Vec2, ViewportCommand,
};

use crate::floating::{self, Spot};
use crate::input::Control;
use crate::panel::{Aim, Purpose, Screen, Voice};
use crate::sessions::Board;
use crate::talk::Phase;
use crate::typing::{self, Event};
use crate::ui::theme::{self, AMBER, BORDER, CYAN, FAINT, GREEN, MUTED, PANEL_HI, TEXT, accent};

const LINE: f32 = 20.0;
/// How many lines are in sight, at most.
const LINES: f32 = 6.0;
const LABEL: f32 = 20.0;
const PAD: f32 = 10.0;
const LETTERS: f32 = 15.0;

thread_local! {
    /// The window had the keyboard, or since when it asks for it.
    static HAD: Cell<bool> = const { Cell::new(false) };
    static ASKED: Cell<Option<Instant>> = const { Cell::new(None) };
    /// Who the text was for and how it was, the last time it was drawn.
    static LAST: RefCell<(String, String)> = const { RefCell::new((String::new(), String::new())) };
    static SCROLLED: Cell<f32> = const { Cell::new(0.0) };
}

/// How high the box is; nothing when there is nobody to write to.
pub fn height(ui: &egui::Ui, screen: &Screen, board: &Board, width: f32) -> f32 {
    let Some(aim) = screen.aim(board) else {
        return 0.0;
    };
    if !screen.writes() && screen.adds().is_none() {
        return LINE + PAD * 2.0;
    }
    let tall = |text: String| {
        let font = theme::regular(LETTERS);
        let galley = ui
            .painter()
            .layout(text, font, TEXT, width - PAD * 2.0 - 12.0);
        galley.size().y
    };
    let written = typing::text(&aim.key());
    let mut high = 0.0;
    if let Some(voice) = screen.adds() {
        high += tall(heard(voice));
    }
    if high == 0.0 || !written.is_empty() || screen.keyboard {
        high += tall(written);
    }
    LABEL + high.clamp(LINE, LINE * LINES) + PAD * 2.0
}

/// Whose it is, in a few words.
fn name(aim: &Aim, board: &Board) -> String {
    let short = |text: &str| super::switcher_view::elide(text, 34);
    match aim {
        Aim::Session(id) => {
            let title = board.get(id).map(crate::sessions::Session::title);
            t!(
                "typing.to_session",
                name = short(&title.unwrap_or_default())
            )
        }
        Aim::Start(start) => {
            let folder = crate::agents::file_name(&start.folder);
            if start.resume.is_some() {
                t!("typing.to_past", name = short(&folder))
            } else {
                t!("typing.to_new", name = short(&folder))
            }
        }
        Aim::Order => t!("typing.to_mac").into(),
        Aim::Words(purpose) => match purpose {
            Purpose::Search => t!("typing.to_search"),
            Purpose::Watch => t!("typing.to_watch"),
            Purpose::Agent(None) => t!("typing.to_brain"),
            Purpose::Agent(Some(_)) => t!("typing.to_agent"),
            Purpose::NewSpace(_) => t!("spaces.write_name"),
            Purpose::NameSpace(_) => t!("typing.to_rename"),
            Purpose::After("/rename", _) => t!("typing.to_rename"),
            Purpose::After("/btw", _) => t!("typing.to_aside"),
            Purpose::After(..) => t!("typing.to_task"),
        }
        .into(),
    }
}

/// What is being said, or what the voice is doing until there is something.
fn heard(voice: &Voice) -> String {
    let view = voice.talk.view();
    if view.text.is_empty() {
        return "…".into();
    }
    view.text
}

fn hears(voice: &Voice) -> (&'static str, Color32) {
    match voice.talk.view().phase {
        Phase::Opening => (t!("panel_view.talk_opening"), MUTED),
        Phase::Listening => (t!("panel_view.talk_listening"), GREEN),
        _ => (t!("panel_view.talk_transcribing"), CYAN),
    }
}

/// Draws the box.
pub fn draw(ui: &mut egui::Ui, painter: &Painter, rect: Rect, screen: &Screen, board: &Board) {
    let Some(aim) = screen.aim(board) else { return };
    let key = aim.key();
    let on = screen.keyboard;
    let open = screen.writes() || screen.adds().is_some();
    let edge = if open { accent() } else { BORDER };
    painter.rect(
        rect,
        CornerRadius::same(12),
        PANEL_HI.gamma_multiply(if open { 0.9 } else { 0.5 }),
        Stroke::new(1.0_f32, edge),
        StrokeKind::Inside,
    );
    floating::spot(painter, rect, Spot::Typing);
    let inside = rect.shrink2(Vec2::new(PAD + 2.0, PAD));
    let whom = name(&aim, board);
    let written = typing::text(&key);
    if !open {
        let middle = inside.left_center();
        let (text, color) = if written.is_empty() {
            (whom, MUTED)
        } else {
            let line = written.lines().next().unwrap_or_default();
            (super::switcher_view::elide(line, 60), TEXT)
        };
        painter.text(
            middle,
            Align2::LEFT_CENTER,
            text,
            theme::regular(14.0),
            color,
        );
        painter.text(
            inside.right_center(),
            Align2::RIGHT_CENTER,
            t!("typing.to_start"),
            theme::regular(12.0),
            FAINT,
        );
        return;
    }
    // Who it is for, and what the keys do.
    let top = Pos2::new(inside.min.x, inside.min.y + LABEL / 2.0 - 3.0);
    let label = painter.text(
        top,
        Align2::LEFT_CENTER,
        whom,
        theme::semibold(12.0),
        accent(),
    );
    let aside = screen.sets_aside(board, &aim);
    let help = if let Some(voice) = screen.adds() {
        let (says, color) = hears(voice);
        Some((says.to_string(), color))
    } else if aside {
        Some((t!("typing.sets_aside").to_string(), AMBER))
    } else {
        Some((t!("typing.keys").to_string(), FAINT))
    };
    if let Some((help, color)) = help {
        let font = theme::regular(12.0);
        let galley = painter.layout_no_wrap(help, font, color);
        let at = Pos2::new(
            inside.max.x - galley.size().x,
            top.y - galley.size().y / 2.0,
        );
        if at.x > label.max.x + 8.0 {
            painter.galley(at, galley, color);
        }
    }
    let field = Rect::from_min_max(Pos2::new(inside.min.x, inside.min.y + LABEL), inside.max);
    let mut text = written;
    ui.scope_builder(egui::UiBuilder::new().max_rect(field), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("writing")
            .max_height(field.height())
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let live = screen.adds().map(heard);
                let says = |ui: &mut egui::Ui| {
                    if let Some(live) = live.clone() {
                        let live = RichText::new(live).font(theme::regular(LETTERS));
                        ui.add(egui::Label::new(live.color(GREEN)).wrap());
                    }
                };
                if live.is_some() && text.is_empty() && !on {
                    says(ui);
                    return;
                }
                let id = egui::Id::unique("writing-text");
                // Something else wrote in it: it goes on at the end.
                let new = LAST.with_borrow_mut(|last| {
                    let new = *last != (key.clone(), text.clone());
                    *last = (key.clone(), text.clone());
                    new
                });
                if new {
                    let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                    let end = egui::text::CCursor::new(text.chars().count());
                    let end = egui::text::CCursorRange::one(end);
                    state.cursor.set_char_range(Some(end));
                    state.store(ui.ctx(), id);
                }
                let edit = egui::TextEdit::multiline(&mut text)
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .margin(Vec2::ZERO)
                    .font(theme::regular(LETTERS))
                    .text_color(TEXT)
                    .hint_text(if live.is_some() {
                        ""
                    } else {
                        t!("typing.hint")
                    })
                    .desired_rows(1)
                    .desired_width(f32::INFINITY)
                    .lock_focus(true)
                    .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter));
                let field = ui.add(edit);
                if on && !field.has_focus() {
                    field.request_focus();
                }
                if field.changed() {
                    typing::set(&key, text.clone());
                    LAST.set((key.clone(), text.clone()));
                }
                says(ui);
            });
    });
}

/// The keys and clicks of the panel's window while it has the keyboard. Before drawing it, so the
/// field does not see the ones that are for the panel.
pub fn keys(ctx: &egui::Context, screen: &Screen, board: &Board) {
    if !screen.keyboard || crate::controller::Controller::still() {
        HAD.set(false);
        ASKED.set(None);
        typing::enter(false);
        if !crate::controller::Controller::still() {
            mouse(ctx);
        }
        return;
    }
    if ctx.input(|i| i.viewport().focused) == Some(true) {
        HAD.set(true);
        typing::release();
    } else if HAD.get() {
        HAD.set(false);
        ASKED.set(None);
        typing::enter(false);
        typing::push(Event::Lost);
        return;
    } else {
        ask(ctx);
        return;
    }
    let aim = screen.aim(board);
    let allows = screen.allows(board, aim.as_ref());
    let text = aim.map(|a| typing::text(&a.key()));
    let writes = text.is_some();
    let empty = text.is_none_or(|t| t.trim().is_empty());
    let pressed = |key: Key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
    typing::enter(empty && ctx.input(|i| i.key_down(Key::Enter)));
    if pressed(Key::Enter) {
        if !empty {
            typing::push(Event::Send);
        } else if !allows {
            typing::push(Event::Press(Control::A));
        }
    }
    if pressed(Key::Escape) {
        typing::push(if empty {
            Event::Press(Control::B)
        } else {
            Event::Leave
        });
    }
    if pressed(Key::Tab) && writes {
        typing::push(Event::Next);
    }
    if empty {
        for (key, control, times) in [
            (Key::ArrowUp, Control::Up, 1),
            (Key::ArrowDown, Control::Down, 1),
            (Key::PageUp, Control::Up, 8),
            (Key::PageDown, Control::Down, 8),
            (Key::ArrowLeft, Control::Left, 1),
            (Key::ArrowRight, Control::Right, 1),
        ] {
            if pressed(key) {
                (0..times).for_each(|_| typing::push(Event::Press(control)));
            }
        }
    }
    mouse(ctx);
    #[cfg(unix)]
    pastes(ctx);
}

/// Asks macOS for the keyboard until it gives it, but not forever.
fn ask(ctx: &egui::Context) {
    const PATIENCE: Duration = Duration::from_secs(2);
    const AGAIN: Duration = Duration::from_millis(250);
    let since = ASKED.get();
    if since.is_none_or(|at| at.elapsed() < PATIENCE) {
        if since.is_none() {
            ASKED.set(Some(Instant::now()));
        }
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        crate::pace::soon(AGAIN);
    } else {
        ASKED.set(None);
        typing::push(Event::Lost);
    }
}

/// The computer's mouse on the panel does what the pad's does.
fn mouse(ctx: &egui::Context) {
    const STEP: f32 = 24.0;
    let window = ctx.input(|i| i.viewport().inner_rect);
    let origin = window.map_or(Vec2::ZERO, |r| r.min.to_vec2());
    let click = ctx.input(|i| i.pointer.primary_clicked().then(|| i.pointer.latest_pos()));
    if let Some(at) = click.flatten()
        && let Some(spot) = floating::under((at + origin).into())
        && spot != Spot::Typing
    {
        typing::push(Event::Click(spot));
    }
    let writes = ctx.input(|i| i.pointer.latest_pos());
    let over = writes.is_some_and(|at| floating::under((at + origin).into()) == Some(Spot::Typing));
    let wheel = ctx.input(|i| i.smooth_scroll_delta().y);
    if over || wheel == 0.0 {
        return;
    }
    let mut left = SCROLLED.get() + wheel;
    while left.abs() >= STEP {
        let up = left > 0.0;
        typing::push(Event::Press(if up { Control::Up } else { Control::Down }));
        left -= STEP.copysign(left);
    }
    SCROLLED.set(left);
}

/// What is pasted is what a session can read: the files copied in Finder and the pictures go in as
/// their paths.
#[cfg(unix)]
fn pastes(ctx: &egui::Context) {
    ctx.input_mut(|i| {
        for event in &mut i.events {
            let files = match event {
                // A text stays as it was copied, with its spaces.
                egui::Event::Paste(_) => !crate::clipboard::files().is_empty(),
                egui::Event::PasteImage(_) => true,
                _ => false,
            };
            if files && let Some(text) = crate::clipboard::content() {
                *event = egui::Event::Paste(text);
            }
        }
    });
}
