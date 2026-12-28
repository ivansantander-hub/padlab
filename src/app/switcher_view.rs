//! The LB switcher panel and jump mode's cues: floating, always-on-top windows over every app,
//! drawn from the state the controller mode thread keeps. They never take focus or the mouse.
//!
//! The panel follows console ("10-foot") and app-switcher conventions: one list you drill into
//! (apps → windows, tabs or terminals) with a breadcrumb, big icons and two-line rows, a single
//! focus highlight that glides between rows, and a legend drawn with the pad's own button colors.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Vec2,
};

use super::glass;
use crate::claude_hooks::Event as ClaudeEvent;
use crate::floating::{self, Dock, MARGIN, Spot};
use crate::letters::Letters;
use crate::switcher::{AppInfo, Entry, EntryKind, ICON, Picker, Target};
use crate::ui::glyphs;
use crate::ui::symbols::symbol;
use crate::ui::theme::{
    self, AMBER, BLUE, BORDER, CYAN, FAINT, GREEN, MUTED, PANEL, PANEL_HI, RED, TEXT, WELL, accent,
};

const CARD: Vec2 = Vec2::new(600.0, 560.0);
const PAD: f32 = 20.0;
const HEADER: f32 = 76.0;
const FOOTER: f32 = 56.0;
const APP_ROW: f32 = 52.0;
/// Extra space above a zone title in the app list.
const ZONE_GAP: f32 = 14.0;
const ENTRY_ROW: f32 = 50.0;
const SECTION: f32 = 30.0;

/// The size of the main screen, where the panels go: the window may be on another one.
pub(super) fn main_screen(ctx: &egui::Context) -> Vec2 {
    if cfg!(target_os = "macos") {
        let (width, height) = crate::shot::screen();
        return Vec2::new(width as f32, height as f32);
    }
    ctx.input(|i| i.viewport().monitor_size)
        .unwrap_or(Vec2::new(1512.0, 982.0))
}

/// A floating, click-through, never-focused window.
pub(super) fn overlay(title: &str, position: Pos2, size: Vec2) -> egui::ViewportBuilder {
    crate::pace::panel_drawn();
    egui::ViewportBuilder::default()
        .with_title(title)
        .with_inner_size(size)
        .with_position(position)
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_mouse_passthrough(true)
        .with_active(false)
        .with_resizable(false)
        .with_taskbar(false)
}

/// Jump mode's on-screen cues: a badge at the top while it is on, and a frame around the element
/// the cursor jumped to until the cursor leaves it.
/// How long the action label stays on screen (the last part fades out).
const HUD_TIME: f32 = 1.4;
const HUD_FADE: f32 = 0.35;

/// How long the notice that a Claude session waits for you stays.
const NOTICE_TIME: f32 = 5.0;

