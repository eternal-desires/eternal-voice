//! Carries the microphone from its recording thread to any number of players.
//!
//! The mic and each output run on their own clocks, which never quite agree. Every reader
//! nudges its speed by a fraction of a percent so that its delay stays short and constant.
//!
//! The mic's sound arrives in blocks, so what's left in the buffer jumps up and down all the time.
//! To see through that, the ring notes when each block came, and readers count as if the mic
//! delivered every sample on its own.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::*};
use std::time::Instant;

const SIZE: usize = 1 << 15;
/// What a reader keeps in reserve on top of the longest wait for a block: 5 ms.
const RESERVE: f64 = 240.0;
/// Waits longer than this come from a mic that has stopped: 40 ms.
const LONGEST: f64 = 1920.0;
/// Beyond this it has fallen so far behind that it skips ahead: 70 ms.
const TOO_FAR: f64 = 3360.0;

pub struct MicRing {
    buf: Box<[AtomicU32]>,
    head: AtomicU64,
    /// When the last block came, in samples since the ring was made, and how long it was.
    came: AtomicU64,
    block: AtomicU64,
    born: Instant,
}

impl MicRing {
    pub fn new() -> Self {
        Self {
            buf: (0..SIZE).map(|_| AtomicU32::new(0)).collect(),
            head: AtomicU64::new(0),
            came: AtomicU64::new(0),
            block: AtomicU64::new(0),
            born: Instant::now(),
        }
    }

    fn now(&self) -> f64 {
        self.born.elapsed().as_secs_f64() * super::stream::RATE as f64
    }

    /// Only ever called from one thread at a time.
    pub fn write(&self, samples: &[f32]) {
        self.write_at(samples, self.now());
    }

    fn write_at(&self, samples: &[f32], now: f64) {
        let head = self.head.load(Relaxed);
        for (i, s) in samples.iter().enumerate() {
            self.buf[(head as usize + i) % SIZE].store(s.to_bits(), Relaxed);
        }
        self.came.store(now as u64, Relaxed);
        self.block.store(samples.len() as u64, Relaxed);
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
    /// Smoothed distance to where the mic is, counting the samples that haven't arrived yet.
    delay: f64,
    /// The longest that a block has been overdue lately. That much has to be in the buffer.
    wait: f64,
    /// Fades in after a gap, so that joining doesn't click.
    fade: f32,
}

impl MicReader {
    /// Writes mono mic samples into `out`, or silence when there aren't any.
    pub fn read(&mut self, ring: &MicRing, out: &mut [f32]) {
        self.read_at(ring, out, ring.now());
    }

    fn read_at(&mut self, ring: &MicRing, out: &mut [f32], now: f64) {
        let head = ring.head.load(Acquire);
        let since = (now - ring.came.load(Relaxed) as f64).clamp(0.0, LONGEST);
        // Sooner or later the clocks slip past each other, and then it takes a whole block for the
        // next one to come. Longer waits are forgotten by half in a minute.
        let block = ring.block.load(Relaxed) as f64;
        self.wait = (self.wait * 0.9999).max(block);
        let n = out.len() as f64;
        if !self.synced {
            let flowing = head != self.seen;
            self.seen = head;
            if !flowing || (head as f64) < n + self.wait + RESERVE + 4.0 {
                out.fill(0.0);
                return;
            }
            self.synced = true;
            self.join(head as f64 + since - n);
        }
        if since < LONGEST {
            self.wait = self.wait.max(since);
        }
        let target = self.wait + RESERVE;
        let off = ((self.delay - target) / 480.0).clamp(-1.0, 1.0);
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
            self.join(head as f64 + since - n);
        } else {
            self.delay += (left + since - self.delay) * 0.02;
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

    /// Starts over at the right distance from `end`, which is where the mic was a block ago.
    fn join(&mut self, end: f64) {
        self.delay = self.wait + RESERVE;
        self.pos = end - self.delay;
        self.fade = 0.0;
    }
}

fn cubic([a, b, c, d]: [f32; 4], t: f32) -> f32 {
    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mic and an output as they really behave: each on its own clock, both a bit early or late,
    /// and the output now and then skipping a turn and asking for twice as much.
    struct Rig {
        mic_rate: f64,
        /// When the output asks, counted from when the mic delivers.
        phase: f64,
        /// How late either of them can be.
        jitter: f64,
    }

    impl Rig {
        /// Runs for `secs` seconds. `sound` says what the mic hears at each moment, in samples.
        fn run(&self, secs: usize, sound: impl Fn(u64) -> f32) -> Vec<f32> {
            let ring = MicRing::new();
            let mut reader = MicReader::default();
            let mut seed = 1u32;
            let mut late = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 16) as f64 / 65536.0 * self.jitter
            };
            let (mut out, mut written, mut owed) = (Vec::new(), 0u64, 0);
            let block_time = 480.0 * 48_000.0 / self.mic_rate;
            let mut next_block = block_time;
            for turn in 0..secs * 100 {
                let now = 480.0 * (turn + 2) as f64 + self.phase + late();
                while next_block <= now {
                    let block: Vec<f32> = (written..written + 480).map(&sound).collect();
                    ring.write_at(&block, next_block);
                    written += 480;
                    next_block = (written / 480 + 1) as f64 * block_time + late();
                }
                owed += 480;
                if turn % 97 == 50 {
                    continue;
                }
                let mut part = vec![0.0; owed];
                owed = 0;
                reader.read_at(&ring, &mut part, now);
                out.extend(part);
            }
            out
        }
    }

