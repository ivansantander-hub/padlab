//! What the buttons of a pad do, in the 17 controls of PadLab. A pad with all of them passes
//! through as it is; in one that lacks some, a button held gives the missing ones, so the rest of
//! the app never has to know.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::input::Control;
use crate::pads::{ARROWS, Face};

/// Held this long alone, the button that stands for LT is LT.
const LAYER: Duration = Duration::from_millis(350);
/// Both held this long are View + Menu.
const PAIR: Duration = Duration::from_millis(500);
/// Held longer than this alone, it was not a tap.
const TAP: Duration = Duration::from_millis(600);

/// The triggers (0–1) and the sticks (−1–1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Analog {
    pub lt: f32,
    pub rt: f32,
    pub left: (f32, f32),
    pub right: (f32, f32),
}

/// A control that went down (`true`) or up.
pub type Change = (Control, bool);

#[derive(Clone, Copy)]
struct Hold {
    since: Instant,
    /// Something was done with it: letting go is not a tap.
    used: bool,
}

#[derive(Default)]
pub struct StandIn {
    layer: Option<Hold>,
    shift: Option<Hold>,
    /// What each button held gave when it went down, to let go of the same.
    given: HashMap<Control, Control>,
    /// View + Menu, held by the two that stand for them.
    pair: Vec<Control>,
    stick: Option<Control>,
}

impl StandIn {
    /// Lets go of everything, when the pad changes.
    pub fn reset(&mut self) -> Vec<Change> {
        let given = std::mem::take(&mut self.given).into_values();
        let pair = std::mem::take(&mut self.pair);
        *self = Self::default();
        given.chain(pair).map(|c| (c, false)).collect()
    }

    pub fn step(
        &mut self,
        face: &Face,
        changes: &[Change],
        analog: Analog,
        now: Instant,
    ) -> (Vec<Change>, Analog) {
        let mut out = Vec::new();
        let mut analog = analog;
        // Without a d-pad the stick is one.
        if !face.has_arrows() && face.sticks() > 0 {
            let pushed = leans(analog.left, self.stick.is_some());
            if pushed != self.stick {
                if let Some(before) = std::mem::replace(&mut self.stick, pushed) {
                    self.change(face, before, false, now, &mut out);
                }
                if let Some(arrow) = pushed {
                    self.change(face, arrow, true, now, &mut out);
                }
            }
            analog.left = (0.0, 0.0);
        }
        for (position, down) in changes {
            // What a simulated pad does not have does nothing.
            if face.has(*position) {
                self.change(face, face.cross(*position), *down, now, &mut out);
            }
        }
        self.hold_both(face, now, &mut out);

        if !face.has(Control::Lt) {
            let alone = self.shift.is_none_or(|s| s.used);
            let on = self.pair.is_empty()
                && self
                    .layer
                    .is_some_and(|l| l.used || (alone && now.duration_since(l.since) >= LAYER));
            analog.lt = f32::from(u8::from(on));
        }
        if !face.has(Control::Rt) {
            let on = self.given.values().any(|c| *c == Control::Rt);
            analog.rt = f32::from(u8::from(on));
        }
        if face.sticks() < 2 {
            analog.right = (0.0, 0.0);
        }
        if face.sticks() == 0 {
            analog.left = (0.0, 0.0);
        }
        (out, analog)
    }

    fn change(
        &mut self,
        face: &Face,
        control: Control,
        down: bool,
        now: Instant,
        out: &mut Vec<Change>,
    ) {
        let own = Hold {
            since: now,
            used: false,
        };
        let is_layer = face.layer == Some(control);
        if is_layer || face.shift == Some(control) {
            let hold = if is_layer {
                &mut self.layer
            } else {
                &mut self.shift
            };
            if down {
                *hold = Some(own);
                return;
            }
            let Some(hold) = hold.take() else { return };
            if let Some(at) = self.pair.iter().position(|c| *c == control) {
                self.pair.remove(at);
                out.push((control, false));
            } else if !hold.used && now.duration_since(hold.since) < TAP {
                // Tapped while the other is held: LT with this button.
                if !is_layer && let Some(layer) = &mut self.layer {
                    layer.used = true;
                }
                out.extend([(control, true), (control, false)]);
            }
            return;
        }
        if !down {
            if let Some(given) = self.given.remove(&control) {
                out.push((given, false));
            }
            return;
        }
        if let Some(layer) = &mut self.layer {
            layer.used = true;
        }
        let given = match &mut self.shift {
            Some(shift) => {
                shift.used = true;
                face.chord(control).unwrap_or(control)
            }
            None => control,
        };
        self.given.insert(control, given);
        out.push((given, true));
    }