/// The label that says a Claude session waits for you, or what comes next while answering it.
pub fn show_notice(
    ctx: &egui::Context,
    notice: Option<&(&'static str, String, std::time::Instant)>,
) {
    if let Some((button, text, at)) = notice {
        label(ctx, "claude-notice", button, text, *at, NOTICE_TIME);
    }
}

/// The small label at the top right that says what the last button did («A · Enter»).
pub fn show_hud(ctx: &egui::Context, hud: Option<&(&'static str, String, std::time::Instant)>) {
    let Some((button, action, at)) = hud else {
        return;
    };
    label(ctx, "action-hud", button, action, *at, HUD_TIME);
}

/// How much of a dictation is in sight, from its end.
const DICTATED_LINES: f32 = 5.0;
const DICTATED_LINE: f32 = 21.0;

/// What Claude hears while you dictate in any app.
pub fn show_dictation(
    ctx: &egui::Context,
    view: &crate::talk::View,
    button: &'static str,
    order: bool,
) {
    let (label, color) = hears(view);
    let cancel = ("B", RED, t!("switcher_view.legend_cancel"));
    if order {
        let does = (button, BLUE, t!("switcher_view.order_do"));
        bottom_bar(ctx, &view.text, label, color, &[does, cancel], false);
    } else {
        let keys = [
            ("A", GREEN, t!("switcher_view.dictation_send")),
            (button, AMBER, t!("switcher_view.dictation_insert")),
            cancel,
        ];
        bottom_bar(ctx, &view.text, label, color, &keys, false);
    }
}

/// How far the voice is.
fn hears(view: &crate::talk::View) -> (&'static str, Color32) {
    use crate::talk::Phase;

    match view.phase {
        Phase::Listening => (t!("switcher_view.dictation_listening"), GREEN),
        Phase::Opening | Phase::Trust => (t!("switcher_view.dictation_opening"), MUTED),
        _ => (t!("switcher_view.dictation_writing"), AMBER),
    }
}

type Keys<'a> = Vec<(&'static str, Color32, &'a str)>;

/// What the line below says of an order, and what the buttons do.
fn told(bar: &crate::orders::Bar, open: bool) -> (&'static str, Color32, Keys<'static>) {
    use crate::orders::Bar;

    let see = if open {
        ("L", MUTED, t!("panel_view.scroll"))
    } else {
        ("DU", MUTED, t!("switcher_view.order_see"))
    };
    let cancel = ("B", RED, t!("switcher_view.legend_cancel"));
    let close = ("B", RED, t!("switcher_view.order_close"));
    let halt = ("B", RED, t!("switcher_view.order_halt"));
    let yes = ("A", GREEN, t!("switcher_view.order_yes"));
    let reply = ("X", BLUE, t!("switcher_view.order_reply"));
    let talk = ("X", BLUE, t!("switcher_view.order_talk"));
    match bar {
        Bar::Doing(_) => (t!("switcher_view.order_doing"), CYAN, vec![see, halt]),
        Bar::Asks(_) => (t!("switcher_view.order_sure"), AMBER, vec![yes, cancel]),
        Bar::Soon(_) => (t!("switcher_view.order_soon"), AMBER, vec![cancel]),
        Bar::Done(_) if open => (
            t!("switcher_view.order_done"),
            GREEN,
            vec![see, talk, close],
        ),
        Bar::Done(_) => (t!("switcher_view.order_done"), GREEN, vec![see]),
        Bar::Needs(_) => (
            t!("switcher_view.order_needs"),
            AMBER,
            vec![see, reply, close],
        ),
        Bar::Failed(_) => (
            t!("switcher_view.order_failed"),
            AMBER,
            vec![see, talk, close],
        ),
    }
}

/// What became of an order.
pub fn show_order(ctx: &egui::Context, bar: &crate::orders::Bar) {
    use crate::orders::Bar;

    let (Bar::Doing(text)
    | Bar::Asks(text)
    | Bar::Soon(text)
    | Bar::Done(text)
    | Bar::Needs(text)
    | Bar::Failed(text)) = bar;
    let (label, color, keys) = told(bar, false);
    // These can be there for long.
    let still = matches!(bar, Bar::Asks(_) | Bar::Needs(_) | Bar::Failed(_));
    bottom_bar(ctx, text, label, color, &keys, still);
}

/// The conversation with X, where the bar was: all that was said and done, and how it goes now.
/// `says`: what you are saying to it, and the button that sends it.
pub fn show_conversation(
    ctx: &egui::Context,
    chat: &crate::panel::Chat,
    bar: Option<&crate::orders::Bar>,
    says: Option<(&crate::talk::View, &'static str)>,
) {
    use crate::orders::Bar;
    const HIGH: f32 = 480.0;

    let (label, color, keys) = match (says, bar) {
        (Some((view, button)), _) => {
            let (label, color) = hears(view);
            let does = (button, BLUE, t!("switcher_view.order_do"));
            let cancel = ("B", RED, t!("switcher_view.legend_cancel"));
            (label, color, vec![does, cancel])
        }
        (None, Some(bar)) => told(bar, true),
        // It is still open, some time after the last answer.
        (None, None) => {
            let how = crate::conversation::last().map(|t| t.how);
            if how == Some(crate::conversation::How::Needs) {
                told(&Bar::Needs(String::new()), true)
            } else {
                let (_, _, keys) = told(&Bar::Done(String::new()), true);
                (t!("brain.voice"), MUTED, keys)
            }
        }
    };
    // The rest is already in the conversation.
    let text = match (says, bar) {
        (Some((view, _)), _) => view.text.as_str(),
        (None, Some(Bar::Asks(text) | Bar::Soon(text))) => text,
        _ => "",
    };
    let text = ctx.fonts_mut(|f| f.layout(text.to_string(), theme::semibold(16.0), TEXT, 640.0));
    let seen = text.size().y.min(DICTATED_LINES * DICTATED_LINE);
    let seen = if text.text().is_empty() { 0.0 } else { seen };
    let monitor = main_screen(ctx);
    let size = Vec2::new(680.0, HIGH.min(monitor.y - 220.0));
    let position = Pos2::new((monitor.x - size.x) / 2.0, monitor.y - size.y - 110.0);
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("conversation"),
        overlay(
            t!("switcher_view.window_title_conversation"),
            position,
            size,
        ),
        |ctx, _| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
                .show(ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    let painter = ui.painter_at(rect);
                    glass::card(ui, rect.shrink(1.0), 16.0, 1.0);
                    let foot =
                        Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - 56.0), rect.max);
                    let mut end = foot.min.y;
                    if seen > 0.0 {
                        end -= seen + 12.0;
                        let words = Rect::from_min_size(
                            Pos2::new(rect.min.x + 20.0, end + 12.0),
                            Vec2::new(640.0, seen),
                        );
                        last_lines(&painter, words, &text);
                    }
                    let line = Stroke::new(1.0_f32, BORDER);
                    painter.hline(rect.shrink(16.0).x_range(), end, line);
                    let list = Rect::from_min_max(
                        rect.min + Vec2::new(4.0, 14.0),
                        Pos2::new(rect.max.x - 4.0, end - 8.0),
                    );
                    super::chat_view::draw_lines(ui, &painter, list, chat, false);
                    bar_foot(&painter, foot, label, color, &keys);
                });
        },
    );
}

/// What was said, its last lines if it does not fit, and only whole ones.
fn last_lines(painter: &egui::Painter, place: Rect, text: &std::sync::Arc<egui::Galley>) {
    let start = Pos2::new(place.min.x, place.max.y - text.size().y);
    painter
        .with_clip_rect(place)
        .galley(start, text.clone(), TEXT);
}

/// How it goes, and what the buttons do.
fn bar_foot(
    painter: &egui::Painter,
    foot: Rect,
    label: &str,
    color: Color32,
    keys: &[(&'static str, Color32, &str)],
) {
    let dot = Pos2::new(foot.min.x + 26.0, foot.center().y);
    painter.circle_filled(dot, 5.0, color);
    painter.text(
        dot + Vec2::new(14.0, 0.0),
        Align2::LEFT_CENTER,
        label,
        theme::semibold(14.0),
        color,
    );
    let wide = 154.0 * keys.len() as f32;
    let right = Rect::from_min_max(Pos2::new(foot.max.x - wide, foot.min.y), foot.max);
    legend(painter, right, keys);
}

/// A text at the bottom of the screen, with a line below that says how it goes.
fn bottom_bar(
    ctx: &egui::Context,
    text: &str,
    label: &str,
    color: Color32,
    keys: &[(&'static str, Color32, &str)],
    still: bool,
) {
    let text = ctx.fonts_mut(|f| f.layout(text.to_string(), theme::semibold(16.0), TEXT, 640.0));
    let seen = text.size().y.min(DICTATED_LINES * DICTATED_LINE);
    let size = Vec2::new(
        680.0,
        58.0 + if text.text().is_empty() {
            0.0
        } else {
            seen + 12.0
        },
    );
    let monitor = main_screen(ctx);
    let position = Pos2::new((monitor.x - size.x) / 2.0, monitor.y - size.y - 110.0);
    let title = t!("switcher_view.window_title_dictation");
    let window = overlay(title, position, size);
    if still {
        crate::pace::panel_still();
    }
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("dictation"),
        window,
        |ctx, _| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
                .show(ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    let painter = ui.painter_at(rect);
                    glass::card(ui, rect.shrink(1.0), 16.0, 1.0);
                    let foot =
                        Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - 56.0), rect.max);
                    // The last words, and only whole lines.
                    let words = Rect::from_min_size(
                        rect.min + Vec2::new(20.0, 14.0),
                        Vec2::new(640.0, seen),
                    );
                    last_lines(&painter, words, &text);
                    bar_foot(&painter, foot, label, color, keys);
                });
        },
    );
}

