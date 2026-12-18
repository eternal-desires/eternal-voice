//! A downward-expander noise gate with attack, release and hold, working in decibels.
//!
//! Below the threshold the gain follows `1 + (level - threshold) / (range * threshold)`, so at a range of 100 %
//! the gain is level/threshold (quiet sounds fade smoothly), and at 0 % anything below the threshold is cut.
//! The gain moves toward its target with one-pole smoothing: the attack time when opening, the release time
//! when closing, and it holds for the hold time after the level last crossed the threshold.

/// Default threshold in dB below full scale.
pub const DEFAULT_THRESHOLD_DB: f32 = -30.0;
pub const DEFAULT_RANGE_PERCENT: f32 = 100.0;
pub const DEFAULT_ATTACK_MS: f32 = 20.0;
pub const DEFAULT_RELEASE_MS: f32 = 20.0;
/// The level is checked per sample, so without a hold the gain dips at every zero crossing of quiet
/// speech (about -3.7 dB on normal speech at -30 dB). 50 ms keeps speech within 0.5 dB.
pub const DEFAULT_HOLD_MS: f32 = 50.0;

/// Gain used for "fully closed".
const FLOOR_DB: f32 = -120.0;

#[derive(Clone, Debug)]
pub struct NoiseGate {
    sample_rate: f32,
    threshold_db: f32,
    range_percent: f32,
    attack_ms: f32,
    release_ms: f32,
    hold_ms: f32,
    // Derived values.
    threshold: f32,
    range: f32,
    attack_coef: f32,
    release_coef: f32,
    hold_step: f32,
    // State.
    env_db: f32,
    hold_left: f32,
}

impl NoiseGate {
    pub fn new(sample_rate: u32) -> NoiseGate {
        let mut g = NoiseGate {
            sample_rate: sample_rate.max(1) as f32,
            threshold_db: DEFAULT_THRESHOLD_DB,
            range_percent: DEFAULT_RANGE_PERCENT,
            attack_ms: DEFAULT_ATTACK_MS,
            release_ms: DEFAULT_RELEASE_MS,
            hold_ms: DEFAULT_HOLD_MS,
            threshold: 0.0,
            range: 0.0,
            attack_coef: 0.0,
            release_coef: 0.0,
            hold_step: 0.0,
            env_db: 0.0,
            hold_left: DEFAULT_HOLD_MS,
        };
        g.update();
        g
    }

    /// Threshold in dB, -90 to 0.
    pub fn set_threshold_db(&mut self, db: f32) {
        self.threshold_db = db.clamp(-90.0, 0.0);
        self.update();
    }

    /// How gently quiet sounds fade, 0 to 200 percent. 0 cuts everything below the threshold.
    pub fn set_range_percent(&mut self, percent: f32) {
        self.range_percent = percent.clamp(0.0, 200.0);
        self.update();
    }

    /// Opening time, 0 to 100 ms.
    pub fn set_attack_ms(&mut self, ms: f32) {
        self.attack_ms = ms.clamp(0.0, 100.0);
        self.update();
    }

    /// Closing time, 0 to 4000 ms.
    pub fn set_release_ms(&mut self, ms: f32) {
        self.release_ms = ms.clamp(0.0, 4000.0);
        self.update();
    }

    /// How long to stay open after the level drops below the threshold, 0 to 4000 ms.
    pub fn set_hold_ms(&mut self, ms: f32) {
        self.hold_ms = ms.clamp(0.0, 4000.0);
        self.update();
    }

    pub fn threshold_db(&self) -> f32 {
        self.threshold_db
    }

    /// The gain applied to the last sample, in dB (0 = open).
    pub fn gain_db(&self) -> f32 {
        self.env_db
    }

    /// Back to the starting state (open), keeping the settings.
    pub fn reset(&mut self) {
        self.env_db = 0.0;
        self.hold_left = self.hold_ms;
    }

    fn update(&mut self) {
        let coef = |ms: f32| if ms > 0.0 { (-1.0 / (ms * 0.001 * self.sample_rate)).exp() } else { 0.0 };
        self.threshold = 10f32.powf(0.05 * self.threshold_db);
        self.range = self.range_percent * 0.01;
        self.attack_coef = coef(self.attack_ms);
        self.release_coef = coef(self.release_ms);
        self.hold_step = 1000.0 / self.sample_rate;
        self.hold_left = self.hold_left.min(self.hold_ms);
    }

    /// Gates mono samples in place (full scale ±1). Output is clipped to ±1.
    pub fn process(&mut self, samples: &mut [f32]) {
        for x in samples.iter_mut() {
            *x = self.tick(*x);
        }
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let level = x.abs();
        let target_db = if level < self.threshold {
            let target = if self.range != 0.0 && self.threshold != 0.0 {
                (1.0 + (level - self.threshold) / (self.range * self.threshold)).max(0.0)
            } else {
                0.0
            };
            if self.hold_left > 0.0 {
                self.hold_left -= self.hold_step;
            }
            if target <= 0.0 { FLOOR_DB } else { 20.0 * target.log10() }
        } else {
            self.hold_left = self.hold_ms;
            0.0
        };
        if target_db > self.env_db {
            self.env_db = target_db + self.attack_coef * (self.env_db - target_db);
        } else if self.hold_left <= 0.0 {
            self.env_db = target_db + self.release_coef * (self.env_db - target_db);
        }
        let y = x * 10f32.powf(self.env_db * 0.05);
        if y.is_nan() { 0.0 } else { y.clamp(-1.0, 1.0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loud_sound_passes_and_silence_closes() {
        let mut g = NoiseGate::new(48_000);
        let mut loud: Vec<f32> = (0..4800).map(|i| 0.5 * (i as f32 * 0.05).sin()).collect();
        let orig = loud.clone();
        g.process(&mut loud);
        // The sine dips below the threshold near its zero crossings, but the gain should stay near 0 dB.
        let err: f32 = loud.iter().zip(&orig).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(err < 0.02, "loud signal changed by {err}");
        // Quiet noise at -50 dBFS: well below -30, so the gate closes to about level/threshold.
        let mut quiet: Vec<f32> = (0..48_000).map(|i| if i % 2 == 0 { 0.00316 } else { -0.00316 }).collect();
        g.process(&mut quiet);
        let tail = quiet[47_000..].iter().map(|v| v.abs()).fold(0.0, f32::max);
        assert!(tail < 0.00316 * 0.2, "gate did not close: {tail}");
    }

    #[test]
    fn zero_range_cuts_hard() {
        let mut g = NoiseGate::new(48_000);
        g.set_range_percent(0.0);
        g.set_release_ms(0.0);
        g.set_hold_ms(0.0);
        let mut quiet = vec![0.01f32; 100];
        g.process(&mut quiet);
        assert!(quiet[99].abs() < 1e-6);
    }

    #[test]
    fn hold_keeps_it_open() {
        let mut g = NoiseGate::new(48_000);
        g.set_hold_ms(100.0);
        g.set_release_ms(0.0);
        let mut loud = vec![0.5f32; 480];
        g.process(&mut loud);
        let mut quiet = vec![0.001f32; 9600];
        g.process(&mut quiet);
        // Held open for 100 ms (4800 samples), then closed at once.
        assert!((quiet[4000] - 0.001).abs() < 1e-6);
        assert!(quiet[6000] < 0.0005);
    }
}
