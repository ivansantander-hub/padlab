//! The buttons of the pad in the hand, drawn as they look on it.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Mutex, OnceLock};

use eframe::egui::{
    Align2, Color32, ColorImage, CornerRadius, Galley, Painter, Pos2, Rect, Shape, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Vec2,
};

use super::theme::{self, BODY_KEY, BORDER, FAINT, INK, MUTED, PAD_FACES, TEXT};
use crate::input::Control;
use crate::pads::{self, ARROWS, Face, Faces};

/// The radius of a round one.
const RADIUS: f32 = 11.0;
/// Between the two of a chord, with its «+».
const PLUS: f32 = 13.0;

/// The width of what [`token`] draws.
pub fn width(painter: &Painter, name: &str) -> f32 {
    let face = pads::active();
    let one = |parts: &[Control]| {
        let caps: f32 = parts.iter().map(|c| cap_width(painter, &face, *c)).sum();
        caps + PLUS * (parts.len().saturating_sub(1)) as f32
    };
    match shown(&face, name) {
        Shown::Text | Shown::Other => RADIUS * 2.0,
        Shown::Key(text) => key(painter, &text).size().x + 14.0,
        Shown::Caps(all) => {
            all.iter().map(|p| one(p)).sum::<f32>() + 3.0 * (all.len().saturating_sub(1)) as f32
        }
    }
}

enum Shown {
    /// Of the keyboard.
    Key(String),
    /// Two letters in one circle, as «AA» on the pad of always.
    Text,
    /// Each control as the buttons that give it.
    Caps(Vec<Vec<Control>>),
    /// Not a button: a stick, an arrow.
    Other,
}

fn shown(face: &Face, name: &str) -> Shown {
    match name {
        "esc" => return Shown::Key("Esc".into()),
        "keys" => return Shown::Key(crate::typing::shortcut()),
        _ => {}
    }
    if name == "L" && face.sticks() == 0 {
        return Shown::Other;
    }
    // Held together, as «LT+X».
    if name.contains('+') {
        let all: Option<Vec<_>> = name.split('+').map(pads::controls_of).collect();
        let parts = all.into_iter().flatten().flatten();
        return Shown::Caps(vec![parts.flat_map(|c| face.parts(c)).collect()]);
    }
    let Some(controls) = pads::controls_of(name) else {
        return Shown::Other;
    };
    let plain = face.model.faces == Faces::Own && controls.iter().all(|c| face.own(*c).is_none());
    if name.len() == 2 && plain && controls.len() == 2 {
        return Shown::Text;
    }
    Shown::Caps(controls.into_iter().map(|c| face.parts(c)).collect())
}

/// Draws a button of a legend («A», «LT», «MENU», «L» for the stick) from its left edge. `color`
/// is the one PadLab gives it, used when the pad has none of its own.
pub fn token(painter: &Painter, left: Pos2, name: &str, color: Color32) {
    let face = pads::active();
    let center = left + Vec2::new(RADIUS, 0.0);
    match shown(&face, name) {
        Shown::Text => disc(painter, center, name, color),
        Shown::Other => other(painter, &face, center, name, color),
        Shown::Key(text) => {
            let text = key(painter, &text);
            let size = Vec2::new(text.size().x + 14.0, RADIUS * 2.0);
            let cap = Rect::from_min_size(Pos2::new(left.x, left.y - RADIUS), size);
            let edge = Stroke::new(1.0_f32, MUTED);
            painter.rect_stroke(cap, 6.0, edge, StrokeKind::Inside);
            painter.galley(cap.center() - text.size() / 2.0, text, TEXT);
        }
        Shown::Caps(all) => {
            let mut x = left.x;
            for parts in all {
                for (i, control) in parts.iter().enumerate() {
                    if i > 0 {
                        let plus = Pos2::new(x + PLUS / 2.0, left.y);
                        let font = theme::semibold(11.0);
                        painter.text(plus, Align2::CENTER_CENTER, "+", font, MUTED);
                        x += PLUS;
                    }
                    // Another button in its place does not take its color.
                    let color = if parts.len() > 1 { MUTED } else { color };
                    cap(painter, &face, Pos2::new(x, left.y), *control, color);
                    x += cap_width(painter, &face, *control);
                }
                x += 3.0;
            }
        }
    }
}

fn key(painter: &Painter, text: &str) -> std::sync::Arc<Galley> {
    painter.layout_no_wrap(text.to_string(), theme::semibold(12.0), TEXT)
}

fn disc(painter: &Painter, center: Pos2, text: &str, color: Color32) {
    painter.circle_filled(center, RADIUS, color);
    let font = theme::heavy(12.0);
    painter.text(center, Align2::CENTER_CENTER, text, font, INK);
}