/// How long LT is held before saying what it does.
const LAYER_WAIT: f32 = 0.45;

/// While LT is held, what it does with the other buttons.
pub fn show_layer(
    ctx: &egui::Context,
    since: Option<std::time::Instant>,
    profile: Option<&crate::keymap::Profile>,
) {
    use crate::input::Control;

    let (Some(since), Some(profile)) = (since, profile) else {
        return;
    };
    if since.elapsed().as_secs_f32() < LAYER_WAIT {
        return;
    }
    let shown = [
        ("Y", AMBER, Control::Y),
        ("A", GREEN, Control::A),
        ("X", BLUE, Control::X),
        ("RT", MUTED, Control::Rt),
        ("B", RED, Control::B),
    ];
    let of = |control| profile.layer.iter().find(|b| b.control == control);
    let labels: Vec<_> = shown
        .into_iter()
        .filter_map(|(name, color, control)| {
            let label = of(control)?.display_label();
            // Without what it explains in brackets.
            let label = label.split(" (").next().unwrap_or_default();
            Some((name, color, elide(label, 24)))
        })
        .collect();
    if labels.is_empty() {
        return;
    }
    let items: Vec<_> = labels
        .iter()
        .map(|(n, c, l)| (*n, *c, l.as_str()))
        .collect();
    let caps: f32 = {
        let painter = ctx.debug_painter();
        items.iter().map(|i| glyphs::width(&painter, i.0)).sum()
    };
    let texts: f32 = ctx.fonts_mut(|f| {
        let mut width = |l: &str| {
            f.layout_no_wrap(l.into(), theme::semibold(13.0), TEXT)
                .size()
                .x
        };
        items.iter().map(|(_, _, l)| width(l) + 30.0).sum()
    });
    let monitor = main_screen(ctx);
    let size = Vec2::new(caps + texts + 24.0, 52.0);
    let position = Pos2::new((monitor.x - size.x) / 2.0, monitor.y - size.y - 110.0);
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("layer-help"),
        overlay(t!("switcher_view.window_title_buttons"), position, size),
        |ctx, _| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
                .show(ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    let painter = ui.painter_at(rect);
                    glass::card(ui, rect.shrink(1.0), 16.0, 1.0);
                    legend(&painter, rect, &items);
                });
        },
    );
}

fn label(
    ctx: &egui::Context,
    id: &str,
    button: &str,
    action: &str,
    at: std::time::Instant,
    time: f32,
) {
    let age = at.elapsed().as_secs_f32();
    if age > time {
        return;
    }
    // It fades out in time.
    let left = (time - HUD_FADE - age).max(0.0);
    crate::pace::soon(std::time::Duration::from_secs_f32(left));
    let alpha = ((time - age) / HUD_FADE).clamp(0.0, 1.0);
    let monitor = main_screen(ctx);
    let action = elide(action, 60);
    let button = crate::pads::spell(button);
    let button = button.as_str();
    let text_w = ctx.fonts_mut(|f| {
        f.layout_no_wrap(action.clone(), theme::semibold(14.0), TEXT)
            .size()
            .x
    });
    let cap_w = ctx.fonts_mut(|f| {
        f.layout_no_wrap(button.to_string(), theme::heavy(13.0), TEXT)
            .size()
            .x
    }) + 18.0;
    let size = Vec2::new(cap_w.max(30.0) + text_w + 40.0, 44.0);
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of(id),
        overlay(
            t!("switcher_view.window_title_action"),
            Pos2::new(monitor.x - size.x - 18.0, 40.0),
            size,
        ),
        |ctx, _| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
                .show(ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    let painter = ui.painter_at(rect);
                    glass::card(ui, rect.shrink(1.0), rect.height() / 2.0 - 1.0, alpha);
                    let cap = Rect::from_min_size(
                        Pos2::new(rect.min.x + 10.0, rect.center().y - 13.0),
                        Vec2::new(cap_w.max(30.0), 26.0),
                    );
                    painter.rect_filled(cap, 7.0, accent().gamma_multiply(alpha));
                    painter.text(
                        cap.center(),
                        Align2::CENTER_CENTER,
                        button,
                        theme::heavy(13.0),
                        Color32::WHITE.gamma_multiply(alpha),
                    );
                    painter.text(
                        Pos2::new(cap.right() + 12.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        &action,
                        theme::semibold(14.0),
                        TEXT.gamma_multiply(alpha),
                    );
                });
        },
    );
}

pub fn show_jump(ctx: &egui::Context, on: bool, target: Option<crate::jump::Target>) {
    if !on {
        return;
    }
    let monitor = main_screen(ctx);
    let words = ctx.fonts_mut(|f| {
        let text = t!("switcher_view.jump_badge").to_string();
        f.layout_no_wrap(text, theme::semibold(13.0), TEXT).size().x
    });
    let badge = Vec2::new((words + 56.0).max(430.0), 40.0);
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("jump-badge"),
        overlay(
            t!("switcher_view.window_title_jump"),
            Pos2::new((monitor.x - badge.x) / 2.0, 34.0),
            badge,
        ),
        |ctx, _| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
                .show(ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(badge, Sense::hover());
                    let painter = ui.painter_at(rect);
                    glass::card(ui, rect.shrink(1.0), 20.0, 1.0);
                    painter.circle_filled(
                        Pos2::new(rect.min.x + 22.0, rect.center().y),
                        4.5,
                        accent(),
                    );
                    painter.text(
                        Pos2::new(rect.min.x + 36.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        t!("switcher_view.jump_badge"),
                        theme::semibold(13.0),
                        TEXT,
                    );
                });
        },
    );
    let cursor = crate::jump::cursor();
    let Some(t) = target.filter(|t| {
        cursor.0 >= t.x - 2.0
            && cursor.0 <= t.x + t.w + 2.0
            && cursor.1 >= t.y - 2.0
            && cursor.1 <= t.y + t.h + 2.0
    }) else {
        return;
    };
    show_frame(ctx, t);
}

