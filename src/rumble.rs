//! Rumble on every platform: Core Haptics through GameController on macOS (gilrs has no force
//! feedback there), gilrs force feedback (XInput / evdev) on Windows and Linux.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gilrs::Gilrs;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Motor {
    Both,
    /// The big, low-frequency motor.
    Left,
    /// The small, high-frequency motor.
    Right,
}

/// One burst of vibration inside a pattern.
#[derive(Clone, Copy, Debug)]
pub struct Segment {
    /// Seconds from the start of the pattern.
    pub start: f32,
    pub seconds: f32,
    /// 0.0 – 1.0.
    pub intensity: f32,
    /// Grow from soft to full strength over the segment.
    pub ramp: bool,
}

pub fn pattern_length(segments: &[Segment]) -> f32 {
    segments
        .iter()
        .map(|s| s.start + s.seconds)
        .fold(0.0, f32::max)
}

pub struct Rumble {
    backend: backend::Backend,
    last_level_pulse: HashMap<Motor, Instant>,
    /// When the pattern being played ends.
    ends: Option<Instant>,
    /// A notice that waits for it, not to be mixed with it.
    next: Option<(Motor, Vec<Segment>)>,
    /// When to say again that it is over, and to which motor.
    hush: Vec<(Instant, Motor)>,
}

/// A pad can miss the order to stop, and then it goes on until it is told something else: so it is
/// told again, twice, with a touch that is not felt.
const HUSH: [Duration; 2] = [Duration::from_millis(200), Duration::from_millis(900)];
const TOUCH: Segment = Segment {
    start: 0.0,
    seconds: 0.03,
    intensity: 0.02,
    ramp: false,
};

impl Rumble {
    pub fn new() -> Self {
        Self {
            backend: backend::Backend::new(),
            last_level_pulse: HashMap::new(),
            ends: None,
            next: None,
            hush: Vec::new(),
        }
    }

    /// Plays it once what is being played ends. Only the last one waits.
    pub fn notice(
        &mut self,
        gilrs: &mut Gilrs,
        motor: Motor,
        segments: &[Segment],
    ) -> Result<(), String> {
        if self.ends.is_some_and(|at| Instant::now() < at) {
            self.next = Some((motor, segments.to_vec()));
            return Ok(());
        }
        self.play(gilrs, motor, segments)
    }

    fn settle(&mut self, motor: Motor, length: f32) {
        let ends = Instant::now() + Duration::from_secs_f32(length.max(0.0));
        self.ends = Some(ends);
        self.hush = HUSH.iter().map(|by| (ends + *by, motor)).collect();
    }

    pub fn play(
        &mut self,
        gilrs: &mut Gilrs,
        motor: Motor,
        segments: &[Segment],
    ) -> Result<(), String> {
        self.backend.play(gilrs, motor, segments)?;
        self.settle(motor, pattern_length(segments));
        Ok(())
    }

    /// Continuous vibration that follows `level` (0 stops it); called every frame.
    pub fn set_level(&mut self, gilrs: &mut Gilrs, motor: Motor, level: f32) {
        if backend::Backend::HAS_GAIN {
            self.backend.set_gain(gilrs, motor, level);
            return;
        }
        // Without a live gain, chain short bursts at the current level.
        if level <= 0.02 {
            return;
        }
        let due = self
            .last_level_pulse
            .get(&motor)
            .is_none_or(|t| t.elapsed().as_millis() >= 100);
        if due {
            self.last_level_pulse.insert(motor, Instant::now());
            let segment = Segment {
                start: 0.0,
                seconds: 0.12,
                intensity: level,
                ramp: false,
            };
            let _ = self.play(gilrs, motor, &[segment]);
        }
    }

    /// A pad that just appeared may go on vibrating from before: PadLab was closed, or the pad
    /// left, in the middle of a pattern.
    pub fn quiet(&mut self) {
        if self.ends.is_none_or(|at| Instant::now() >= at) {
            self.settle(Motor::Both, 0.0);
        }
    }

    /// Whether the pad may still be vibrating. PadLab does not close until it is not: nobody
    /// would tell the pad to stop.
    pub fn busy(&self) -> bool {
        let over = HUSH[HUSH.len() - 1] + HUSH[0];
        self.next.is_some() || self.ends.is_some_and(|at| Instant::now() < at + over)
    }

