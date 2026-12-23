//! Vector illustrations: the live controller, the stick precision plot and the rumble waveform.

use std::f32::consts::TAU;
use std::time::Instant;

use eframe::egui::{Align2, Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};

use super::glyphs;
use super::theme::{
    self, AMBER, BLUE, BODY, BODY_EDGE, BODY_HOLE, BODY_KEY, BORDER, CYAN, FAINT, GREEN, MUTED,
    RED, TEXT, WELL, accent,
};
use super::widgets::lerp_color;
use crate::analysis::{SECTORS, StickAnalyzer};
use crate::input::{Control, InputState};
use crate::pads::{Face, Faces, Layout};
use crate::rumble::Segment;

/// Maps the 600×380 design space onto `rect`, keeping proportions.
struct Space {
    origin: Pos2,
    scale: f32,
}

impl Space {
    fn new(rect: Rect) -> Self {
        let scale = (rect.width() / 600.0).min(rect.height() / 380.0);
        let origin = rect.center() - Vec2::new(300.0, 190.0) * scale;
        Self { origin, scale }
    }
    fn p(&self, x: f32, y: f32) -> Pos2 {
        self.origin + Vec2::new(x, y) * self.scale
    }
    fn s(&self, v: f32) -> f32 {
        v * self.scale
    }
    fn rect(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(self.p(x0, y0), self.p(x1, y1))
    }
}

fn state_fill(state: &InputState, control: Control, idle: Color32, active: Color32) -> Color32 {
    if state.pressed.contains(&control) {
        active
    } else {
        idle
    }
}

fn tested_ring(painter: &Painter, state: &InputState, control: Control, center: Pos2, radius: f32) {
    if state.seen.contains(&control) && !state.pressed.contains(&control) {
        painter.circle_stroke(
            center,
            radius,
            Stroke::new(1.5_f32, GREEN.gamma_multiply(0.55)),
        );
    }
}

/// The whole pad, lit by what is pressed right now; tested controls keep a green rim.
/// The centers of the d-pad and of the sticks in the 600×380 design space.
fn places(face: &Face) -> [(f32, f32); 3] {
    match face.model.layout {
        Layout::Offset => [(240.0, 226.0), (190.0, 150.0), (362.0, 226.0)],
        Layout::Level => [(182.0, 150.0), (238.0, 226.0), (362.0, 226.0)],
    }
}

/// Center and radius of each control in the 600×380 design space.
fn anchor(face: &Face, control: Control) -> (f32, f32, f32) {
    let [cross, left, right] = places(face);
    match control {
        Control::A => (418.0, 178.0, 16.0),
        Control::B => (446.0, 150.0, 16.0),
        Control::X => (390.0, 150.0, 16.0),
        Control::Y => (418.0, 122.0, 16.0),
        Control::Lb => (188.0, 63.0, 30.0),
        Control::Rb => (412.0, 63.0, 30.0),
        Control::Lt => (190.0, 41.0, 28.0),
        Control::Rt => (410.0, 41.0, 28.0),
        Control::L3 => (left.0, left.1, 40.0),
        Control::R3 => (right.0, right.1, 40.0),
        Control::View => (262.0, 150.0, 14.0),
        Control::Menu => (338.0, 150.0, 14.0),
        Control::Home => (300.0, 112.0, 20.0),
        Control::Up => (cross.0, cross.1 - 19.5, 13.0),
        Control::Down => (cross.0, cross.1 + 19.5, 13.0),
        Control::Left => (cross.0 - 19.5, cross.1, 13.0),
        Control::Right => (cross.0 + 19.5, cross.1, 13.0),
    }
}