/// A frame around something on the screen.
pub fn show_frame(ctx: &egui::Context, t: crate::jump::Target) {
    let margin = 5.0;
    #[expect(clippy::cast_possible_truncation, reason = "screen points fit in f32")]
    let (position, size) = (
        Pos2::new(t.x as f32 - margin, t.y as f32 - margin),
        Vec2::new(t.w as f32 + margin * 2.0, t.h as f32 + margin * 2.0),
    );
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("jump-frame"),
        overlay(t!("switcher_view.window_title_element"), position, size),
        |ctx, _| {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(position));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
                .show(ctx, |ui| {
                    let rect = Rect::from_min_size(Pos2::ZERO, size);
                    ui.painter().rect_stroke(
                        rect.shrink(1.5),
                        egui::CornerRadius::same(8),
                        Stroke::new(3.0_f32, accent()),
                        StrokeKind::Inside,
                    );
                });
        },
    );
}

/// Shows the panel while the picker is open (call every frame).
pub fn show(ctx: &egui::Context, picker: Option<&Picker>, dock: Dock) {
    let Some(picker) = picker else { return };
    let monitor = main_screen(ctx);
    let size = CARD + Vec2::splat(MARGIN * 2.0);
    let position = dock.place(monitor, size);
    let root = ctx.clone();
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("switcher"),
        overlay(t!("switcher_view.window_title_switcher"), position, size),
        |ctx, _| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
                .show(ctx, |ui| draw(ui, &root, picker));
        },
    );
}

/// How much of a panel is left while the pad is for what is behind it.
const ASIDE: f32 = 0.74;

/// The card of a panel that takes the pad, and what to paint on it: lit while the pad is for it,
/// and dimmer while it is for what is behind.
pub(super) fn panel_card(ui: &mut egui::Ui, card: Rect) -> egui::Painter {
    glass::card(ui, card, 26.0, 1.0);
    let id = egui::Id::unique("panel-lit");
    let lit = ui.ctx().animate_bool(id, floating::lit());
    if lit > 0.0 {
        ui.painter().rect_stroke(
            card,
            CornerRadius::same(26),
            Stroke::new(1.5_f32, accent().gamma_multiply(lit * 0.8)),
            StrokeKind::Inside,
        );
    }
    ui.set_opacity(ASIDE + (1.0 - ASIDE) * lit);
    floating::begin(ui.ctx(), card);
    ui.painter().clone()
}

fn draw(ui: &mut egui::Ui, root: &egui::Context, picker: &Picker) {
    let card = Rect::from_min_size(Pos2::new(MARGIN, MARGIN), CARD);
    let painter = &panel_card(ui, card);

    let header = Rect::from_min_size(card.min, Vec2::new(card.width(), HEADER));
    let footer = Rect::from_min_max(Pos2::new(card.min.x, card.max.y - FOOTER), card.max);
    let list = Rect::from_min_max(
        Pos2::new(card.min.x + 12.0, header.max.y + 8.0),
        Pos2::new(card.max.x - 12.0, footer.min.y - 8.0),
    );
    draw_header(painter, root, header, picker);
    painter.line_segment(
        [
            Pos2::new(card.min.x + PAD, header.max.y),
            Pos2::new(card.max.x - PAD, header.max.y),
        ],
        Stroke::new(1.0_f32, BORDER),
    );
    if picker.in_entries {
        draw_entries(ui, painter, list, picker);
    } else {
        draw_apps(ui, painter, root, list, picker);
    }
    painter.line_segment(
        [
            Pos2::new(card.min.x + PAD, footer.min.y),
            Pos2::new(card.max.x - PAD, footer.min.y),
        ],
        Stroke::new(1.0_f32, BORDER),
    );
    draw_legend(painter, footer, picker);
    floating::end();
}

fn draw_header(painter: &egui::Painter, root: &egui::Context, rect: Rect, picker: &Picker) {
    let left = rect.min.x + PAD;
    let app = picker.selected_app();
    match app.filter(|_| picker.in_entries) {
        None => {
            let opening = app.is_some_and(AppInfo::is_closed);
            let (eyebrow, title, count) = if opening {
                (
                    t!("switcher_view.open_eyebrow"),
                    t!("switcher_view.closed_apps"),
                    picker.apps.len() - picker.closed,
                )
            } else {
                (
                    t!("switcher_view.switch_eyebrow"),
                    t!("switcher_view.open_apps"),
                    picker.closed,
                )
            };
            painter.text(
                Pos2::new(left, rect.min.y + 22.0),
                Align2::LEFT_CENTER,
                eyebrow,
                theme::semibold(11.0),
                FAINT,
            );
            painter.text(
                Pos2::new(left, rect.min.y + 48.0),
                Align2::LEFT_CENTER,
                title,
                theme::heavy(21.0),
                TEXT,
            );
            painter.text(
                Pos2::new(rect.max.x - PAD, rect.min.y + 48.0),
                Align2::RIGHT_CENTER,
                format!("{count}"),
                theme::regular(13.0),
                FAINT,
            );
        }
        Some(app) => {
            painter.text(
                Pos2::new(left, rect.min.y + 22.0),
                Align2::LEFT_CENTER,
                t!("switcher_view.apps_breadcrumb"),
                theme::semibold(11.0),
                FAINT,
            );
            let icon = Rect::from_min_size(Pos2::new(left, rect.min.y + 34.0), Vec2::splat(28.0));
            app_icon(painter, root, icon, app);
            painter.text(
                Pos2::new(icon.max.x + 10.0, icon.center().y),
                Align2::LEFT_CENTER,
                elide(&app.name, 34),
                theme::heavy(21.0),
                TEXT,
            );
            let count = picker.selected_entries().map_or(0, Vec::len);
            painter.text(
                Pos2::new(rect.max.x - PAD, icon.center().y),
                Align2::RIGHT_CENTER,
                format!("{} / {count}", picker.entry + 1),
                theme::regular(13.0),
                FAINT,
            );
        }
    }
}

