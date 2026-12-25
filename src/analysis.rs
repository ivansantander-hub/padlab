//! Precision measurements a native app can make: stick circularity, resting drift with a suggested
//! deadzone, trigger travel and the real input rate (Hz) from event timestamps.

use std::collections::VecDeque;
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use eframe::egui::Vec2;

pub const SECTORS: usize = 72;
const TRAIL: Duration = Duration::from_millis(450);
const REST_AFTER: Duration = Duration::from_millis(1200);

fn sector_of(position: Vec2) -> usize {
    let angle = position.y.atan2(position.x).rem_euclid(TAU);
    ((angle / TAU) * SECTORS as f32) as usize % SECTORS
}

#[derive(Clone)]
pub struct StickAnalyzer {
    pub position: Vec2,
    /// Recent positions for the fading trail.
    pub trail: VecDeque<(Vec2, Instant)>,
    /// Largest radius reached in each of 72 angular sectors (0 = not reached yet).
    pub sectors: [f32; SECTORS],
    last_move: Instant,
    last_position: Vec2,
    /// Offset from center measured while the stick rests.
    pub rest_offset: Option<f32>,
    /// Smallest non-zero change seen on either axis (the stick's quantization step).
    min_step: f32,
}

impl Default for StickAnalyzer {
    fn default() -> Self {
        Self {
            position: Vec2::ZERO,
            trail: VecDeque::new(),
            sectors: [0.0; SECTORS],
            last_move: Instant::now(),
            last_position: Vec2::ZERO,
            rest_offset: None,
            min_step: f32::INFINITY,
        }
    }
}

impl StickAnalyzer {
    pub fn feed(&mut self, position: Vec2, now: Instant) {
        for delta in [
            (position.x - self.position.x).abs(),
            (position.y - self.position.y).abs(),
        ] {
            // Below 1/4096 is axis-normalization rounding at the rim (e.g. 32767/32767 vs
            // 32767/32768), not a real step of the stick.
            if delta > 2.5e-4 {
                self.min_step = self.min_step.min(delta);
            }
        }
        let previous = self.position;
        self.position = position;
        self.trail.push_back((position, now));
        let radius = position.length();
        if radius > 0.35 {
            let index = sector_of(position);
            self.sectors[index] = self.sectors[index].max(radius);
            // A fast sweep jumps over sectors between two reports; when both reports are near the
            // rim, credit the skipped sectors with the smaller of the two radii (never inflates).
            let previous_radius = previous.length();
            if previous_radius > 0.6 && radius > 0.6 {
                let from = sector_of(previous) as isize;
                let mut gap = index as isize - from;
                if gap > SECTORS as isize / 2 {
                    gap -= SECTORS as isize;
                } else if gap < -(SECTORS as isize) / 2 {
                    gap += SECTORS as isize;
                }
                if gap.abs() > 1 && gap.abs() <= 12 {
                    let floor = radius.min(previous_radius);
                    for step in 1..gap.abs() {
                        let skipped =
                            (from + step * gap.signum()).rem_euclid(SECTORS as isize) as usize;
                        self.sectors[skipped] = self.sectors[skipped].max(floor);
                    }
                }
            }
        }
        if (position - self.last_position).length() > 0.03 {
            self.last_move = now;
            self.last_position = position;
        }
    }

    /// Call every frame: ages the trail and samples drift when the stick has been still.
    pub fn tick(&mut self, now: Instant) {
        while self
            .trail
            .front()
            .is_some_and(|(_, t)| now.duration_since(*t) > TRAIL)
        {
            self.trail.pop_front();
        }
        let resting =
            now.duration_since(self.last_move) > REST_AFTER && self.position.length() < 0.35;
        if resting {
            self.rest_offset = Some(self.position.length());
        }
    }

    /// Share of the 72 sectors reached near the rim (0–1).
    pub fn coverage(&self) -> f32 {
        self.sectors.iter().filter(|r| **r > 0.0).count() as f32 / SECTORS as f32
    }

    /// Average distance from the ideal unit circle, in percent; needs most sectors covered.
    pub fn circularity_error(&self) -> Option<f32> {
        if self.coverage() < 0.85 {
            return None;
        }
        let reached: Vec<f32> = self.sectors.iter().copied().filter(|r| *r > 0.0).collect();
        let error = reached
            .iter()
            .map(|r| (r.min(1.5) - 1.0).abs())
            .sum::<f32>()
            / reached.len() as f32;
        Some(error * 100.0)
    }