fn other(painter: &Painter, face: &Face, center: Pos2, name: &str, color: Color32) {
    match name {
        "L" if face.sticks() == 0 => arrows(painter, center, None),
        "L" => {
            painter.circle_stroke(center, 10.0, Stroke::new(1.6_f32, MUTED));
            painter.circle_filled(center, 4.0, MUTED);
        }
        "R" => {
            // The other stick, with its letter.
            painter.circle_stroke(center, 10.0, Stroke::new(1.6_f32, MUTED));
            let font = theme::heavy(10.0);
            painter.text(center, Align2::CENTER_CENTER, "R", font, MUTED);
        }
        // To the left, with the d-pad.
        "DL" => arrows(painter, center, Some(Control::Left)),
        // Up.
        "DU" => arrows(painter, center, Some(Control::Up)),
        "→" | "←" => {
            painter.circle_filled(center, RADIUS, color);
            let ink = Stroke::new(1.8_f32, INK);
            let way = if name == "→" { 1.0 } else { -1.0 };
            let tip = center + Vec2::new(5.0 * way, 0.0);
            painter.line_segment([center - Vec2::new(5.0 * way, 0.0), tip], ink);
            for dy in [-3.5, 3.5] {
                painter.line_segment([tip, tip + Vec2::new(-3.5 * way, dy)], ink);
            }
        }
        _ => disc(painter, center, name, color),
    }
}

/// The d-pad, with one of its arms lit.
fn arrows(painter: &Painter, center: Pos2, lit: Option<Control>) {
    let at = |control: Control| match control {
        Control::Up => Vec2::new(0.0, -6.5),
        Control::Down => Vec2::new(0.0, 6.5),
        Control::Left => Vec2::new(-6.5, 0.0),
        _ => Vec2::new(6.5, 0.0),
    };
    let arm = |by: Vec2, color| {
        let rect = Rect::from_center_size(center + by, Vec2::splat(6.5));
        painter.rect_filled(rect, CornerRadius::same(1), color);
    };
    let rest = if lit.is_some() { FAINT } else { MUTED };
    arm(Vec2::ZERO, rest);
    for control in ARROWS {
        arm(at(control), if lit == Some(control) { TEXT } else { rest });
    }
}

fn small(control: Control) -> bool {
    matches!(control, Control::View | Control::Menu)
}

/// Its symbol instead of its name: View and Menu, without a name of the maker or the user.
fn symbol_of(face: &Face, control: Control) -> bool {
    small(control)
        && face.maker(control) == control.word()
        && face.own(control).is_none_or(|o| o.name.trim().is_empty())
}

pub fn cap_width(painter: &Painter, face: &Face, control: Control) -> f32 {
    let position = face.cross(control);
    let round = ARROWS.contains(&control)
        || symbol_of(face, position)
        || face.own(position).is_some_and(|o| o.image.is_some());
    let name = face.printed(position);
    if round || name.chars().count() <= 2 {
        return RADIUS * 2.0;
    }
    let galley = painter.layout_no_wrap(name, theme::heavy(10.0), INK);
    (galley.size().x + 12.0).max(RADIUS * 2.0)
}

/// One button, from its left edge.
pub fn cap(painter: &Painter, face: &Face, left: Pos2, control: Control, color: Color32) {
    let position = face.cross(control);
    let center = left + Vec2::new(cap_width(painter, face, control) / 2.0, 0.0);
    if ARROWS.contains(&control) {
        arrows(painter, center, Some(control));
        return;
    }
    if let Some(image) = picture(painter, face, position) {
        let rect = Rect::from_center_size(center, Vec2::splat(RADIUS * 2.0));
        paint(painter, &image, rect);
        return;
    }
    let own = face.own(position).and_then(|o| o.color);
    let shapes = face.model.faces == Faces::Shapes;
    if shapes && shape(position).is_some() && face.printed(position) == face.maker(position) {
        painter.circle_filled(center, RADIUS, BODY_KEY);
        painter.circle_stroke(center, RADIUS, Stroke::new(1.0_f32, BORDER));
        let color = own.map_or_else(|| shape_color(position), rgb);
        draw_shape(painter, center, RADIUS * 0.5, position, color);
        return;
    }
    // On a pad of one color its letters have none.
    let plain = face.model.faces == Faces::Plain && shape(position).is_some();
    let color = own.map_or(if plain { MUTED } else { color }, rgb);
    let ink = ink_on(color);
    if symbol_of(face, position) {
        painter.circle_filled(center, RADIUS, color);
        let line = Stroke::new(1.6_f32, ink);
        if position == Control::Menu {
            for dy in [-3.5, 0.0, 3.5] {
                let ends = [center + Vec2::new(-4.5, dy), center + Vec2::new(4.5, dy)];
                painter.line_segment(ends, line);
            }
        } else {
            // The two windows on the button.
            for by in [-1.8, 1.8] {
                let window = Rect::from_center_size(center + Vec2::splat(by), Vec2::new(7.5, 6.5));
                painter.rect_filled(window, CornerRadius::same(1), color);
                painter.rect_stroke(window, CornerRadius::same(1), line, StrokeKind::Middle);
            }
        }
        return;
    }
    let name = face.printed(position);
    if name.chars().count() <= 2 {
        painter.circle_filled(center, RADIUS, color);
        painter.text(center, Align2::CENTER_CENTER, name, theme::heavy(12.0), ink);
    } else {
        let size = Vec2::new(cap_width(painter, face, control), 20.0);
        painter.rect_filled(Rect::from_center_size(center, size), 6.0, color);
        painter.text(center, Align2::CENTER_CENTER, name, theme::heavy(10.0), ink);
    }
}