/// What an app holds, for its row: "9 tabs", "3 windows", "4 terminals · 6 worktrees".
fn summary(list: &[Entry]) -> String {
    let count = |kind: EntryKind| list.iter().filter(|e| e.kind == kind).count();
    let mut parts = Vec::new();
    for kind in [
        EntryKind::Tab,
        EntryKind::Terminal,
        EntryKind::Worktree,
        EntryKind::Window,
    ] {
        let n = count(kind);
        if n > 0 {
            parts.push(match kind {
                EntryKind::Tab => crate::i18n::plural("switcher_view.tabs", n),
                EntryKind::Terminal => crate::i18n::plural("switcher_view.terminals", n),
                EntryKind::Worktree => crate::i18n::plural("switcher_view.worktrees", n),
                EntryKind::Window => crate::i18n::plural("switcher_view.windows", n),
            });
        }
    }
    parts.join(" · ")
}

fn draw_apps(
    ui: &egui::Ui,
    painter: &egui::Painter,
    root: &egui::Context,
    list: Rect,
    picker: &Picker,
) {
    let list = letter_column(ui, painter, list, &picker.letters(), picker.index, "apps");
    let top = |i: usize| -> f32 {
        let titles = (1..=i).filter(|&j| zone_title(picker, j).is_some()).count();
        i as f32 * APP_ROW + titles as f32 * ZONE_GAP
    };
    let total = top(picker.apps.len());

    let selected_y = top(picker.app);
    let scroll = glide(
        ui,
        "apps-scroll",
        scroll_for(selected_y, APP_ROW, list.height(), total),
    );
    let clip = painter.with_clip_rect(list);
    let highlight_y = glide(ui, "apps-focus", selected_y);
    focus(
        &clip,
        Rect::from_min_size(
            Pos2::new(list.min.x, list.min.y + highlight_y - scroll),
            Vec2::new(list.width(), APP_ROW - 4.0),
        ),
        !picker.in_entries && picker.armed(std::time::Instant::now()),
    );
    for (i, app) in picker.apps.iter().enumerate() {
        let y = list.min.y + top(i) - scroll;
        let row = Rect::from_min_size(
            Pos2::new(list.min.x, y),
            Vec2::new(list.width(), APP_ROW - 4.0),
        );
        if !row.intersects(list) {
            continue;
        }
        floating::spot(&clip, row, Spot::Row(i));
        let selected = i == picker.app;
        let closed = app.is_closed();
        let icon = Rect::from_center_size(
            Pos2::new(row.min.x + 28.0, row.center().y),
            Vec2::splat(32.0),
        );
        app_icon(&clip, root, icon, app);
        if closed && !selected {
            clip.rect_filled(icon, CornerRadius::same(8), PANEL.gamma_multiply(0.45));
        }
        let name = clip.text(
            Pos2::new(icon.max.x + 14.0, row.center().y),
            Align2::LEFT_CENTER,
            elide(&app.name, 30),
            theme::semibold(15.5),
            match (selected, closed) {
                (true, _) => TEXT,
                (false, false) => MUTED,
                (false, true) => FAINT,
            },
        );
        if closed {
            if let Some(title) = zone_title(picker, i) {
                zone_divider(&clip, row, title);
            }
            if selected {
                let open = t!("switcher_view.open_tag");
                let tag = clip.layout_no_wrap(open.into(), theme::semibold(10.5), GREEN);
                pill(
                    &clip,
                    Pos2::new(row.max.x - 24.0 - tag.size().x, row.center().y),
                    open,
                    GREEN,
                );
            }
            continue;
        }
        let mut after = name.max.x;
        if i == 0 {
            after = pill(
                &clip,
                Pos2::new(after + 10.0, row.center().y),
                t!("switcher_view.in_use"),
                FAINT,
            )
            .max
            .x;
        }
        if let Some(event) = picker.claude.get(&app.pid) {
            let _ = claude_pill(&clip, Pos2::new(after + 8.0, row.center().y), *event);
        }
        if let Some(title) = zone_title(picker, i) {
            zone_divider(&clip, row, title);
        }
        let loading = picker.loading.contains(&app.pid);
        let right = Pos2::new(row.max.x - 14.0, row.center().y);
        match picker.entries.get(&app.pid) {
            _ if loading => spinner(&clip, ui, Pos2::new(right.x - 6.0, right.y)),
            Some(list) if !list.is_empty() => {
                let chevron = clip.text(
                    right,
                    Align2::RIGHT_CENTER,
                    "›",
                    theme::semibold(18.0),
                    if selected { TEXT } else { FAINT },
                );
                clip.text(
                    Pos2::new(chevron.min.x - 10.0, right.y),
                    Align2::RIGHT_CENTER,
                    summary(list),
                    theme::regular(12.5),
                    if selected { MUTED } else { FAINT },
                );
            }
            _ => {}
        }
    }
    // Among the apps from A to Z, the letter of the selection shows big, as on a phone's index.
    if let Some(letter) = picker.letter().filter(|_| picker.index.is_none()) {
        let badge = Rect::from_min_size(
            Pos2::new(list.max.x - 76.0, list.min.y + 8.0),
            Vec2::splat(64.0),
        );
        painter.rect(
            badge,
            CornerRadius::same(16),
            PANEL_HI,
            Stroke::new(1.0_f32, accent().gamma_multiply(0.9)),
            StrokeKind::Inside,
        );
        painter.text(
            badge.center(),
            Align2::CENTER_CENTER,
            letter.to_string(),
            theme::heavy(34.0),
            TEXT,
        );
    }
}

