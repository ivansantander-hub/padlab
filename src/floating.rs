//! The panels that float over the other apps: where each one is, what can be clicked on it, and
//! whether the pad is for it or for what is behind. The mouse decides: over the panel, the left
//! stick and RT are the panel's; anywhere else, they scroll and click as always.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use eframe::egui::{Context, CornerRadius, CursorIcon, Painter, Pos2, Rect, Vec2, ViewportId};

use crate::input::Control;
use crate::panel::View;

/// The transparent room around a card, for its shadow.
pub const MARGIN: f32 = 40.0;
/// Between a card at a side and the edge of the screen.
const EDGE: f32 = 14.0;
/// How far the mouse has to move, after a panel opens, to take the pad out of it.
const NUDGE: f32 = 4.0;

/// Where the panels go on the screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Dock {
    Left,
    #[default]
    Center,
    Right,
}

impl Dock {
    pub const ALL: [Self; 3] = [Self::Left, Self::Center, Self::Right];

    /// Its name in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.id() == id)
    }

    /// One place to the left or to the right.
    pub fn step(self, side: i32) -> Self {
        match (self, side) {
            (Self::Left, 1..) | (Self::Right, ..=-1) => Self::Center,
            (Self::Center, 1..) => Self::Right,
            (Self::Center, ..=-1) => Self::Left,
            _ => self,
        }
    }

    /// Where a window of this size goes; its card is inside, `MARGIN` from each edge.
    pub fn place(self, screen: Vec2, window: Vec2) -> Pos2 {
        let x = match self {
            Self::Left => EDGE - MARGIN,
            Self::Center => (screen.x - window.x) / 2.0,
            Self::Right => screen.x - window.x + MARGIN - EDGE,
        };
        Pos2::new(x, (screen.y - window.y) / 2.0)
    }

    /// A card inside its window, at the same side.
    pub fn card(self, room: Rect, size: Vec2) -> Rect {
        let size = size.min(room.size());
        let x = match self {
            Self::Left => room.min.x,
            Self::Center => room.center().x - size.x / 2.0,
            Self::Right => room.max.x - size.x,
        };
        Rect::from_min_size(Pos2::new(x, room.center().y - size.y / 2.0), size)
    }
}

/// A button drawn on a panel, pressed with the mouse.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Button {
    pub control: Control,
    /// With LT held.
    pub layer: bool,
    /// Pressed twice in a row.
    pub twice: bool,
}

impl Button {
    /// The button a legend calls `token`; the sticks are not buttons.
    fn named(token: &str) -> Option<Self> {
        let (layer, name) = token
            .strip_prefix("LT+")
            .map_or((false, token), |n| (true, n));
        let control = match name {
            "←" | "DL" => Control::Left,
            "→" => Control::Right,
            _ => *crate::pads::controls_of(name)?.first()?,
        };
        Some(Self {
            control,
            layer,
            twice: name == "AA",
        })
    }
}

/// What can be clicked on a panel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Spot {
    Button(Button),
    /// A row of the list on screen.
    Row(usize),
    Tab(View),
    /// «All» first, then each account.
    Account(usize),
    /// The list of spaces, to change them.
    Spaces,
    /// Where it is written with the keyboard.
    Typing,
}

impl Spot {
    pub fn is_button(&self) -> bool {
        matches!(self, Self::Button(_))
    }
}

/// The panel as it was last drawn, in points of the screen.
struct Drawn {
    window: ViewportId,
    origin: Vec2,
    /// What the mouse's place is divided by to be in points.
    scale: f32,
    card: Rect,
    spots: Vec<(Rect, Spot)>,
}

impl Drawn {
    fn at(&self, mouse: (f32, f32)) -> Pos2 {
        Pos2::new(mouse.0 / self.scale, mouse.1 / self.scale)
    }

    fn spot(&self, mouse: (f32, f32)) -> Option<Spot> {
        let at = self.at(mouse);
        // What was drawn last is on top.
        let mut spots = self.spots.iter().rev();
        spots.find(|(r, _)| r.contains(at)).map(|(_, s)| *s)
    }
}

static DRAWN: Mutex<Option<Drawn>> = Mutex::new(None);
/// What the mouse is on, and where, in points of the screen.
static POINTED: Mutex<Option<(Pos2, Spot)>> = Mutex::new(None);
/// The pad is for the panel, so it is lit.
static LIT: AtomicBool = AtomicBool::new(true);

thread_local! {
    /// The panel being drawn: the thread of the pad only sees it whole.
    static DRAFT: RefCell<Option<Drawn>> = const { RefCell::new(None) };
}

fn drawn<T>(look: impl FnOnce(&Drawn) -> T) -> Option<T> {
    let drawn = DRAWN.lock().unwrap_or_else(PoisonError::into_inner);
    drawn.as_ref().map(look)
}