    /// Sectors where the stick never got close to the rim (possible dead spots), once most of the
    /// rim has been swept. `Some(0)` means it reaches the edge everywhere.
    pub fn weak_sectors(&self) -> Option<usize> {
        (self.coverage() >= 0.85).then(|| {
            self.sectors
                .iter()
                .filter(|r| **r > 0.0 && **r < 0.9)
                .count()
        })
    }

    /// Ratio of the average diagonal reach to the average axis reach: ~1.0 round, ~1.4 square.
    pub fn squareness(&self) -> Option<f32> {
        if self.coverage() < 0.85 {
            return None;
        }
        let around = |deg: f32| {
            let center = (deg / 360.0 * SECTORS as f32) as isize;
            (-2..=2)
                .map(|o| self.sectors[(center + o).rem_euclid(SECTORS as isize) as usize])
                .filter(|r| *r > 0.0)
                .fold(0.0, f32::max)
        };
        let axes = [0.0, 90.0, 180.0, 270.0].map(around).iter().sum::<f32>() / 4.0;
        let diagonals = [45.0, 135.0, 225.0, 315.0].map(around).iter().sum::<f32>() / 4.0;
        (axes > 0.0).then_some(diagonals / axes)
    }

    /// Deadzone that hides the measured resting drift, with a small margin.
    pub fn suggested_deadzone(&self) -> Option<f32> {
        self.rest_offset
            .map(|offset| (offset * 1.6 + 0.02).clamp(0.03, 0.35))
    }

    /// Distinct positions per axis implied by the smallest step (e.g. 256 for an 8-bit stick).
    pub fn resolution_steps(&self) -> Option<u32> {
        self.min_step
            .is_finite()
            .then(|| (2.0 / self.min_step).round() as u32)
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Copy, Default)]
pub struct TriggerAnalyzer {
    pub value: f32,
    pub peak: f32,
    pub full_travel: bool,
}

impl TriggerAnalyzer {
    pub fn feed(&mut self, value: f32) {
        self.value = value.clamp(0.0, 1.0);
        self.peak = self.peak.max(self.value);
        if self.value > 0.97 {
            self.full_travel = true;
        }
    }
}

/// Input events per second, from the gaps between event timestamps.
#[derive(Default)]
pub struct RateMeter {
    stamps: VecDeque<Instant>,
    /// Recent rates for the sparkline.
    pub history: VecDeque<f32>,
    /// Highest sustained rate seen; reached only while a stick moves fast.
    pub peak: Option<f32>,
    last_sample: Option<Instant>,
}

impl RateMeter {
    pub fn record(&mut self, at: Instant) {
        if self
            .stamps
            .back()
            .is_some_and(|last| at.duration_since(*last) < Duration::from_micros(500))
        {
            return; // events from one HID report arrive together; count the report once
        }
        self.stamps.push_back(at);
        while self.stamps.len() > 400 {
            self.stamps.pop_front();
        }
    }

    /// Median rate over the last second of continuous movement, in Hz.
    pub fn hz(&self) -> Option<f32> {
        let now = Instant::now();
        let recent: Vec<&Instant> = self
            .stamps
            .iter()
            .filter(|t| now.duration_since(**t) < Duration::from_secs(1))
            .collect();
        if recent.len() < 12 {
            return None;
        }
        let mut gaps: Vec<f32> = recent
            .windows(2)
            .map(|w| w[1].duration_since(*w[0]).as_secs_f32())
            .filter(|g| *g < 0.05)
            .collect();
        if gaps.len() < 10 {
            return None;
        }
        gaps.sort_by(f32::total_cmp);
        let median = gaps[gaps.len() / 2];
        (median > 0.0).then_some(1.0 / median)
    }