/// The column of letters at the left of a list, while it has the focus: every letter that has
/// something, the one in focus lit. Returns the room left for the list.
pub(super) fn letter_column(
    ui: &egui::Ui,
    painter: &egui::Painter,
    list: Rect,
    letters: &[(char, usize)],
    column: Option<Letters>,
    id: &str,
) -> Rect {
    const WIDTH: f32 = 46.0;
    let open = glide(
        ui,
        &format!("{id}-letters"),
        if column.is_some() { 1.0 } else { 0.0 },
    );
    let rest = Rect::from_min_max(Pos2::new(list.min.x + WIDTH * open, list.min.y), list.max);
    let Some(column) = column else { return rest };
    let row = (list.height() / letters.len().max(1) as f32).min(30.0);
    let height = row * letters.len() as f32;
    let top = Pos2::new(list.min.x, list.center().y - height / 2.0);
    let rail = Rect::from_min_size(top, Vec2::new(WIDTH - 10.0, height));
    painter.rect_filled(rail, CornerRadius::same(12), WELL.gamma_multiply(open));
    let place = |at: f32| Pos2::new(rail.center().x, top.y + (at + 0.5) * row);
    let at = glide(ui, &format!("{id}-letter"), column.at as f32);
    let mark = Rect::from_center_size(place(at), Vec2::new(rail.width(), row.max(24.0)));
    painter.rect_filled(mark, CornerRadius::same(9), accent().gamma_multiply(open));
    for (i, (letter, _)) in letters.iter().enumerate() {
        let selected = i == column.at;
        let size = if selected {
            17.0
        } else {
            13.0_f32.min(row * 0.7)
        };
        painter.text(
            place(i as f32),
            Align2::CENTER_CENTER,
            letter.to_string(),
            theme::heavy(size),
            if selected { Color32::WHITE } else { MUTED }.gamma_multiply(open),
        );
    }
    rest
}

/// A row of the entries list: a section title or an entry (by its index in the app's list).
#[derive(Debug, PartialEq)]
enum Item {
    Header(String),
    Entry(usize),
}

/// The entries with section titles: tabs by window (when there are several windows), Orca's
/// terminals and worktrees apart.
fn items(list: &[Entry]) -> Vec<Item> {
    let windows = list
        .iter()
        .filter_map(|e| match e.target {
            Target::Tab { window, .. } => Some(window),
            _ => None,
        })
        .max()
        .unwrap_or(1);
    let section = |e: &Entry| -> Option<String> {
        match e.target {
            Target::Tab { window, .. } if windows > 1 => {
                Some(t!("switcher_view.window_number", number = window))
            }
            Target::OrcaTerminal { .. } => Some(t!("switcher_view.terminals_section").into()),
            Target::OrcaWorktree { .. } => Some(t!("switcher_view.worktrees_section").into()),
            _ => None,
        }
    };
    let mut out = Vec::new();
    let mut last: Option<String> = None;
    for (i, entry) in list.iter().enumerate() {
        let title = section(entry);
        if title.is_some() && title != last {
            out.push(Item::Header(title.clone().unwrap_or_default()));
        }
        last = title;
        out.push(Item::Entry(i));
    }
    out
}

fn draw_entries(ui: &egui::Ui, painter: &egui::Painter, list: Rect, picker: &Picker) {
    let Some(entries) = picker.selected_entries() else {
        return;
    };
    let rows = items(entries);
    let mut y = 0.0;
    let mut tops = Vec::with_capacity(rows.len());
    for row in &rows {
        tops.push(y);
        y += if matches!(row, Item::Header(_)) {
            SECTION
        } else {
            ENTRY_ROW
        };
    }
    let total = y;
    let selected_y = rows
        .iter()
        .position(|r| *r == Item::Entry(picker.entry))
        .map_or(0.0, |i| tops[i]);
    let scroll = glide(
        ui,
        "entries-scroll",
        scroll_for(selected_y, ENTRY_ROW, list.height(), total),
    );
    let clip = painter.with_clip_rect(list);
    let highlight_y = glide(ui, "entries-focus", selected_y);
    focus(
        &clip,
        Rect::from_min_size(
            Pos2::new(list.min.x, list.min.y + highlight_y - scroll),
            Vec2::new(list.width(), ENTRY_ROW - 4.0),
        ),
        picker.armed(std::time::Instant::now()),
    );
    for (row, top) in rows.iter().zip(&tops) {
        let y = list.min.y + top - scroll;
        match row {
            Item::Header(title) => {
                clip.text(
                    Pos2::new(list.min.x + 14.0, y + SECTION - 10.0),
                    Align2::LEFT_BOTTOM,
                    title.to_string(),
                    theme::semibold(11.0),
                    FAINT,
                );
            }
            Item::Entry(i) => {
                let rect = Rect::from_min_size(
                    Pos2::new(list.min.x, y),
                    Vec2::new(list.width(), ENTRY_ROW - 4.0),
                );
                if rect.intersects(list) {
                    floating::spot(&clip, rect, Spot::Row(*i));
                    entry_row(&clip, rect, &entries[*i], *i == picker.entry);
                }
            }
        }
    }
}

fn entry_row(painter: &egui::Painter, row: Rect, entry: &Entry, selected: bool) {
    let glyph = Rect::from_center_size(
        Pos2::new(row.min.x + 28.0, row.center().y),
        Vec2::splat(30.0),
    );
    painter.rect_filled(
        glyph,
        CornerRadius::same(8),
        if selected { PANEL_HI } else { WELL },
    );
    kind_glyph(
        painter,
        glyph,
        &entry.target,
        if selected { TEXT } else { MUTED },
    );
    let x = glyph.max.x + 14.0;
    let subtitle = entry.subtitle();
    let two_lines = !subtitle.is_empty();
    let title_y = if two_lines {
        row.center().y - 9.0
    } else {
        row.center().y
    };
    let title = painter.text(
        Pos2::new(x, title_y),
        Align2::LEFT_CENTER,
        elide(&entry.title(), 52),
        theme::semibold(14.5),
        if selected { TEXT } else { MUTED },
    );
    if two_lines {
        painter.text(
            Pos2::new(x, row.center().y + 10.0),
            Align2::LEFT_CENTER,
            elide(&subtitle, 60),
            theme::regular(12.0),
            FAINT,
        );
    }
    if entry.current {
        let at = Pos2::new(row.max.x - 14.0, title.center().y);
        pill_right(painter, at, t!("switcher_view.current"), accent());
    }
    if let Some(event) = entry.claude {
        let _ = claude_pill(
            painter,
            Pos2::new(title.max.x + 10.0, title.center().y),
            event,
        );
    }
}

/// "Claude is waiting" or "Claude finished" next to an app or a terminal.
fn claude_pill(painter: &egui::Painter, left_center: Pos2, event: ClaudeEvent) -> Rect {
    match event {
        ClaudeEvent::NeedsInput => pill(
            painter,
            left_center,
            t!("switcher_view.claude_waiting"),
            AMBER,
        ),
        _ => pill(painter, left_center, t!("switcher_view.claude_done"), GREEN),
    }
}