    pub fn stop_all(&mut self) {
        (self.ends, self.next) = (None, None);
        self.hush.clear();
        self.backend.stop_all();
    }

    /// Drops finished effects; call once per frame.
    pub fn tick(&mut self, gilrs: &mut Gilrs) {
        self.backend.tick();
        let now = Instant::now();
        if self.next.is_some() && self.ends.is_none_or(|at| now >= at) {
            if let Some((motor, segments)) = self.next.take() {
                let _ = self.play(gilrs, motor, &segments);
            }
        } else if let Some(at) = self.hush.iter().position(|(at, _)| now >= *at) {
            let (_, motor) = self.hush.remove(at);
            let _ = self.backend.play(gilrs, motor, &[TOUCH]);
        }
        // Nothing else may be drawing.
        let due = self.hush.iter().map(|(at, _)| *at);
        let due = due.chain(self.ends.filter(|_| self.next.is_some())).min();
        if let Some(due) = due {
            crate::pace::soon(due.saturating_duration_since(now));
        }
    }

    pub fn capabilities(&self, gilrs: &Gilrs) -> Capabilities {
        self.backend.capabilities(gilrs)
    }
}

/// What the connected pad reports it can do.
#[derive(Clone, Debug, Default)]
pub struct Capabilities {
    /// 0 = no rumble.
    pub motors: u8,
    pub light: Option<bool>,
    pub battery: Option<bool>,
}

/// Apple Haptic and Audio Pattern (AHAP) JSON for a list of segments.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn ahap(segments: &[Segment]) -> String {
    let mut pattern = Vec::new();
    for segment in segments {
        pattern.push(serde_json::json!({ "Event": {
            "Time": segment.start, "EventType": "HapticContinuous", "EventDuration": segment.seconds,
            "EventParameters": [{ "ParameterID": "HapticIntensity", "ParameterValue": segment.intensity }]
        }}));
        if segment.ramp {
            pattern.push(serde_json::json!({ "ParameterCurve": {
                "ParameterID": "HapticIntensityControl", "Time": segment.start,
                "ParameterCurveControlPoints": [
                    { "Time": 0.0, "ParameterValue": 0.05 },
                    { "Time": segment.seconds, "ParameterValue": 1.0 }
                ]
            }}));
        }
    }
    serde_json::json!({ "Version": 1.0, "Pattern": pattern }).to_string()
}

#[cfg(target_os = "macos")]
mod backend {
    use std::collections::HashMap;

    use gilrs::Gilrs;
    use objc2::rc::Retained;
    use objc2_core_haptics::CHHapticEngine;
    use objc2_foundation::NSData;
    use objc2_game_controller::{
        GCController, GCHapticsLocality, GCHapticsLocalityHandles, GCHapticsLocalityLeftHandle,
        GCHapticsLocalityRightHandle,
    };

    use super::{Capabilities, Motor, Segment, ahap};

    pub struct Backend {
        engines: HashMap<Motor, Retained<CHHapticEngine>>,
    }

