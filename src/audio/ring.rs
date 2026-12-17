//! Carries the microphone from its recording thread to any number of players.
//!
//! The mic and each output run on their own clocks, which never quite agree. Every reader
//! nudges its speed by a fraction of a percent so that its delay stays short and constant.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::*};

const SIZE: usize = 1 << 15;
/// How far behind the mic a reader aims to be once it has read a block: 10 ms.
const TARGET: f64 = 480.0;
/// Beyond this it has fallen so far behind that it skips ahead: 70 ms.
const TOO_FAR: f64 = 3360.0;

pub struct MicRing {
    buf: Box<[AtomicU32]>,
    head: AtomicU64,
}

impl MicRing {
    pub fn new() -> Self {
        Self { buf: (0..SIZE).map(|_| AtomicU32::new(0)).collect(), head: AtomicU64::new(0) }
    }

    /// Only ever called from one thread at a time.
    pub fn write(&self, samples: &[f32]) {
        let head = self.head.load(Relaxed);
        for (i, s) in samples.iter().enumerate() {
            self.buf[(head as usize + i) % SIZE].store(s.to_bits(), Relaxed);
        }
        self.head.store(head + samples.len() as u64, Release);
    }

    fn get(&self, i: u64) -> f32 {
        f32::from_bits(self.buf[i as usize % SIZE].load(Relaxed))
    }
}

#[derive(Default)]
pub struct MicReader {
    pos: f64,
    synced: bool,
    seen: u64,
    /// Smoothed delay left over after each block.
    delay: f64,
    /// Fades in after a gap, so that joining doesn't click.
    fade: f32,
}

impl MicReader {
    /// Writes mono mic samples into `out`, or silence when there aren't any.
    pub fn read(&mut self, ring: &MicRing, out: &mut [f32]) {
        let head = ring.head.load(Acquire);
        let n = out.len() as f64;
        if !self.synced {
            let flowing = head != self.seen;
            self.seen = head;
            if !flowing || (head as f64) < n + TARGET + 4.0 {
                out.fill(0.0);
                return;
            }
            self.synced = true;
            self.pos = head as f64 - n - TARGET;
            self.delay = TARGET;
            self.fade = 0.0;
        }
        let off = ((self.delay - TARGET) / TARGET).clamp(-1.0, 1.0);
        let speed = 1.0 + off * 0.004;
        let left = head as f64 - (self.pos + n * speed);
        if left < 3.0 {
            // The mic stopped or stalled.
            self.synced = false;
            self.seen = head;
            out.fill(0.0);
            return;
        }
        if left > TOO_FAR {
            self.pos = head as f64 - n - TARGET;
            self.delay = TARGET;
            self.fade = 0.0;
        } else {
            self.delay += (left - self.delay) * 0.02;
        }
        for o in out.iter_mut() {
            let i = self.pos as u64;
            let t = (self.pos - i as f64) as f32;
            let p = [ring.get(i - 1), ring.get(i), ring.get(i + 1), ring.get(i + 2)];
            *o = cubic(p, t) * self.fade;
            self.fade = (self.fade + 1.0 / 240.0).min(1.0);
            self.pos += speed;
        }
    }
}

fn cubic([a, b, c, d]: [f32; 4], t: f32) -> f32 {
    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs mic and speaker at slightly different speeds for `secs` and returns what came out.
    fn run(mic_rate: f64, secs: usize) -> (Vec<f32>, f64) {
        let ring = MicRing::new();
        let mut reader = MicReader::default();
        let mut out = Vec::new();
        let (mut written, mut phase) = (0.0, 0u64);
        for _ in 0..secs * 100 {
            written += mic_rate / 100.0;
            let n = written as u64 - phase;
            let block: Vec<f32> = (phase..phase + n)
                .map(|i| (i as f32 * 0.02).sin() * 0.5)
                .collect();
            phase += n;
            ring.write(&block);
            let mut o = [0.0; 480];
            reader.read(&ring, &mut o);
            out.extend_from_slice(&o);
        }
        (out, reader.delay)
    }

    #[test]
    fn absorbs_clock_drift_without_gaps() {
        // Real hardware differs by well under 0.1%, so this is a harsh case.
        for rate in [47_950.0, 48_000.0, 48_050.0] {
            let (out, delay) = run(rate, 120);
            let settled = &out[48_000..];
            let jump = settled.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
            assert!(jump < 0.0125, "{rate}: a click of {jump}");
            assert!((200.0..800.0).contains(&delay), "{rate}: {delay} frames behind");
        }
    }

    #[test]
    fn goes_silent_when_the_mic_stops_and_recovers_later() {
        let ring = MicRing::new();
        let mut reader = MicReader::default();
        let mut o = [0.0; 480];
        for _ in 0..10 {
            ring.write(&[0.5; 480]);
            reader.read(&ring, &mut o);
        }
        assert!(o[479] > 0.49);
        for _ in 0..10 {
            reader.read(&ring, &mut o);
        }
        assert_eq!(o, [0.0; 480]);
        for _ in 0..10 {
            ring.write(&[0.5; 480]);
            reader.read(&ring, &mut o);
        }
        assert!(o[479] > 0.49);
    }
}