    /// View + Menu held together, however this pad gives them.
    fn hold_both(&mut self, face: &Face, now: Instant, out: &mut Vec<Change>) {
        if !self.pair.is_empty() {
            return;
        }
        let long = |hold: &Hold| now.duration_since(hold.since) >= PAIR;
        let held = |c: Control| {
            let by = |role: Option<Control>, hold: &Option<Hold>| {
                role == Some(c) && hold.as_ref().is_some_and(long)
            };
            by(face.layer, &self.layer) || by(face.shift, &self.shift)
        };
        let both = [Control::View, Control::Menu];
        let given = |c: Control| self.given.values().any(|g| *g == c);
        if !both.into_iter().all(|c| held(c) || given(c)) || !both.into_iter().any(held) {
            return;
        }
        // Two buttons held with something else are not the pair.
        let fresh = |hold: &Option<Hold>| hold.as_ref().is_none_or(|h| !h.used);
        if both.into_iter().all(held) && !(fresh(&self.layer) && fresh(&self.shift)) {
            return;
        }
        for hold in [&mut self.layer, &mut self.shift].into_iter().flatten() {
            hold.used = true;
        }
        self.pair = both.into_iter().filter(|c| !given(*c)).collect();
        out.extend(self.pair.iter().map(|c| (*c, true)));
    }
}