/// Starts drawing a panel whose card is here in its window.
pub fn begin(ctx: &Context, card: Rect) {
    let window = ctx.input(|i| i.viewport().inner_rect);
    let origin = window.map_or(Vec2::ZERO, |r| r.min.to_vec2());
    let draft = Drawn {
        window: ctx.viewport_id(),
        origin,
        scale: if cfg!(target_os = "macos") {
            1.0
        } else {
            ctx.pixels_per_point()
        },
        card: card.translate(origin),
        spots: Vec::new(),
    };
    DRAFT.set(Some(draft));
}

/// Something that can be clicked, unless it is on another window. Call it before drawing what it
/// holds: it is shaded when the mouse is on it.
pub fn spot(painter: &Painter, rect: Rect, spot: Spot) {
    let rect = rect.intersect(painter.clip_rect());
    DRAFT.with_borrow_mut(|draft| {
        if let Some(draft) = draft
            .as_mut()
            .filter(|d| d.window == painter.ctx().viewport_id() && rect.is_positive())
        {
            let place = rect.translate(draft.origin);
            draft.spots.push((place, spot));
            let pointed = *POINTED.lock().unwrap_or_else(PoisonError::into_inner);
            if spot != Spot::Typing
                && pointed.is_some_and(|(at, on)| on == spot && place.contains(at))
            {
                shade(painter, rect, spot);
            }
        }
    });
}

/// Under the mouse; more while it is pressed.
fn shade(painter: &Painter, rect: Rect, spot: Spot) {
    // Fainter than the tab or the space that is chosen.
    let (round, light) = match spot {
        Spot::Row(_) => (14, 0.09),
        _ => (9, 0.06),
    };
    // The button is as tall as the bar, which is drawn to the edge of the panel.
    let inside = if spot.is_button() { 9.0 } else { 0.0 };
    let down = painter.ctx().input(|i| i.pointer.primary_down());
    let color = crate::ui::theme::TEXT.gamma_multiply(if down { light * 2.0 } else { light });
    let rect = rect.shrink2(Vec2::new(0.0, inside));
    painter.rect_filled(rect, CornerRadius::same(round), color);
    painter.ctx().set_cursor_icon(CursorIcon::PointingHand);
}

/// The mouse is here, or nowhere that counts.
pub fn point(mouse: Option<(f32, f32)>) {
    let now = mouse.and_then(|m| drawn(|d| d.spot(m).map(|s| (d.at(m), s)))?);
    let mut pointed = POINTED.lock().unwrap_or_else(PoisonError::into_inner);
    let before = std::mem::replace(&mut *pointed, now);
    drop(pointed);
    if before.map(|p| p.1) != now.map(|p| p.1) {
        crate::pace::wake();
    }
}

/// A button of a legend.
pub fn button(painter: &Painter, rect: Rect, token: &str) {
    if let Some(button) = Button::named(token) {
        spot(painter, rect, Spot::Button(button));
    }
}

/// The panel is drawn.
pub fn end() {
    let draft = DRAFT.take();
    *DRAWN.lock().unwrap_or_else(PoisonError::into_inner) = draft;
}