/// The whole pad, lit by what is pressed right now; tested controls keep a green rim, each press
/// sends out a ripple, and `highlight` pulses on the control the guided test asks for next.
pub fn controller(
    painter: &Painter,
    rect: Rect,
    state: &InputState,
    highlight: Option<Control>,
    now: Instant,
) {
    let sp = Space::new(rect);
    let face = &crate::pads::active();
    let shadow = Color32::from_black_alpha(110);
    let body_shapes = |painter: &Painter, offset: Vec2, fill: Color32| {
        painter.rect_filled(
            sp.rect(118.0, 72.0, 482.0, 238.0).translate(offset),
            sp.s(78.0),
            fill,
        );
        painter.circle_filled(sp.p(168.0, 250.0) + offset, sp.s(86.0), fill);
        painter.circle_filled(sp.p(432.0, 250.0) + offset, sp.s(86.0), fill);
        painter.rect_filled(
            sp.rect(160.0, 150.0, 440.0, 262.0).translate(offset),
            sp.s(40.0),
            fill,
        );
    };
    // Triggers and bumpers sit behind the body.
    for (left, trigger) in [(true, &state.lt), (false, &state.rt)] {
        let control = if left { Control::Lt } else { Control::Rt };
        if face.has(control) {
            let x = if left { 160.0 } else { 380.0 };
            let r = sp.rect(x, 22.0, x + 60.0, 60.0);
            painter.rect_filled(r, sp.s(12.0), WELL);
            let fill_h = r.height() * trigger.value;
            if fill_h > 0.5 {
                painter.rect_filled(
                    Rect::from_min_max(Pos2::new(r.left(), r.bottom() - fill_h), r.right_bottom()),
                    sp.s(12.0),
                    lerp_color(accent(), CYAN, trigger.value),
                );
            }
            painter.rect_stroke(
                r,
                sp.s(12.0),
                Stroke::new(1.0_f32, BORDER),
                StrokeKind::Inside,
            );
            let color = if state.seen.contains(&control) {
                GREEN
            } else {
                MUTED
            };
            painter.text(
                r.center_top() - Vec2::new(0.0, sp.s(10.0)),
                Align2::CENTER_CENTER,
                face.printed(control),
                theme::semibold(sp.s(12.0)),
                color,
            );
        }
        let bx = if left { 138.0 } else { 362.0 };
        let bumper = if left { Control::Lb } else { Control::Rb };
        if !face.has(bumper) {
            continue;
        }
        let br = sp.rect(bx, 50.0, bx + 100.0, 76.0);
        painter.rect_filled(
            br,
            sp.s(13.0),
            state_fill(state, bumper, BODY_EDGE, accent()),
        );
        if state.seen.contains(&bumper) && !state.pressed.contains(&bumper) {
            painter.rect_stroke(
                br,
                sp.s(13.0),
                Stroke::new(1.5_f32, GREEN.gamma_multiply(0.55)),
                StrokeKind::Inside,
            );
        }
    }
    body_shapes(painter, Vec2::new(0.0, sp.s(10.0)), shadow);
    body_shapes(painter, Vec2::ZERO, BODY_EDGE);
    body_shapes(painter, Vec2::new(0.0, sp.s(2.5)), BODY);

    // The sticks this pad has, where it has them.
    let [cross, left_at, right_at] = places(face);
    let sticks = [(true, left_at), (false, right_at)];
    for (left, center) in sticks.into_iter().take(usize::from(face.sticks())) {
        let c = sp.p(center.0, center.1);
        let analyzer = if left { &state.left } else { &state.right };
        let click = if left { Control::L3 } else { Control::R3 };
        painter.circle_filled(c, sp.s(38.0), WELL);
        painter.circle_stroke(c, sp.s(38.0), Stroke::new(1.0_f32, BORDER));
        let v = analyzer.position;
        let cap = c + Vec2::new(v.x, -v.y) * sp.s(16.0);
        let fill = if state.pressed.contains(&click) {
            accent()
        } else {
            BODY_KEY
        };
        painter.circle_filled(
            cap + Vec2::new(0.0, sp.s(3.0)),
            sp.s(26.0),
            Color32::from_black_alpha(90),
        );
        painter.circle_filled(cap, sp.s(26.0), fill);
        painter.circle_stroke(
            cap,
            sp.s(19.0),
            Stroke::new(sp.s(2.0), Color32::from_white_alpha(18)),
        );
        tested_ring(painter, state, click, c, sp.s(42.0));
    }

    // D-pad.
    if face.has_arrows() {
        let dc = sp.p(cross.0, cross.1);
        let arm = sp.s(17.0);
        painter.circle_filled(dc, sp.s(44.0), Color32::from_black_alpha(40));
        for (control, dir) in [
            (Control::Up, Vec2::new(0.0, -1.0)),
            (Control::Down, Vec2::new(0.0, 1.0)),
            (Control::Left, Vec2::new(-1.0, 0.0)),
            (Control::Right, Vec2::new(1.0, 0.0)),
        ] {
            let center = dc + dir * arm * 1.15;
            let r = Rect::from_center_size(center, Vec2::splat(arm * 1.25));
            painter.rect_filled(r, sp.s(5.0), state_fill(state, control, BODY_KEY, accent()));
            if state.seen.contains(&control) && !state.pressed.contains(&control) {
                painter.rect_stroke(
                    r,
                    sp.s(5.0),
                    Stroke::new(1.5_f32, GREEN.gamma_multiply(0.55)),
                    StrokeKind::Outside,
                );
            }
            let tip = center + dir * arm * 0.32;
            let side = Vec2::new(-dir.y, dir.x) * arm * 0.26;
            let base = center - dir * arm * 0.12;
            painter.add(Shape::convex_polygon(
                vec![tip, base + side, base - side],
                Color32::from_white_alpha(70),
                Stroke::NONE,
            ));
        }
        painter.rect_filled(
            Rect::from_center_size(dc, Vec2::splat(arm * 1.25)),
            sp.s(3.0),
            BODY_KEY,
        );
    }

    // Face buttons.
    let fc = (418.0, 150.0);
    for (control, dx, dy, color) in [
        (Control::A, 0.0, 28.0, GREEN),
        (Control::B, 28.0, 0.0, RED),
        (Control::X, -28.0, 0.0, BLUE),
        (Control::Y, 0.0, -28.0, AMBER),
    ] {
        if !face.has(control) {
            continue;
        }
        let color = glyphs::face_color(face, control, color);
        let c = sp.p(fc.0 + dx, fc.1 + dy);
        let pressed = state.pressed.contains(&control);
        painter.circle_filled(
            c + Vec2::new(0.0, sp.s(2.5)),
            sp.s(15.0),
            Color32::from_black_alpha(90),
        );
        painter.circle_filled(c, sp.s(15.0), if pressed { color } else { BODY_HOLE });
        if pressed {
            painter.circle_stroke(
                c,
                sp.s(21.0),
                Stroke::new(sp.s(3.0), color.gamma_multiply(0.35)),
            );
        }
        let light = face.model.faces != Faces::Own;
        let letter = match (pressed, light) {
            (true, true) => theme::INK,
            (true, false) => Color32::WHITE,
            (false, _) => color,
        };
        glyphs::mark(painter, face, c, sp.s(15.0), control, letter);
        tested_ring(painter, state, control, c, sp.s(18.5));
    }

    // View / Home / Menu.
    for (control, x) in [(Control::View, 262.0), (Control::Menu, 338.0)] {
        if !face.has(control) {
            continue;
        }
        let r = Rect::from_center_size(sp.p(x, 150.0), Vec2::new(sp.s(22.0), sp.s(13.0)));
        painter.rect_filled(r, sp.s(6.0), state_fill(state, control, BODY_KEY, accent()));
        if state.seen.contains(&control) && !state.pressed.contains(&control) {
            painter.rect_stroke(
                r,
                sp.s(6.0),
                Stroke::new(1.5_f32, GREEN.gamma_multiply(0.55)),
                StrokeKind::Outside,
            );
        }
    }
    if face.has(Control::Home) {
        let home = sp.p(300.0, 112.0);
        let home_on = state.pressed.contains(&Control::Home);
        if home_on {
            painter.circle_filled(home, sp.s(28.0), accent().gamma_multiply(0.25));
        }
        painter.circle_filled(home, sp.s(18.0), if home_on { accent() } else { BODY_HOLE });
        painter.circle_stroke(
            home,
            sp.s(10.0),
            Stroke::new(sp.s(2.0), if home_on { Color32::WHITE } else { FAINT }),
        );
        tested_ring(painter, state, Control::Home, home, sp.s(21.5));
    }

    // Press ripples.
    for (control, at) in &state.pressed_at {
        let age = now.duration_since(*at).as_secs_f32();
        if age < 0.45 {
            let (x, y, r) = anchor(face, *control);
            let t = age / 0.45;
            painter.circle_stroke(
                sp.p(x, y),
                sp.s(r + 22.0 * t),
                Stroke::new(sp.s(3.0) * (1.0 - t), accent().gamma_multiply(1.0 - t)),
            );
        }
    }
    // Guided-test target: a breathing ring and a label.
    if let Some(control) = highlight {
        let (x, y, r) = anchor(face, control);
        let breath = (now.duration_since(state.started).as_secs_f32() * 4.0).sin() * 0.5 + 0.5;
        let c = sp.p(x, y);
        painter.circle_filled(c, sp.s(r + 10.0), CYAN.gamma_multiply(0.08 + 0.1 * breath));
        painter.circle_stroke(
            c,
            sp.s(r + 6.0 + 4.0 * breath),
            Stroke::new(sp.s(3.0), CYAN.gamma_multiply(0.6 + 0.4 * breath)),
        );
        let label_pos = c + Vec2::new(0.0, -sp.s(r + 24.0));
        let name = face.printed(control);
        let width = sp.s(18.0) + name.chars().count() as f32 * sp.s(8.0);
        painter.rect_filled(
            Rect::from_center_size(label_pos, Vec2::new(width, sp.s(22.0))),
            sp.s(11.0),
            CYAN,
        );
        painter.text(
            label_pos,
            Align2::CENTER_CENTER,
            name,
            theme::semibold(sp.s(12.0)),
            Color32::from_rgb(8, 20, 28),
        );
    }
}

