//! Mixes the sounds playing on one output and keeps the result from clipping.

use super::clip::Clip;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::*};

/// An f32 that several threads can share.
#[derive(Default)]
pub struct AtomicF32(AtomicU32);

impl AtomicF32 {
    pub fn new(v: f32) -> Self {
        Self(AtomicU32::new(v.to_bits()))
    }
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Relaxed))
    }
    pub fn set(&self, v: f32) {
        self.0.store(v.to_bits(), Relaxed)
    }
}

/// One press of one pad. Both outputs play the same voice, each at its own pace.
pub struct Voice {
    pub sound: u64,
    pub clip: Arc<Clip>,
    pub start: usize,
    pub end: usize,
    pub looping: bool,
    pub gain: AtomicF32,
    pub stop: AtomicBool,
    /// Where the furthest output has got to, for drawing the playhead.
    pub pos: AtomicUsize,
    /// How many outputs are still playing it.
    pub outputs: AtomicUsize,
}

impl Voice {
    pub fn is_over(&self) -> bool {
        self.outputs.load(Acquire) == 0
    }

    pub fn progress(&self) -> f32 {
        let len = (self.end - self.start).max(1) as f32;
        (self.pos.load(Relaxed).saturating_sub(self.start) as f32 / len).clamp(0.0, 1.0)
    }
}

/// 8 ms. Enough that stopping doesn't click, short enough to feel instant.
const FADE_OUT: f32 = 1.0 / 384.0;
/// Cuts in the middle of a sound get a 3 ms ramp.
const CUT: usize = 144;

struct Playing {
    voice: Arc<Voice>,
    pos: usize,
    fade: f32,
    /// Whether the playhead in the window follows this output.
    leads: bool,
}

impl Drop for Playing {
    fn drop(&mut self) {
        self.voice.outputs.fetch_sub(1, AcqRel);
    }
}

pub struct Mixer {
    playing: Vec<Playing>,
    gain: f32,
    limit: f32,
}

impl Mixer {
    pub fn new() -> Self {
        Self { playing: Vec::with_capacity(32), gain: 1.0, limit: 1.0 }
    }

    /// The caller has already counted this output in `voice.outputs`. Only one output should lead.
    pub fn add(&mut self, voice: Arc<Voice>, leads: bool) {
        let pos = voice.start;
        self.playing.push(Playing { voice, pos, fade: 1.0, leads });
    }

    pub fn is_empty(&self) -> bool {
        self.playing.is_empty()
    }

    pub fn clear(&mut self) {
        self.playing.clear();
    }

    /// Adds every playing sound on top of what `out` already holds.
    pub fn mix(&mut self, out: &mut [f32], gain: f32) {
        let frames = out.len() / 2;
        // Sliding from the old volume to the new one avoids zipper noise.
        let (from, step) = (self.gain, (gain - self.gain) / frames.max(1) as f32);
        self.gain = gain;
        self.playing.retain_mut(|p| p.mix(out, from, step));
    }

    /// Ducks peaks above full scale quickly and recovers over about 150 ms.
    pub fn limit(&mut self, out: &mut [f32]) {
        const CEILING: f32 = 0.97;
        for f in out.chunks_exact_mut(2) {
            let peak = f[0].abs().max(f[1].abs());
            self.limit += (1.0 - self.limit) * 0.000_14;
            if peak * self.limit > CEILING {
                self.limit = CEILING / peak;
            }
            f[0] *= self.limit;
            f[1] *= self.limit;
        }
    }
}

impl Playing {
    /// Returns false once the sound has finished.
    fn mix(&mut self, out: &mut [f32], from: f32, step: f32) -> bool {
        let v = &*self.voice;
        let stopping = v.stop.load(Relaxed);
        let own = v.gain.get();
        // The scanned length can be slightly off, so trust the decoder once it has finished.
        let done = v.clip.is_done();
        let ready = v.clip.ready();
        let end = if done { v.end.min(ready) } else { v.end };
        if done && v.start >= end {
            return false;
        }
        let trimmed_end = v.end < ready || !done;
        for (i, f) in out.chunks_exact_mut(2).enumerate() {
            if self.pos >= end {
                if !v.looping {
                    return false;
                }
                self.pos = v.start;
            }
            if self.pos >= ready {
                // Decoding hasn't got this far yet. Wait here instead of skipping.
                break;
            }
            if stopping {
                self.fade -= FADE_OUT;
                if self.fade <= 0.0 {
                    return false;
                }
            }
            let mut g = (from + step * i as f32) * own * self.fade;
            if v.start > 0 && self.pos < v.start + CUT {
                g *= (self.pos - v.start) as f32 / CUT as f32;
            }
            if trimmed_end && self.pos + CUT > end {
                g *= (end - self.pos) as f32 / CUT as f32;
            }
            let s = v.clip.frame(self.pos);
            f[0] += s[0] * g;
            f[1] += s[1] * g;
            self.pos += 1;
        }
        if self.leads {
            v.pos.store(self.pos, Relaxed);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(frames: usize, value: f32, start: usize, end: usize, looping: bool) -> Arc<Voice> {
        Arc::new(Voice {
            sound: 1,
            clip: Clip::from_frames(&vec![[value; 2]; frames]),
            start,
            end,
            looping,
            gain: AtomicF32::new(1.0),
            stop: AtomicBool::new(false),
            pos: AtomicUsize::new(start),
            outputs: AtomicUsize::new(1),
        })
    }

    fn block(m: &mut Mixer) -> Vec<f32> {
        let mut out = vec![0.0; 960];
        m.mix(&mut out, 1.0);
        out
    }

    #[test]
    fn plays_once_and_reports_when_it_is_over() {
        let mut m = Mixer::new();
        let v = voice(700, 0.5, 0, 700, false);
        m.add(v.clone(), true);
        assert!((block(&mut m)[959] - 0.5).abs() < 0.001);
        assert!(!v.is_over());
        let second = block(&mut m);
        assert!(second[438] > 0.49 && second[440] == 0.0);
        assert!(m.is_empty() && v.is_over());
    }

    #[test]
    fn loops_until_stopped_and_fades_out() {
        let mut m = Mixer::new();
        let v = voice(100, 0.5, 0, 100, true);
        m.add(v.clone(), true);
        for _ in 0..20 {
            assert!(block(&mut m)[959] > 0.4);
        }
        v.stop.store(true, Relaxed);
        let out = block(&mut m);
        let jump = out.windows(4).map(|w| (w[2] - w[0]).abs()).fold(0.0, f32::max);
        assert!(jump < 0.01, "click of {jump}");
        assert!(v.is_over());
    }

    #[test]
    fn trimmed_sounds_ramp_in_and_out() {
        let mut m = Mixer::new();
        m.add(voice(2000, 0.5, 300, 700, false), true);
        let out = block(&mut m);
        assert_eq!(out[0], 0.0);
        assert!(out[400] > 0.49);
        assert!(out[798] < 0.01 && out[800] == 0.0);
    }

    #[test]
    fn many_loud_sounds_never_clip() {
        let mut m = Mixer::new();
        for _ in 0..10 {
            m.add(voice(4800, 0.9, 0, 4800, false), true);
        }
        let mut out = block(&mut m);
        assert!(out[500] > 8.0);
        m.limit(&mut out);
        assert!(out.iter().all(|v| v.abs() <= 0.9701));
    }

    #[test]
    fn quiet_audio_passes_the_limiter_untouched() {
        let mut out = vec![0.25; 960];
        Mixer::new().limit(&mut out);
        assert!(out.iter().all(|&v| v == 0.25));
    }
}