/// What is on a button of the drawing of the pad, at `radius` around its center.
pub fn mark(
    painter: &Painter,
    face: &Face,
    center: Pos2,
    radius: f32,
    position: Control,
    color: Color32,
) {
    if let Some(image) = picture(painter, face, position) {
        paint(
            painter,
            &image,
            Rect::from_center_size(center, Vec2::splat(radius * 1.7)),
        );
        return;
    }
    let printed = face.printed(position);
    let shapes = face.model.faces == Faces::Shapes && printed == face.maker(position);
    if shapes && shape(position).is_some() {
        draw_shape(painter, center, radius * 0.5, position, color);
        return;
    }
    let size = radius
        * if printed.chars().count() > 2 {
            0.6
        } else {
            0.93
        };
    painter.text(
        center,
        Align2::CENTER_CENTER,
        printed,
        theme::heavy(size),
        color,
    );
}

/// The color of a face button on this pad, `ours` being PadLab's.
pub fn face_color(face: &Face, position: Control, ours: Color32) -> Color32 {
    let own = face.own(position).and_then(|o| o.color);
    own.map_or_else(
        || match face.model.faces {
            Faces::Own => ours,
            Faces::Shapes => shape_color(position),
            Faces::Plain => TEXT,
        },
        rgb,
    )
}

fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// Dark on a light button, light on a dark one.
fn ink_on(color: Color32) -> Color32 {
    // The grays of the interface are see-through and count as light.
    let [r, g, b, a] = color.to_array().map(f32::from);
    let light = (0.299 * r + 0.587 * g + 0.114 * b) / a.max(1.0);
    if light > 0.4 { INK } else { Color32::WHITE }
}

fn shape(position: Control) -> Option<usize> {
    [Control::A, Control::B, Control::X, Control::Y]
        .iter()
        .position(|c| *c == position)
}

fn shape_color(position: Control) -> Color32 {
    shape(position).map_or(TEXT, |at| PAD_FACES[at])
}

/// ✕ ○ □ △.
fn draw_shape(painter: &Painter, c: Pos2, r: f32, position: Control, color: Color32) {
    let line = Stroke::new((r * 0.34).max(1.6), color);
    match position {
        Control::A => {
            let d = r * 0.82;
            painter.line_segment([c - Vec2::splat(d), c + Vec2::splat(d)], line);
            painter.line_segment([c + Vec2::new(d, -d), c + Vec2::new(-d, d)], line);
        }
        Control::B => {
            painter.circle_stroke(c, r, line);
        }
        Control::X => {
            let square = Rect::from_center_size(c, Vec2::splat(r * 1.75));
            painter.rect_stroke(square, CornerRadius::ZERO, line, StrokeKind::Middle);
        }
        _ => {
            let points = [(0.0, -1.1), (1.05, 0.72), (-1.05, 0.72)];
            let points = points.map(|(x, y)| c + Vec2::new(x, y) * r);
            painter.add(Shape::closed_line(points.to_vec(), line));
        }
    }
}

fn paint(painter: &Painter, image: &TextureHandle, rect: Rect) {
    let size = image.resolution_vec2();
    let size = size * (rect.width() / size.x.max(size.y).max(1.0));
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    let rect = Rect::from_center_size(rect.center(), size);
    painter.image(image.id(), rect, uv, Color32::WHITE);
}

/// The user's picture for a button, read once.
fn picture(painter: &Painter, face: &Face, position: Control) -> Option<TextureHandle> {
    type Kept = Mutex<HashMap<u64, Option<TextureHandle>>>;
    static KEPT: OnceLock<Kept> = OnceLock::new();
    let data = face.own(position)?.image.as_ref()?;
    let mut hasher = DefaultHasher::new();
    data.hash(&mut hasher);
    let key = hasher.finish();
    let mut kept = KEPT.get_or_init(Mutex::default).lock().ok()?;
    let read = || {
        let bytes = crate::history::from_base64(data);
        let picture = image::load_from_memory(&bytes).ok()?.into_rgba8();
        let size = [picture.width() as usize, picture.height() as usize];
        let image = ColorImage::from_rgba_unmultiplied(size, &picture);
        let name = format!("button-{key}");
        Some(
            painter
                .ctx()
                .load_texture(name, image, TextureOptions::LINEAR),
        )
    };
    kept.entry(key).or_insert_with(read).clone()
}