    pub fn tick(&mut self, now: Instant) {
        if self
            .last_sample
            .is_none_or(|t| now.duration_since(t) > Duration::from_millis(100))
        {
            self.last_sample = Some(now);
            let hz = self.hz();
            if let Some(hz) = hz {
                self.peak = Some(self.peak.map_or(hz, |p| p.max(hz)));
            }
            self.history.push_back(hz.unwrap_or(0.0));
            while self.history.len() > 60 {
                self.history.pop_front();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sweep(analyzer: &mut StickAnalyzer, steps: usize, shape: impl Fn(f32) -> Vec2) {
        let now = Instant::now();
        for i in 0..=steps {
            analyzer.feed(shape(i as f32 / steps as f32 * TAU), now);
        }
    }

    fn circle(a: f32) -> Vec2 {
        Vec2::new(a.cos(), a.sin())
    }

    /// What a stick that saturates each axis at ±1 reports (a square).
    fn square(a: f32) -> Vec2 {
        let v = circle(a);
        v / v.x.abs().max(v.y.abs())
    }

    #[test]
    fn a_round_stick_has_no_error_and_a_full_rim() {
        let mut stick = StickAnalyzer::default();
        sweep(&mut stick, 720, circle);
        assert!(stick.circularity_error().is_some_and(|e| e < 1.0));
        assert_eq!(stick.weak_sectors(), Some(0));
        assert!(stick.squareness().is_some_and(|r| (r - 1.0).abs() < 0.05));
    }

    #[test]
    fn a_square_stick_is_reported_as_square_not_as_broken() {
        let mut stick = StickAnalyzer::default();
        sweep(&mut stick, 720, square);
        let error = stick.circularity_error().unwrap_or_default();
        assert!((10.0..16.0).contains(&error), "error {error}");
        assert_eq!(stick.weak_sectors(), Some(0));
        assert!(stick.squareness().is_some_and(|r| r > 1.3));
    }

    #[test]
    fn a_fast_sweep_still_covers_the_rim() {
        let mut stick = StickAnalyzer::default();
        sweep(&mut stick, 24, circle); // one report every 15°: skips sectors
        assert!(stick.coverage() >= 0.95, "coverage {}", stick.coverage());
        assert_eq!(stick.weak_sectors(), Some(0));
    }

    #[test]
    fn a_dead_spot_is_flagged() {
        let mut stick = StickAnalyzer::default();
        sweep(&mut stick, 720, |a| {
            let reach = if (1.5..1.7).contains(&a) { 0.6 } else { 1.0 };
            circle(a) * reach
        });
        assert!(stick.weak_sectors().is_some_and(|w| w > 0));
    }

    #[test]
    fn rim_needs_most_of_the_circle_before_judging() {
        let mut stick = StickAnalyzer::default();
        let now = Instant::now();
        for i in 0..90 {
            stick.feed(circle(i as f32 / 360.0 * TAU), now);
        }
        assert_eq!(stick.weak_sectors(), None);
        assert_eq!(stick.circularity_error(), None);
    }

    #[test]
    fn resolution_comes_from_the_smallest_real_step() {
        let mut stick = StickAnalyzer::default();
        let now = Instant::now();
        for i in 0..=256 {
            stick.feed(Vec2::new(-1.0 + i as f32 * 2.0 / 256.0, 0.0), now);
        }
        stick.feed(Vec2::new(0.99997, 0.0), now); // normalization rounding at the rim
        assert_eq!(stick.resolution_steps(), Some(256));
    }

    #[test]
    fn suggested_deadzone_covers_the_drift() {
        let mut stick = StickAnalyzer {
            rest_offset: Some(0.05),
            ..StickAnalyzer::default()
        };
        let deadzone = stick.suggested_deadzone().unwrap_or_default();
        assert!(deadzone > 0.05);
        stick.rest_offset = None;
        assert_eq!(stick.suggested_deadzone(), None);
    }

    #[test]
    fn triggers_record_peak_and_full_travel() {
        let mut trigger = TriggerAnalyzer::default();
        trigger.feed(0.5);
        trigger.feed(0.2);
        assert!((trigger.peak - 0.5).abs() < f32::EPSILON);
        assert!(!trigger.full_travel);
        trigger.feed(1.0);
        assert!(trigger.full_travel);
    }

    #[test]
    fn rate_meter_reads_a_steady_250_hz() {
        // hz() looks at the last second from "now", so feed timestamps that end now.
        let mut meter_now = RateMeter::default();
        let end = Instant::now();
        for i in (0..200u64).rev() {
            meter_now.record(end - Duration::from_millis(i * 4));
        }
        let hz = meter_now.hz().unwrap_or_default();
        assert!((240.0..260.0).contains(&hz), "hz {hz}");
    }
}