/// The precision plot: ideal circle, reached rim (72 sectors), deadzone, fading trail and dot.
pub fn stick_plot(
    painter: &Painter,
    rect: Rect,
    analyzer: &StickAnalyzer,
    now: Instant,
    color: Color32,
) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) / 2.0 - 8.0;
    painter.circle_filled(c, r, WELL);
    for f in [0.25, 0.5, 0.75] {
        painter.circle_stroke(c, r * f, Stroke::new(1.0_f32, Color32::from_white_alpha(8)));
    }
    painter.line_segment(
        [c - Vec2::new(r, 0.0), c + Vec2::new(r, 0.0)],
        Stroke::new(1.0_f32, Color32::from_white_alpha(10)),
    );
    painter.line_segment(
        [c - Vec2::new(0.0, r), c + Vec2::new(0.0, r)],
        Stroke::new(1.0_f32, Color32::from_white_alpha(10)),
    );
    // Reached rim as a filled polygon from sectors.
    let reached: Vec<Pos2> = (0..SECTORS)
        .filter(|i| analyzer.sectors[*i] > 0.0)
        .map(|i| {
            let a = (i as f32 + 0.5) / SECTORS as f32 * TAU;
            c + Vec2::new(a.cos(), -a.sin()) * r * analyzer.sectors[i].min(1.25) / 1.12
        })
        .collect();
    if reached.len() >= 3 {
        painter.add(Shape::closed_line(
            reached.clone(),
            Stroke::new(2.0_f32, color),
        ));
        for p in &reached {
            painter.circle_filled(*p, 1.8, color);
        }
    }
    // Ideal unit circle (drawn at 1/1.12 so overshoot stays visible).
    let unit = r / 1.12;
    painter.circle_stroke(c, unit, Stroke::new(1.0_f32, Color32::from_white_alpha(40)));
    if let Some(deadzone) = analyzer.suggested_deadzone() {
        painter.circle_filled(c, unit * deadzone, AMBER.gamma_multiply(0.12));
        painter.circle_stroke(
            c,
            unit * deadzone,
            Stroke::new(1.0_f32, AMBER.gamma_multiply(0.7)),
        );
    }
    // Trail.
    let points: Vec<(Pos2, f32)> = analyzer
        .trail
        .iter()
        .map(|(v, t)| {
            (
                c + Vec2::new(v.x, -v.y) * unit,
                1.0 - now.duration_since(*t).as_secs_f32() / 0.45,
            )
        })
        .collect();
    for pair in points.windows(2) {
        let alpha = pair[1].1.clamp(0.0, 1.0);
        painter.line_segment(
            [pair[0].0, pair[1].0],
            Stroke::new(3.0 * alpha + 0.5, CYAN.gamma_multiply(alpha)),
        );
    }
    let v = analyzer.position;
    let dot = c + Vec2::new(v.x, -v.y) * unit;
    painter.circle_filled(dot, 10.0, CYAN.gamma_multiply(0.25));
    painter.circle_filled(dot, 5.5, TEXT);
}

