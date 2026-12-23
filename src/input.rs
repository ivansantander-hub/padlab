//! Input state shared by every view, fed either by gilrs (a real pad) or by the demo source.

use std::collections::{HashMap, HashSet, VecDeque};
use std::f32::consts::TAU;
use std::time::{Instant, SystemTime};

use eframe::egui::Vec2;
use gilrs::ev::filter::{Filter, axis_dpad_to_button};
use gilrs::{Axis, Button, EventType, Gilrs, GilrsBuilder};

use crate::analysis::{RateMeter, StickAnalyzer, TriggerAnalyzer};

#[derive(
    Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Control {
    A,
    B,
    X,
    Y,
    Lb,
    Rb,
    Lt,
    Rt,
    L3,
    R3,
    View,
    Menu,
    Home,
    Up,
    Down,
    Left,
    Right,
}

impl Control {
    pub const ALL: [Control; 17] = [
        Control::A,
        Control::B,
        Control::X,
        Control::Y,
        Control::Lb,
        Control::Rb,
        Control::Lt,
        Control::Rt,
        Control::L3,
        Control::R3,
        Control::View,
        Control::Menu,
        Control::Home,
        Control::Up,
        Control::Down,
        Control::Left,
        Control::Right,
    ];

    /// What the pad in the hand calls it: «LB», «L1», or «START + ↑» when it lacks it.
    pub fn label(self) -> &'static str {
        crate::pads::label(self)
    }

    /// Its short name in the code and in the texts, the same on every pad.
    pub const fn token(self) -> &'static str {
        match self {
            Control::View => "VIEW",
            Control::Menu => "MENU",
            Control::Home => "HOME",
            Control::Up => "UP",
            Control::Down => "DOWN",
            Control::Left => "LEFT",
            Control::Right => "RIGHT",
            Control::A => "A",
            Control::B => "B",
            Control::X => "X",
            Control::Y => "Y",
            Control::Lb => "LB",
            Control::Rb => "RB",
            Control::Lt => "LT",
            Control::Rt => "RT",
            Control::L3 => "L3",
            Control::R3 => "R3",
        }
    }

    /// Its name on the pad PadLab is made for, in the language of the interface.
    pub fn word(self) -> &'static str {
        match self {
            Control::View => t!("input.control_view"),
            Control::Menu => t!("input.control_menu"),
            Control::Up => t!("input.control_up"),
            Control::Down => t!("input.control_down"),
            Control::Left => t!("input.control_left"),
            Control::Right => t!("input.control_right"),
            Control::Home => "Home",
            other => other.token(),
        }
    }

    fn button(self) -> Button {
        match self {
            Control::A => Button::South,
            Control::B => Button::East,
            Control::X => Button::West,
            Control::Y => Button::North,
            Control::Lb => Button::LeftTrigger,
            Control::Rb => Button::RightTrigger,
            Control::Lt => Button::LeftTrigger2,
            Control::Rt => Button::RightTrigger2,
            Control::L3 => Button::LeftThumb,
            Control::R3 => Button::RightThumb,
            Control::View => Button::Select,
            Control::Menu => Button::Start,
            Control::Home => Button::Mode,
            Control::Up => Button::DPadUp,
            Control::Down => Button::DPadDown,
            Control::Left => Button::DPadLeft,
            Control::Right => Button::DPadRight,
        }
    }

    pub fn from_button(button: Button) -> Option<Control> {
        Some(match button {
            Button::South => Control::A,
            Button::East => Control::B,
            Button::West => Control::X,
            Button::North => Control::Y,
            Button::LeftTrigger => Control::Lb,
            Button::RightTrigger => Control::Rb,
            Button::LeftTrigger2 => Control::Lt,
            Button::RightTrigger2 => Control::Rt,
            Button::LeftThumb => Control::L3,
            Button::RightThumb => Control::R3,
            Button::Select => Control::View,
            Button::Start => Control::Menu,
            Button::Mode => Control::Home,
            Button::DPadUp => Control::Up,
            Button::DPadDown => Control::Down,
            Button::DPadLeft => Control::Left,
            Button::DPadRight => Control::Right,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    Button,
    System,
    Rumble,
}

/// One line of the event log. `text` is written in the interface language of the moment it was
/// logged; lines logged before a language switch keep their language.
pub struct LogEntry {
    pub at: Instant,
    pub kind: EventKind,
    pub text: String,
}

pub struct InputState {
    pub started: Instant,
    pub pad_name: Option<String>,
    pub pressed: HashSet<Control>,
    pub seen: HashSet<Control>,
    pub presses: HashMap<Control, u32>,
    /// When each control was last pressed (drives the press ripple).
    pub pressed_at: HashMap<Control, Instant>,
    pub left: StickAnalyzer,
    pub right: StickAnalyzer,
    pub lt: TriggerAnalyzer,
    pub rt: TriggerAnalyzer,
    pub rate: RateMeter,
    pub log: VecDeque<LogEntry>,
    left_raw: Vec2,
    right_raw: Vec2,
}

impl InputState {
    pub fn new() -> Self {
        Self {
            started: Instant::now(),
            pad_name: None,
            pressed: HashSet::new(),
            seen: HashSet::new(),
            presses: HashMap::new(),
            pressed_at: HashMap::new(),
            left: StickAnalyzer::default(),
            right: StickAnalyzer::default(),
            lt: TriggerAnalyzer::default(),
            rt: TriggerAnalyzer::default(),
            rate: RateMeter::default(),
            log: VecDeque::new(),
            left_raw: Vec2::ZERO,
            right_raw: Vec2::ZERO,
        }
    }

    pub fn push_log(&mut self, kind: EventKind, text: String) {
        self.log.push_front(LogEntry {
            at: Instant::now(),
            kind,
            text,
        });
        self.log.truncate(200);
    }

    pub fn press(&mut self, control: Control, detail: &str) {
        if self.pressed.insert(control) {
            self.seen.insert(control);
            *self.presses.entry(control).or_default() += 1;
            self.pressed_at.insert(control, Instant::now());
            let name = crate::pads::active().printed(control);
            self.push_log(EventKind::Button, format!("{name}{detail}"));
        }
    }

    pub fn release(&mut self, control: Control) {
        self.pressed.remove(&control);
    }

    fn stick(&mut self, left: bool, axis_x: Option<f32>, axis_y: Option<f32>, at: Instant) {
        let raw = if left {
            &mut self.left_raw
        } else {
            &mut self.right_raw
        };
        if let Some(x) = axis_x {
            raw.x = x;
        }
        if let Some(y) = axis_y {
            raw.y = y;
        }
        let value = *raw;
        if left {
            self.left.feed(value, at)
        } else {
            self.right.feed(value, at)
        }
        self.rate.record(at);
    }

    fn trigger(&mut self, left: bool, value: f32, at: Instant) {
        if left {
            self.lt.feed(value)
        } else {
            self.rt.feed(value)
        }
        self.rate.record(at);
    }

    pub fn tick(&mut self, now: Instant) {
        self.left.tick(now);
        self.right.tick(now);
        self.rate.tick(now);
    }

    pub fn reset_measurements(&mut self) {
        self.seen.clear();
        self.presses.clear();
        self.left.reset();
        self.right.reset();
        self.lt = TriggerAnalyzer::default();
        self.rt = TriggerAnalyzer::default();
    }
}

/// gilrs without its default deadzone and jitter filters: precision tests need the raw values
/// (a deadzone would hide drift, the jitter filter would hide noise and drop events).
pub fn raw_gilrs() -> Gilrs {
    match GilrsBuilder::new().with_default_filters(false).build() {
        Ok(gilrs) => gilrs,
        Err(gilrs::Error::NotImplemented(dummy)) => dummy,
        Err(error) => panic!("gamepad backend failed: {error}"),
    }
}

/// The pad as PadLab looks it up: its name, its USB numbers and what its driver says it lacks.
pub fn device(pad: &gilrs::Gamepad<'_>) -> crate::pads::Device {
    // Only a pad of the database says it: the rest give whatever arrives.
    let lacks = (pad.mapping_source() == gilrs::MappingSource::SdlMappings).then(|| {
        let has = |control: Control| {
            let axis = |a: Axis| pad.axis_code(a).is_some();
            pad.button_code(control.button()).is_some()
                || match control {
                    Control::Lt => axis(Axis::LeftZ),
                    Control::Rt => axis(Axis::RightZ),
                    Control::Up | Control::Down => axis(Axis::DPadY),
                    Control::Left | Control::Right => axis(Axis::DPadX),
                    _ => false,
                }
        };
        Control::ALL.into_iter().filter(|c| !has(*c)).collect()
    });
    crate::pads::Device {
        name: pad.name().to_string(),
        ids: pad.vendor_id().zip(pad.product_id()),
        lacks,
    }
}

/// Moves every pending gilrs event into `state`.
pub fn poll_gilrs(gilrs: &mut Gilrs, state: &mut InputState) {
    let now = Instant::now();
    let wall = SystemTime::now();
    let face = crate::pads::active();
    while let Some(raw) = gilrs.next_event() {
        // Keep only the filter that turns a hat/axis d-pad into d-pad buttons.
        let Some(event) = Some(raw).filter_ev(&axis_dpad_to_button, gilrs) else {
            continue;
        };
        // Events are drained once per frame; recover when each really happened.
        let age = wall.duration_since(event.time).unwrap_or_default();
        let at = now.checked_sub(age).unwrap_or(now);
        match event.event {
            EventType::Connected => {
                let name = gilrs.gamepad(event.id).name().to_string();
                state.push_log(EventKind::System, t!("input.connected", name = name));
                state.pad_name = Some(name);
            }
            EventType::Disconnected => {
                state.push_log(EventKind::System, t!("input.disconnected").into());
                state.pad_name = None;
                state.pressed.clear();
            }
            EventType::ButtonPressed(button, code) => {
                if let Some(control) = Control::from_button(button) {
                    // A simulated pad does not have it.
                    if face.has(control) {
                        state.press(control, &t!("input.code_detail", code = code));
                    }
                } else {
                    state.push_log(EventKind::Button, t!("input.unnamed_button", code = code));
                }
            }
            EventType::ButtonReleased(button, _) => {
                if let Some(control) = Control::from_button(button) {
                    state.release(control);
                }
            }
            EventType::ButtonChanged(Button::LeftTrigger2, value, _) => {
                state.trigger(true, value, at)
            }
            EventType::ButtonChanged(Button::RightTrigger2, value, _) => {
                state.trigger(false, value, at)
            }
            EventType::AxisChanged(axis, value, _) => match axis {
                Axis::LeftStickX => state.stick(true, Some(value), None, at),
                Axis::LeftStickY => state.stick(true, None, Some(value), at),
                Axis::RightStickX => state.stick(false, Some(value), None, at),
                Axis::RightStickY => state.stick(false, None, Some(value), at),
                Axis::LeftZ => state.trigger(true, (value + 1.0) / 2.0, at),
                Axis::RightZ => state.trigger(false, (value + 1.0) / 2.0, at),
                _ => {}
            },
            _ => {}
        }
    }
}

/// Synthetic pad for `--demo`: sweeps the sticks, squeezes the triggers and walks every button.
pub struct Demo {
    started: Instant,
    step: usize,
    next_press: f32,
}

impl Demo {
    pub fn new(state: &mut InputState) -> Self {
        state.pad_name = Some(t!("input.demo_pad").into());
        state.push_log(EventKind::System, t!("input.demo_mode").into());
        Self {
            started: Instant::now(),
            step: 0,
            next_press: 0.6,
        }
    }

    pub fn step(&mut self, state: &mut InputState) {
        // The demo pad's name follows the interface language.
        let name = t!("input.demo_pad");
        if state.pad_name.as_deref() != Some(name) {
            state.pad_name = Some(name.into());
        }
        let now = Instant::now();
        let t = now.duration_since(self.started).as_secs_f32();
        // Left stick: full-rim circles for 6 s, then rests with a little drift.
        let left = if t % 9.0 < 6.0 {
            let a = t * TAU / 2.0;
            Vec2::new(a.cos(), a.sin()) * (0.97 + 0.04 * (a * 3.0).sin())
        } else {
            Vec2::new(0.025, -0.012)
        };
        // Right stick: a figure eight.
        let b = t * TAU / 3.0;
        let right = Vec2::new(b.sin(), (2.0 * b).sin() * 0.7);
        state.stick(true, Some(left.x), Some(left.y), now);
        state.stick(false, Some(right.x), Some(right.y), now);
        state.trigger(true, ((t * 1.3).sin() * 0.5 + 0.5).powf(1.5), now);
        state.trigger(false, ((t * 0.9 + 1.0).sin() * 0.5 + 0.5).powf(1.2), now);
        if t > self.next_press {
            state.pressed.clear();
            let controls = crate::pads::active().controls();
            let control = controls[self.step % controls.len()];
            state.press(control, t!("input.demo_detail"));
            self.step += 1;
            self.next_press = t + 0.45;
        }
    }
}

/// What a pad says it is and what PadLab takes it for, in one line.
fn describe(pad: &gilrs::Gamepad<'_>) -> String {
    let device = device(pad);
    let (name, shown) = (&device.name, device.model().name);
    let (ids, lacks) = (device.ids, &device.lacks);
    format!("{name} · shown as {shown} · usb {ids:x?} · lacks {lacks:?}")
}

/// `probe`: prints raw axis ranges and the event rate for a few seconds (a CLI sanity check).
pub fn probe(duration: std::time::Duration) {
    let mut gilrs = raw_gilrs();
    println!(
        "declared USB poll rate: {:?} Hz",
        crate::wake::declared_poll_hz()
    );
    for (_, pad) in gilrs.gamepads() {
        println!("pad: {}", describe(&pad));
    }
    let start = Instant::now();
    let mut samples: Vec<f32> = Vec::new();
    let mut ranges: std::collections::BTreeMap<String, (f32, f32, f32, u32)> =
        std::collections::BTreeMap::new();
    while start.elapsed() < duration {
        while let Some(event) = gilrs.next_event() {
            let (key, value) = match event.event {
                EventType::AxisChanged(axis, value, _) => (format!("{axis:?}"), value),
                EventType::ButtonChanged(button, value, _) => (format!("{button:?}"), value),
                EventType::Connected => {
                    println!("connected: {}", describe(&gilrs.gamepad(event.id)));
                    continue;
                }
                _ => continue,
            };
            if key == "LeftStickX" {
                samples.push(value);
            }
            let entry = ranges.entry(key).or_insert((value, value, value, 0));
            entry.0 = entry.0.min(value);
            entry.1 = entry.1.max(value);
            entry.2 = value;
            entry.3 += 1;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let shown: Vec<String> = samples
        .iter()
        .step_by((samples.len() / 40).max(1))
        .map(|v| format!("{v:+.3}"))
        .collect();
    println!("LeftStickX samples: {}", shown.join(" "));
    let seconds = duration.as_secs_f32();
    for (_, pad) in gilrs.gamepads() {
        for axis in [
            Axis::LeftStickX,
            Axis::LeftStickY,
            Axis::RightStickX,
            Axis::RightStickY,
        ] {
            println!("state {axis:?} = {:+.4}", pad.value(axis));
        }
    }
    for (key, (min, max, last, count)) in ranges {
        println!(
            "{key:<16} min {min:+.4}  max {max:+.4}  last {last:+.4}  events {count} ({:.0}/s)",
            count as f32 / seconds
        );
    }
}