/// The title of the zone that starts at app row `i`, if one does: the frequent apps and the rest.
fn zone_title(picker: &Picker, i: usize) -> Option<&'static str> {
    let [_, frequent, rest] = picker.zones;
    if i >= picker.apps.len() {
        None
    } else if i == picker.closed && picker.closed < picker.alphabet {
        Some(t!("switcher_view.zone_closed_used"))
    } else if i == picker.alphabet {
        Some(t!("switcher_view.zone_closed_all"))
    } else if i == frequent && frequent < rest && frequent < picker.closed {
        Some(t!("switcher_view.zone_frequent"))
    } else if i == rest && rest > 2 && rest < picker.closed {
        Some(t!("switcher_view.zone_other"))
    } else {
        None
    }
}

/// A thin line above a row with the zone's name on it.
fn zone_divider(painter: &egui::Painter, row: Rect, title: &str) {
    let y = row.min.y - ZONE_GAP / 2.0 - 2.0;
    let galley = painter.layout_no_wrap(title.to_string(), theme::semibold(9.5), FAINT);
    let x = row.min.x + 12.0;
    painter.line_segment(
        [
            Pos2::new(x + galley.size().x + 8.0, y),
            Pos2::new(row.max.x - 12.0, y),
        ],
        Stroke::new(1.0_f32, BORDER),
    );
    painter.galley(Pos2::new(x, y - galley.size().y / 2.0), galley, FAINT);
}

/// Little line icons for what an entry is: a tab, a window, a terminal or a worktree.
fn kind_glyph(painter: &egui::Painter, rect: Rect, target: &Target, color: Color32) {
    let c = rect.center();
    let name = match target {
        Target::Tab { .. } => "globe",
        Target::Window { .. } => "macwindow",
        Target::OrcaTerminal { .. } => "terminal",
        Target::OrcaWorktree { .. } => "arrow.triangle.branch",
    };
    if symbol(painter, name, c, 15.0, color) {
        return;
    }
    let stroke = Stroke::new(1.6_f32, color);
    match target {
        Target::Tab { .. } => {
            let body = Rect::from_center_size(c + Vec2::new(0.0, 2.0), Vec2::new(16.0, 10.0));
            painter.rect_stroke(body, CornerRadius::same(2), stroke, StrokeKind::Middle);
            let tab = Rect::from_min_size(body.min - Vec2::new(0.0, 4.0), Vec2::new(8.0, 4.0));
            painter.rect_stroke(tab, CornerRadius::same(1), stroke, StrokeKind::Middle);
        }
        Target::Window { .. } => {
            let body = Rect::from_center_size(c, Vec2::new(16.0, 13.0));
            painter.rect_stroke(body, CornerRadius::same(2), stroke, StrokeKind::Middle);
            painter.line_segment(
                [
                    Pos2::new(body.min.x, body.min.y + 4.0),
                    Pos2::new(body.max.x, body.min.y + 4.0),
                ],
                stroke,
            );
        }
        Target::OrcaTerminal { .. } => {
            painter.text(c, Align2::CENTER_CENTER, ">_", theme::mono(12.0), color);
        }
        Target::OrcaWorktree { .. } => {
            let (a, b, d) = (
                c + Vec2::new(-4.0, -6.0),
                c + Vec2::new(-4.0, 6.0),
                c + Vec2::new(5.0, -2.0),
            );
            painter.line_segment([a, b], stroke);
            painter.add(Shape::line(
                vec![d, d + Vec2::new(0.0, 3.0), c + Vec2::new(-4.0, 3.0)],
                stroke,
            ));
            for p in [a, b, d] {
                painter.circle_filled(p, 2.4, color);
            }
        }
    }
}

/// The controls, drawn as the pad's buttons in their colors.
fn draw_legend(painter: &egui::Painter, footer: Rect, picker: &Picker) {
    let has_inside = picker.selected_entries().is_some_and(|l| !l.is_empty());
    let mut items: Vec<(&str, Color32, &str)> = vec![("L", MUTED, t!("switcher_view.legend_move"))];
    let opening = !picker.in_entries && picker.selected_app().is_some_and(AppInfo::is_closed);
    if picker.index.is_some() {
        items.push(("A", GREEN, t!("switcher_view.stay_here")));
        items.push(("B", RED, t!("switcher_view.legend_back")));
    } else if opening {
        items.push(("A", GREEN, t!("switcher_view.legend_open")));
        items.push(("DL", MUTED, t!("switcher_view.legend_letters")));
        items.push(("B", RED, t!("switcher_view.legend_exit")));
    } else if picker.armed(std::time::Instant::now()) {
        items = vec![
            ("X", RED, t!("switcher_view.legend_again_to_close")),
            ("B", MUTED, t!("switcher_view.legend_cancel")),
        ];
    } else if picker.in_entries {
        items.push(("A", GREEN, t!("switcher_view.legend_go")));
        items.push(("B", RED, t!("switcher_view.legend_back")));
        items.push(("Y", AMBER, t!("switcher_view.legend_go_to_app")));
    } else {
        items.push((
            "A",
            GREEN,
            if has_inside {
                t!("switcher_view.legend_enter")
            } else {
                t!("switcher_view.legend_go")
            },
        ));
        items.push(("Y", AMBER, t!("switcher_view.legend_go_to_app")));
        items.push(("B", RED, t!("switcher_view.legend_exit")));
    }
    if !picker.armed(std::time::Instant::now())
        && let Some((_, label)) = picker.closable()
    {
        items.push(("X", BLUE, label));
    }
    if picker.closed < picker.apps.len() && !picker.in_entries && picker.index.is_none() {
        items.push(("LT", MUTED, t!("switcher_view.legend_jump")));
    }
    legend(painter, footer, &items);
}