/// Intensity over time for a pattern, with an optional playhead (0–1).
pub fn waveform(
    painter: &Painter,
    rect: Rect,
    segments: &[Segment],
    length: f32,
    strength: f32,
    playhead: Option<f32>,
    compact: bool,
) {
    painter.rect_filled(rect, 10.0, WELL);
    if length <= 0.0 {
        return;
    }
    let bars = if compact { 48 } else { 110 };
    let gap = if compact { 1.5 } else { 2.0 };
    let width = (rect.width() - 16.0) / bars as f32;
    let inner = rect.shrink2(Vec2::new(8.0, 8.0));
    for i in 0..bars {
        let t = (i as f32 + 0.5) / bars as f32 * length;
        let level = segments
            .iter()
            .filter(|s| t >= s.start && t <= s.start + s.seconds)
            .map(|s| {
                let ramp = if s.ramp {
                    0.05 + 0.95 * (t - s.start) / s.seconds.max(0.001)
                } else {
                    1.0
                };
                s.intensity * ramp
            })
            .fold(0.0, f32::max)
            * strength;
        let x = inner.left() + width * i as f32;
        let h = (inner.height() * level).max(2.0);
        let played = playhead.is_some_and(|p| (i as f32 / bars as f32) <= p);
        let color = if level <= 0.01 {
            Color32::from_white_alpha(14)
        } else if played {
            CYAN
        } else {
            lerp_color(accent(), CYAN, i as f32 / bars as f32).gamma_multiply(0.85)
        };
        let bar = Rect::from_min_max(
            Pos2::new(x + gap / 2.0, inner.center().y - h / 2.0),
            Pos2::new(x + width - gap / 2.0, inner.center().y + h / 2.0),
        );
        painter.rect_filled(bar, 2.0, color);
    }
    if let Some(p) = playhead {
        let x = inner.left() + inner.width() * p.clamp(0.0, 1.0);
        painter.line_segment(
            [
                Pos2::new(x, rect.top() + 4.0),
                Pos2::new(x, rect.bottom() - 4.0),
            ],
            Stroke::new(2.0_f32, TEXT),
        );
    }
}