/// No panel is drawn, or it covers the whole screen.
pub fn clear() {
    *DRAWN.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// Where the mouse is, in the points the panels are drawn with.
pub fn points(mouse: (f32, f32)) -> (f32, f32) {
    drawn(|d| d.at(mouse)).map_or(mouse, Into::into)
}

/// What would be clicked with the mouse there.
pub fn under(mouse: (f32, f32)) -> Option<Spot> {
    drawn(|d| d.spot(mouse))?
}

fn covers(mouse: (f32, f32)) -> bool {
    // Until it is drawn, and when it takes the whole screen.
    drawn(|d| d.card.contains(d.at(mouse))).unwrap_or(true)
}

/// Whether the mouse is on the panel that is drawn: a click there is not for what is behind.
pub fn inside(mouse: (f32, f32)) -> bool {
    drawn(|d| d.card.contains(d.at(mouse))).unwrap_or(false)
}

/// Whether the panel has the pad.
pub fn lit() -> bool {
    LIT.load(Ordering::Relaxed)
}

pub fn light(on: bool) {
    if LIT.swap(on, Ordering::Relaxed) != on {
        crate::pace::wake();
    }
}

/// Whether the pad is for the panel. It is when the panel opens, wherever the mouse was left;
/// once the mouse moves, its place decides.
#[derive(Default)]
pub struct Reach {
    from: Option<(f32, f32)>,
    moved: bool,
}

impl Reach {
    /// A panel is about to be drawn.
    pub fn open() -> Self {
        clear();
        point(None);
        light(true);
        Self::default()
    }

    /// `mouse` is `None` when nothing can move it: then the panel keeps the pad.
    pub fn has(&mut self, mouse: Option<(f32, f32)>) -> bool {
        let Some(at) = mouse else { return true };
        let from = *self.from.get_or_insert(at);
        self.moved |= (at.0 - from.0).abs().max((at.1 - from.1).abs()) > NUDGE;
        !self.moved || covers(at)
    }

    /// Whether the mouse was used since it opened: before, it is only where it was left.
    pub const fn used(&self) -> bool {
        self.moved
    }

    /// A click says it too: where the mouse is, without waiting for it to move.
    pub fn click(&mut self) {
        self.moved = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A card on a screen whose window starts at (100, 50).
    fn sample() -> Drawn {
        let row = |y: f32| Rect::from_min_size(Pos2::new(150.0, y), Vec2::new(300.0, 40.0));
        Drawn {
            window: ViewportId::ROOT,
            origin: Vec2::new(100.0, 50.0),
            scale: 1.0,
            card: Rect::from_min_size(Pos2::new(140.0, 90.0), Vec2::new(400.0, 400.0)),
            spots: vec![(row(100.0), Spot::Row(0)), (row(140.0), Spot::Row(1))],
        }
    }

    #[test]
    fn the_mouse_decides_once_it_moves() {
        *DRAWN.lock().expect("free") = Some(sample());
        let mut reach = Reach::default();
        assert!(reach.has(Some((10.0, 10.0))), "it opens with the pad");
        assert!(reach.has(Some((12.0, 10.0))), "a tremble is not a move");
        let mut clicks = Reach::default();
        assert!(clicks.has(Some((10.0, 10.0))));
        clicks.click();
        assert!(!clicks.has(Some((10.0, 10.0))), "it is on what is behind");
        assert!(!reach.has(Some((40.0, 10.0))));
        assert!(reach.has(Some((200.0, 200.0))));
        assert!(!reach.has(Some((900.0, 200.0))), "out again");
        assert!(reach.has(None), "without a mouse it is the panel's");
        assert_eq!(under((200.0, 150.0)), Some(Spot::Row(1)));
        assert_eq!(under((200.0, 400.0)), None);
        assert!(
            inside((200.0, 400.0)),
            "between two rows it is still the panel"
        );
        assert!(!inside((900.0, 200.0)));
        point(Some((200.0, 150.0)));
        let on = || POINTED.lock().expect("free").map(|p| p.1);
        assert_eq!(on(), Some(Spot::Row(1)));
        point(Some((200.0, 400.0)));
        assert_eq!(on(), None);
        clear();
        assert!(!inside((200.0, 200.0)), "nothing to click");
        assert!(reach.has(Some((900.0, 200.0))), "over the whole screen");
    }

    #[test]
    fn a_screen_with_larger_points() {
        let drawn = Drawn {
            scale: 2.0,
            ..sample()
        };
        assert_eq!(drawn.spot((400.0, 220.0)), Some(Spot::Row(0)));
        assert_eq!(drawn.spot((200.0, 110.0)), None);
    }

    #[test]
    fn a_card_at_a_side_touches_neither_the_edge_nor_the_page() {
        let (screen, window) = (Vec2::new(1512.0, 982.0), Vec2::new(836.0, 880.0));
        let card = Vec2::new(680.0, 640.0);
        for (dock, left) in [
            (Dock::Left, 14.0),
            (Dock::Center, 416.0),
            (Dock::Right, 1512.0 - 14.0 - 680.0),
        ] {
            let room = Rect::from_min_size(Pos2::ZERO, window).shrink(MARGIN);
            let at = dock.place(screen, window).x + dock.card(room, card).min.x;
            assert!((at - left).abs() < 0.01, "{dock:?}: {at}");
            assert_eq!(Dock::from_id(dock.id()), Some(dock));
        }
        assert_eq!(Dock::Left.step(1).step(1), Dock::Right);
        assert_eq!(Dock::Right.step(1), Dock::Right);
        assert_eq!(Dock::Center.step(-1), Dock::Left);
    }

    #[test]
    fn the_buttons_of_a_legend_are_pressed() {
        let named = |token| Button::named(token).map(|b| (b.control, b.layer, b.twice));
        assert_eq!(named("X"), Some((Control::X, false, false)));
        assert_eq!(named("AA"), Some((Control::A, false, true)));
        assert_eq!(named("LT+X"), Some((Control::X, true, false)));
        assert_eq!(named("LT+RT"), Some((Control::Rt, true, false)));
        assert_eq!(named("MENU"), Some((Control::Menu, false, false)));
        assert_eq!(named("→"), Some((Control::Right, false, false)));
        assert_eq!(named("L"), None);
    }
}