/// Buttons and what they do, centered in the footer.
pub(super) fn legend(painter: &egui::Painter, footer: Rect, items: &[(&str, Color32, &str)]) {
    // What needs the right stick is not offered to a pad without it.
    let right = crate::pads::active().sticks() > 1;
    let items: Vec<_> = items.iter().filter(|i| right || i.0 != "R").collect();
    let font = theme::semibold(13.0);
    let widths: Vec<(f32, f32)> = items
        .iter()
        .map(|(button, _, label)| {
            let label = painter.layout_no_wrap((*label).to_string(), font.clone(), TEXT);
            (glyphs::width(painter, button) + 8.0, label.size().x)
        })
        .collect();
    let spaces = items.len() as f32 - 1.0;
    let wide: f32 = widths.iter().map(|(button, label)| button + label).sum();
    let gap = if items.len() > 5 { 14.0 } else { 22.0 };
    // Long names of buttons leave less room between them.
    let gap = ((footer.width() - 24.0 - wide) / spaces.max(1.0)).clamp(8.0, gap);
    let mut x = footer.center().x - (wide + gap * spaces) / 2.0;
    let y = footer.center().y;
    for ((button, color, label), (cap, text)) in items.into_iter().zip(widths) {
        glyphs::token(painter, Pos2::new(x, y), button, *color);
        painter.text(
            Pos2::new(x + cap, y),
            Align2::LEFT_CENTER,
            *label,
            font.clone(),
            MUTED,
        );
        let whole = Rect::from_min_size(
            Pos2::new(x - gap / 2.0, footer.min.y),
            Vec2::new(cap + text + gap, footer.height()),
        );
        floating::button(painter, whole, button);
        x += cap + text + gap;
    }
}

/// The selection; red while X waits for its second press.
pub(super) fn focus(painter: &egui::Painter, rect: Rect, closing: bool) {
    let color = if closing { RED } else { accent() };
    painter.rect_filled(rect, CornerRadius::same(14), color.gamma_multiply(0.38));
}

fn pill(painter: &egui::Painter, left_center: Pos2, text: &str, color: Color32) -> Rect {
    let galley = painter.layout_no_wrap(text.to_string(), theme::semibold(10.5), color);
    let rect = Rect::from_min_size(
        Pos2::new(left_center.x, left_center.y - 9.0),
        Vec2::new(galley.size().x + 14.0, 18.0),
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(9),
        Stroke::new(1.0_f32, color.gamma_multiply(0.7)),
        StrokeKind::Inside,
    );
    painter.galley(rect.center() - galley.size() / 2.0, galley, color);
    rect
}

fn pill_right(painter: &egui::Painter, right_center: Pos2, text: &str, color: Color32) {
    let width = painter
        .layout_no_wrap(text.to_string(), theme::semibold(10.5), color)
        .size()
        .x
        + 14.0;
    let _ = pill(
        painter,
        Pos2::new(right_center.x - width, right_center.y),
        text,
        color,
    );
}

fn spinner(painter: &egui::Painter, ui: &egui::Ui, center: Pos2) {
    crate::pace::soon(crate::pace::TURNING);
    let t = ui.input(|i| i.time) as f32;
    let start = t * 5.0;
    let points: Vec<Pos2> = (0..=20)
        .map(|i| {
            let a = start + i as f32 / 20.0 * 4.2;
            center + Vec2::new(a.cos(), a.sin()) * 6.0
        })
        .collect();
    painter.add(Shape::line(points, Stroke::new(1.8_f32, FAINT)));
}

/// The app's real icon (or its initial on a tile while there is none).
fn app_icon(painter: &egui::Painter, root: &egui::Context, rect: Rect, app: &AppInfo) {
    let Some(pixels) = &app.icon else {
        painter.rect_filled(rect, CornerRadius::same(8), PANEL_HI);
        let initial: String = app.name.chars().take(1).collect();
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            initial,
            theme::heavy(15.0),
            MUTED,
        );
        return;
    };
    let id = egui::Id::unique(("switcher-icon", app.pid, &app.path));
    let texture = root
        .data_mut(|d| d.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            let image = egui::ColorImage::from_rgba_premultiplied([ICON, ICON], pixels);
            let handle = root.load_texture(
                format!("icon-{}", app.pid),
                image,
                egui::TextureOptions::LINEAR,
            );
            root.data_mut(|d| d.insert_temp(id, handle.clone()));
            handle
        });
    painter.image(
        texture.id(),
        rect,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
}

/// Smoothly follows `target` (for the focus highlight and the scroll).
pub(super) fn glide(ui: &egui::Ui, id: &str, target: f32) -> f32 {
    ui.ctx()
        .animate_value_with_time(egui::Id::unique(id), target, 0.11)
}

/// Scroll offset that keeps the selected row (with some context) in view.
pub(super) fn scroll_for(row_top: f32, row_height: f32, view: f32, total: f32) -> f32 {
    let max = (total - view).max(0.0);
    let context = 60.0;
    let wanted = (row_top + row_height + context - view).max(0.0);
    let wanted = if row_top - context < wanted {
        (row_top - context).max(0.0).min(wanted)
    } else {
        wanted
    };
    wanted.min(max)
}

pub(super) fn elide(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_tabs_by_window_only_when_there_are_several() {
        let tab = |window: usize| Entry {
            label: String::new(),
            kind: EntryKind::Tab,
            detail: String::new(),
            minimized: false,
            current: false,
            claude: None,
            target: Target::Tab {
                pid: 1,
                bundle: String::new(),
                window,
                tab: 1,
            },
        };
        assert_eq!(items(&[tab(1), tab(1)]).len(), 2, "one window: no headers");
        let grouped = items(&[tab(1), tab(2)]);
        assert_eq!(grouped.len(), 4);
        assert!(matches!(&grouped[0], Item::Header(h) if h == "Ventana 1"));
    }

    #[test]
    fn scroll_keeps_the_selection_in_view() {
        assert_eq!(scroll_for(0.0, 40.0, 300.0, 1000.0), 0.0);
        assert_eq!(
            scroll_for(500.0, 40.0, 300.0, 1000.0),
            500.0 + 40.0 + 60.0 - 300.0
        );
        assert_eq!(
            scroll_for(990.0, 10.0, 300.0, 1000.0),
            700.0,
            "never past the end"
        );
    }

    #[test]
    fn elides_long_text() {
        assert_eq!(elide("corto", 10), "corto");
        assert_eq!(elide("un título bastante largo", 10), "un título…");
    }
}