    #[test]
    fn never_drops_out_however_the_clocks_line_up() {
        for phase in (0..480).step_by(40) {
            for mic_rate in [47_995.0, 48_000.0, 48_005.0] {
                let rig = Rig { mic_rate, phase: phase as f64, jitter: 120.0 };
                // The mic hears a count of its samples, so what comes out says how old it is.
                let out = rig.run(60, |i| 1.0 + i as f32);
                let age: Vec<f64> = out.iter().enumerate().map(|(i, v)| i as f64 - *v as f64).collect();
                let heard = &out[48_000..];
                let gaps = heard.iter().filter(|v| **v == 0.0).count();
                assert_eq!(gaps, 0, "phase {phase}, mic at {mic_rate}");
                for (from, to) in age[48_000..].iter().zip(&age[96_000..]) {
                    let drift = (from - to).abs();
                    assert!(drift < 80.0, "phase {phase}, mic at {mic_rate}: moved {drift} in a second");
                }
            }
        }
    }

    #[test]
    fn absorbs_clock_drift_without_clicks() {
        // Real hardware differs by well under 0.1%, so this is a harsh case.
        for mic_rate in [47_950.0, 48_000.0, 48_050.0] {
            let rig = Rig { mic_rate, phase: 100.0, jitter: 60.0 };
            let out = rig.run(120, |i| (i as f32 * 0.02).sin() * 0.5);
            let jump = out[48_000..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
            assert!(jump < 0.0125, "{mic_rate}: a click of {jump}");
        }
    }

    #[test]
    fn goes_silent_when_the_mic_stops_and_recovers_later() {
        let ring = MicRing::new();
        let mut reader = MicReader::default();
        let mut o = [0.0; 480];
        let mut now = 0.0;
        let mut turn = |mic: bool, o: &mut [f32]| {
            now += 480.0;
            if mic {
                ring.write_at(&[0.5; 480], now);
            }
            reader.read_at(&ring, o, now + 50.0);
        };
        (0..10).for_each(|_| turn(true, &mut o));
        assert!(o[479] > 0.49);
        (0..10).for_each(|_| turn(false, &mut o));
        assert_eq!(o, [0.0; 480]);
        (0..10).for_each(|_| turn(true, &mut o));
        assert!(o[479] > 0.49);
    }

    #[test]
    fn a_long_break_does_not_add_delay() {
        let ring = MicRing::new();
        let mut reader = MicReader::default();
        let mut o = [0.0; 480];
        for start in [0.0, 5_000_000.0] {
            // After the break, the output is back a moment before the mic.
            (0..4).for_each(|i| reader.read_at(&ring, &mut o, start + i as f64 * 480.0));
            for i in 4..100 {
                let now = start + i as f64 * 480.0;
                ring.write_at(&[0.5; 480], now);
                reader.read_at(&ring, &mut o, now + 50.0);
            }
            assert!(o[479] > 0.49 && reader.wait < 500.0, "waits for {}", reader.wait);
        }
    }
}