/// The arrow a stick leans to; once pushed, it takes less to stay.
fn leans((x, y): (f32, f32), pushed: bool) -> Option<Control> {
    let far = x.abs().max(y.abs());
    if far < if pushed { 0.3 } else { 0.55 } {
        return None;
    }
    let [up, down, left, right] = ARROWS;
    Some(match (y.abs() >= x.abs(), x > 0.0, y > 0.0) {
        (true, _, true) => up,
        (true, _, false) => down,
        (false, true, _) => right,
        (false, false, _) => left,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pads::{MODELS, Prefs, Route, face};

    /// A pad in the hand, simulated: it presses buttons and says what PadLab receives.
    struct Hand {
        face: Face,
        pad: StandIn,
        now: Instant,
        analog: Analog,
        held: Vec<Control>,
    }

    impl Hand {
        fn with(id: &str) -> Self {
            Self {
                face: face(id),
                pad: StandIn::default(),
                now: Instant::now(),
                analog: Analog::default(),
                held: Vec::new(),
            }
        }

        fn send(&mut self, changes: &[Change]) -> (Vec<Change>, Analog) {
            let (out, analog) = self.pad.step(&self.face, changes, self.analog, self.now);
            for (control, down) in &out {
                if *down {
                    assert!(!self.held.contains(control), "{control:?} twice down");
                    self.held.push(*control);
                } else {
                    assert!(self.held.contains(control), "{control:?} was not down");
                    self.held.retain(|c| c != control);
                }
            }
            (out, analog)
        }

        fn wait(&mut self, ms: u64) -> (Vec<Change>, Analog) {
            self.now += Duration::from_millis(ms);
            self.send(&[])
        }

        /// Pushes or lets go of a button, or the stick when it is the d-pad.
        fn button(&mut self, control: Control, down: bool) -> (Vec<Change>, Analog) {
            if ARROWS.contains(&control) && !self.face.has_arrows() {
                let to = match control {
                    Control::Up => (0.0, 1.0),
                    Control::Down => (0.0, -1.0),
                    Control::Left => (-1.0, 0.0),
                    _ => (1.0, 0.0),
                };
                self.analog.left = if down { to } else { (0.0, 0.0) };
                return self.send(&[]);
            }
            match control {
                Control::Lt => self.analog.lt = f32::from(u8::from(down)),
                Control::Rt => self.analog.rt = f32::from(u8::from(down)),
                _ => {}
            }
            self.send(&[(control, down)])
        }
    }

    #[test]
    fn a_whole_pad_passes_as_it_is() {
        for id in ["xbox", "ps5", "ps4", "ps3", "switch-pro", "stadia"] {
            let mut hand = Hand::with(id);
            hand.analog = Analog {
                lt: 0.3,
                rt: 0.7,
                left: (0.9, -0.2),
                right: (0.1, 0.4),
            };
            for control in Control::ALL {
                for down in [true, false] {
                    let got = hand.send(&[(control, down)]);
                    assert_eq!(got, (vec![(control, down)], hand.analog), "{id}");
                }
            }
        }
    }

    /// On every simulated pad, each control arrives, alone and with LT, and nothing is left down.
    #[test]
    fn every_pad_gives_every_control() {
        for model in &MODELS {
            for control in Control::ALL {
                if control == Control::Home || control == Control::Lt {
                    continue;
                }
                for layer in [false, true] {
                    let mut hand = Hand::with(model.id);
                    if hand.face.route(control) == Route::None {
                        continue;
                    }
                    let name = format!("{} {control:?} with LT: {layer}", model.id);
                    let lt = match hand.face.route(Control::Lt) {
                        Route::Held(by) => by,
                        _ => Control::Lt,
                    };
                    // It cannot be held and pressed at once.
                    let parts = hand.face.parts(control);
                    if layer && parts.contains(&lt) {
                        continue;
                    }
                    if layer {
                        hand.button(lt, true);
                    }
                    let mut got = Vec::new();
                    let mut analog = Analog::default();
                    for (down, parts) in [
                        (true, parts.clone()),
                        (false, parts.iter().rev().copied().collect()),
                    ] {
                        for part in parts {
                            hand.wait(40);
                            let (out, now) = hand.button(part, down);
                            if out.contains(&(control, true)) {
                                analog = now;
                            }
                            got.extend(out);
                        }
                    }
                    if layer {
                        hand.button(lt, false);
                    }
                    let presses: Vec<Control> = got
                        .iter()
                        .filter(|(c, down)| *down && *c != Control::Lt)
                        .map(|(c, _)| *c)
                        .collect();
                    assert_eq!(presses, [control], "{name}");
                    assert_eq!(analog.lt > 0.5, layer, "{name}");
                    assert_eq!(analog.rt > 0.5, control == Control::Rt, "{name}");
                    assert!(hand.held.is_empty(), "{name}: {:?}", hand.held);
                }
            }
        }
    }

    #[test]
    fn double_lb_opens_the_panel_on_a_nes_pad() {
        let mut hand = Hand::with("nes");
        hand.button(Control::Menu, true);
        let mut downs = 0;
        for _ in 0..2 {
            hand.wait(60);
            let (out, _) = hand.button(Control::Up, true);
            downs += out.iter().filter(|c| **c == (Control::Lb, true)).count();
            hand.wait(60);
            hand.button(Control::Up, false);
        }
        assert_eq!(downs, 2);
        // And the button held does nothing of its own.
        assert!(hand.button(Control::Menu, false).0.is_empty());
    }

    #[test]
    fn select_held_is_lt_and_tapped_is_itself() {
        let mut hand = Hand::with("nes");
        assert!(hand.button(Control::View, true).0.is_empty());
        assert!(hand.wait(100).1.lt < 0.5);
        assert!(hand.wait(300).1.lt > 0.5);
        hand.wait(400);
        assert!(hand.button(Control::View, false).0.is_empty());
        hand.button(Control::View, true);
        hand.wait(80);
        let tap = hand.button(Control::View, false).0;
        assert_eq!(tap, [(Control::View, true), (Control::View, false)]);
    }

    #[test]
    fn view_and_menu_can_be_held_on_every_pad() {
        for model in &MODELS {
            let mut hand = Hand::with(model.id);
            let mut buttons = hand.face.parts(Control::View);
            for part in hand.face.parts(Control::Menu) {
                if !buttons.contains(&part) {
                    buttons.push(part);
                }
            }
            for button in &buttons {
                hand.button(*button, true);
            }
            hand.wait(600);
            for control in [Control::View, Control::Menu] {
                assert!(hand.held.contains(&control), "{}: {control:?}", model.id);
            }
            for button in buttons.iter().rev() {
                hand.button(*button, false);
            }
            assert!(hand.held.is_empty(), "{}: {:?}", model.id, hand.held);
        }
    }

    #[test]
    fn a_simulated_pad_ignores_the_buttons_it_lacks() {
        let mut hand = Hand::with("snes");
        hand.analog.right = (1.0, 0.0);
        let (out, analog) = hand.send(&[(Control::R3, true)]);
        assert!(out.is_empty());
        assert_eq!(analog.right, (0.0, 0.0));
    }

    #[test]
    fn by_letter_nintendo_crosses_the_buttons() {
        let prefs = Prefs {
            by_letter: true,
            ..Prefs::default()
        };
        let mut hand = Hand::with("switch-pro");
        hand.face = Face::new(hand.face.model, None, &prefs);
        assert_eq!(hand.button(Control::B, true).0, [(Control::A, true)]);
    }

    #[test]
    fn changing_the_pad_lets_go_of_everything() {
        let mut hand = Hand::with("nes");
        hand.button(Control::Menu, true);
        hand.button(Control::Up, true);
        assert_eq!(hand.pad.reset(), [(Control::Lb, false)]);
    }
}