    fn locality(motor: Motor) -> &'static GCHapticsLocality {
        // SAFETY: framework constants, valid for the life of the process.
        unsafe {
            match motor {
                Motor::Both => GCHapticsLocalityHandles,
                Motor::Left => GCHapticsLocalityLeftHandle,
                Motor::Right => GCHapticsLocalityRightHandle,
            }
        }
    }

    fn controller() -> Option<Retained<GCController>> {
        // SAFETY: plain class method, called on the main (UI) thread.
        unsafe { GCController::controllers().firstObject() }
    }

    impl Backend {
        pub const HAS_GAIN: bool = false;

        pub fn new() -> Self {
            // SAFETY: plain class setter; lets the tester read the pad while not frontmost.
            unsafe { GCController::setShouldMonitorBackgroundEvents(true) };
            Self {
                engines: HashMap::new(),
            }
        }

        fn engine(&mut self, motor: Motor) -> Result<Retained<CHHapticEngine>, String> {
            if let Some(engine) = self.engines.get(&motor) {
                return Ok(engine.clone());
            }
            let controller = controller().ok_or(t!("rumble.no_controller_yet"))?;
            // SAFETY: GameController / Core Haptics calls on the main thread with valid objects.
            let engine = unsafe {
                let haptics = controller.haptics().ok_or(t!("rumble.no_haptics"))?;
                // The binding gates this to iOS/tvOS, but macOS has had it since 11.0.
                let engine: Option<Retained<CHHapticEngine>> =
                    objc2::msg_send![&*haptics, createEngineWithLocality: locality(motor)];
                let engine = engine.ok_or(t!("rumble.no_such_motor"))?;
                engine
                    .startAndReturnError()
                    .map_err(|e| e.localizedDescription().to_string())?;
                engine
            };
            self.engines.insert(motor, engine.clone());
            Ok(engine)
        }

        pub fn play(
            &mut self,
            _gilrs: &mut Gilrs,
            motor: Motor,
            segments: &[Segment],
        ) -> Result<(), String> {
            let data = NSData::with_bytes(ahap(segments).as_bytes());
            for attempt in 0..2 {
                let engine = self.engine(motor)?;
                // SAFETY: `data` is a valid AHAP document; the engine is started.
                match unsafe { engine.playPatternFromData_error(&data) } {
                    Ok(()) => return Ok(()),
                    Err(error) => {
                        self.engines.remove(&motor); // the engine may have been reset
                        if attempt == 1 {
                            return Err(error.localizedDescription().to_string());
                        }
                    }
                }
            }
            Err(t!("rumble.no_response").into())
        }

        pub fn set_gain(&mut self, _gilrs: &mut Gilrs, _motor: Motor, _level: f32) {}

        pub fn stop_all(&mut self) {
            for engine in self.engines.values() {
                // SAFETY: a null completion handler is allowed.
                unsafe { engine.stopWithCompletionHandler(std::ptr::null_mut()) };
            }
            self.engines.clear();
        }

        pub fn tick(&mut self) {}

        pub fn capabilities(&self, _gilrs: &Gilrs) -> Capabilities {
            let Some(controller) = controller() else {
                return Capabilities::default();
            };
            // SAFETY: read-only GameController properties on the main thread.
            unsafe {
                let motors = controller.haptics().map_or(0, |h| {
                    let set = h.supportedLocalities();
                    let left = set.containsObject(GCHapticsLocalityLeftHandle);
                    let right = set.containsObject(GCHapticsLocalityRightHandle);
                    if left && right { 2 } else { 1 }
                });
                Capabilities {
                    motors,
                    light: Some(controller.light().is_some()),
                    battery: Some(controller.battery().is_some()),
                }
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod backend {
    use std::collections::HashMap;
    use std::time::{Duration, Instant};

    use gilrs::ff::{
        BaseEffect, BaseEffectType, Effect, EffectBuilder, Envelope, Repeat, Replay, Ticks,
    };
    use gilrs::{GamepadId, Gilrs};

    use super::{Capabilities, Motor, Segment, pattern_length};

    pub struct Backend {
        playing: Vec<(Effect, Instant)>,
        loops: HashMap<Motor, Effect>,
    }

    fn pads(gilrs: &Gilrs) -> Vec<GamepadId> {
        gilrs
            .gamepads()
            .filter(|(_, pad)| pad.is_ff_supported())
            .map(|(id, _)| id)
            .collect()
    }

    fn kinds(motor: Motor, magnitude: u16) -> Vec<BaseEffectType> {
        match motor {
            Motor::Left => vec![BaseEffectType::Strong { magnitude }],
            Motor::Right => vec![BaseEffectType::Weak { magnitude }],
            Motor::Both => vec![
                BaseEffectType::Strong { magnitude },
                BaseEffectType::Weak { magnitude },
            ],
        }
    }

    impl Backend {
        pub const HAS_GAIN: bool = true;

        pub fn new() -> Self {
            Self {
                playing: Vec::new(),
                loops: HashMap::new(),
            }
        }

        pub fn play(
            &mut self,
            gilrs: &mut Gilrs,
            motor: Motor,
            segments: &[Segment],
        ) -> Result<(), String> {
            let ids = pads(gilrs);
            if ids.is_empty() {
                return Err(t!("rumble.no_rumble_pad").into());
            }
            let ms = |seconds: f32| (seconds * 1000.0) as u32;
            let mut builder = EffectBuilder::new();
            for segment in segments {
                let magnitude = (segment.intensity.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u16;
                let envelope = if segment.ramp {
                    Envelope {
                        attack_length: Ticks::from_ms(ms(segment.seconds)),
                        attack_level: 0.05,
                        ..Default::default()
                    }
                } else {
                    Envelope::default()
                };
                for kind in kinds(motor, magnitude) {
                    builder.add_effect(BaseEffect {
                        kind,
                        scheduling: Replay {
                            after: Ticks::from_ms(ms(segment.start)),
                            play_for: Ticks::from_ms(ms(segment.seconds)),
                            with_delay: Ticks::from_ms(0),
                        },
                        envelope,
                    });
                }
            }
            let total = ms(pattern_length(segments));
            let effect = builder
                .repeat(Repeat::For(Ticks::from_ms(total)))
                .gamepads(&ids)
                .finish(gilrs)
                .map_err(|e| e.to_string())?;
            effect.play().map_err(|e| e.to_string())?;
            self.playing.push((
                effect,
                Instant::now() + Duration::from_millis(u64::from(total) + 200),
            ));
            Ok(())
        }

        pub fn set_gain(&mut self, gilrs: &mut Gilrs, motor: Motor, level: f32) {
            if level <= 0.02 {
                if let Some(effect) = self.loops.remove(&motor) {
                    let _ = effect.stop();
                }
                return;
            }
            if let std::collections::hash_map::Entry::Vacant(slot) = self.loops.entry(motor) {
                let ids = pads(gilrs);
                let mut builder = EffectBuilder::new();
                for kind in kinds(motor, u16::MAX) {
                    builder.add_effect(BaseEffect {
                        kind,
                        ..Default::default()
                    });
                }
                let Ok(effect) = builder
                    .repeat(Repeat::Infinitely)
                    .gamepads(&ids)
                    .finish(gilrs)
                else {
                    return;
                };
                if effect.play().is_err() {
                    return;
                }
                slot.insert(effect);
            }
            if let Some(effect) = self.loops.get(&motor) {
                let _ = effect.set_gain(level);
            }
        }

        pub fn stop_all(&mut self) {
            for (effect, _) in self.playing.drain(..) {
                let _ = effect.stop();
            }
            for (_, effect) in self.loops.drain() {
                let _ = effect.stop();
            }
        }

        pub fn tick(&mut self) {
            let now = Instant::now();
            self.playing.retain(|(_, until)| *until > now);
        }

        pub fn capabilities(&self, gilrs: &Gilrs) -> Capabilities {
            let rumble = gilrs.gamepads().any(|(_, pad)| pad.is_ff_supported());
            Capabilities {
                motors: if rumble { 2 } else { 0 },
                light: None,
                battery: None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn seg(start: f32, seconds: f32) -> Segment {
        Segment {
            start,
            seconds,
            intensity: 0.8,
            ramp: false,
        }
    }

    #[test]
    fn pattern_length_is_the_end_of_the_last_segment() {
        assert!((pattern_length(&[seg(0.0, 0.1), seg(1.0, 0.25)]) - 1.25).abs() < 1e-6);
        assert!(pattern_length(&[]).abs() < f32::EPSILON);
    }

    #[test]
    fn ahap_has_one_event_per_segment_and_a_curve_per_ramp() {
        let mut ramped = seg(0.5, 1.0);
        ramped.ramp = true;
        let json: serde_json::Value =
            serde_json::from_str(&ahap(&[seg(0.0, 0.1), ramped])).unwrap_or_default();
        let pattern = json["Pattern"].as_array().cloned().unwrap_or_default();
        assert_eq!(
            pattern.iter().filter(|p| p.get("Event").is_some()).count(),
            2
        );
        assert_eq!(
            pattern
                .iter()
                .filter(|p| p.get("ParameterCurve").is_some())
                .count(),
            1
        );
        assert_eq!(pattern[1]["Event"]["Time"], 0.5);
    }
}
