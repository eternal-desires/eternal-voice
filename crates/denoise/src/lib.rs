//! Microphone noise suppression: a pure-Rust port of Xiph's RNNoise 0.2 with its small ("little") model,
//! plus a strength control and a noise gate.
//!
//! Everything works on mono 48 kHz f32 samples at full scale ±1. Nothing allocates after construction, so
//! `NoiseSuppressor::process` and `NoiseGate::process` are safe to call from the capture thread.
//!
//! RNNoise is BSD-licensed (copyright Jean-Marc Valin, the Xiph.Org Foundation, Mozilla, Amazon, Gregor Richards,
//! CSIRO, Octasic Inc. and Mark Borgerding); the port keeps that licence, see COPYING.

// The port keeps the C code's loops and constants as they are, so it can be checked against it line by line.
#![allow(clippy::needless_range_loop, clippy::excessive_precision, clippy::manual_clamp, clippy::manual_is_multiple_of)]

mod fft;
pub mod gate;
mod nnet;
mod pitch;
mod rnnoise;

pub use gate::NoiseGate;
use rnnoise::{DenoiseState, FRAME_SIZE};

/// The only sample rate the suppressor works at.
pub const SAMPLE_RATE: u32 = 48_000;
/// Samples per RNNoise frame (10 ms).
pub const FRAME: usize = FRAME_SIZE;
/// Delay added by `NoiseSuppressor::process`: one frame of buffering plus RNNoise's own two frames (30 ms).
pub const LATENCY_SAMPLES: usize = 3 * FRAME_SIZE;

const SCALE: f32 = 32767.0;

/// Streaming noise suppressor. Feed any number of samples at a time; the output is the input delayed by
/// `LATENCY_SAMPLES` with the background noise removed.
pub struct NoiseSuppressor {
    state: Box<DenoiseState>,
    strength: f32,
    /// Samples collected for the next frame.
    input: [f32; FRAME_SIZE],
    /// The finished frame being handed out while the next one is collected.
    output: [f32; FRAME_SIZE],
    pos: usize,
    /// The last two input frames, to line the dry signal up with RNNoise's output.
    dry: [[f32; FRAME_SIZE]; 2],
    dry_slot: usize,
    scratch_in: [f32; FRAME_SIZE],
    scratch_out: [f32; FRAME_SIZE],
    vad: f32,
}

impl Default for NoiseSuppressor {
    fn default() -> Self {
        Self::new()
    }
}

impl NoiseSuppressor {
    /// Creates a suppressor at full strength. The model is parsed once per process, on first use.
    pub fn new() -> NoiseSuppressor {
        NoiseSuppressor {
            state: DenoiseState::new(),
            strength: 1.0,
            input: [0.0; FRAME_SIZE],
            output: [0.0; FRAME_SIZE],
            pos: 0,
            dry: [[0.0; FRAME_SIZE]; 2],
            dry_slot: 0,
            scratch_in: [0.0; FRAME_SIZE],
            scratch_out: [0.0; FRAME_SIZE],
            vad: 0.0,
        }
    }

    /// Loads the model now instead of on the first frame, e.g. on a background thread at startup.
    pub fn preload() {
        nnet::model();
    }

    /// How much of the denoised signal to use, 0 to 100 percent. 100 is fully denoised, 0 is the original.
    pub fn set_strength(&mut self, percent: f32) {
        self.strength = if percent.is_finite() { percent.clamp(0.0, 100.0) * 0.01 } else { 1.0 };
    }

    pub fn strength(&self) -> f32 {
        self.strength * 100.0
    }

    /// RNNoise's estimate (0 to 1) that the last frame held speech.
    pub fn voice_probability(&self) -> f32 {
        self.vad
    }

    /// Forgets all audio, e.g. after the microphone changes. Keeps the strength.
    pub fn reset(&mut self) {
        self.state.clear();
        self.input = [0.0; FRAME_SIZE];
        self.output = [0.0; FRAME_SIZE];
        self.pos = 0;
        self.dry = [[0.0; FRAME_SIZE]; 2];
        self.dry_slot = 0;
        self.vad = 0.0;
    }

    /// Denoises mono 48 kHz samples in place.
    pub fn process(&mut self, samples: &mut [f32]) {
        for s in samples.iter_mut() {
            let x = if s.is_finite() { *s } else { 0.0 };
            self.input[self.pos] = x;
            *s = self.output[self.pos];
            self.pos += 1;
            if self.pos == FRAME_SIZE {
                self.pos = 0;
                self.run_frame();
            }
        }
    }

    fn run_frame(&mut self) {
        for (d, &x) in self.scratch_in.iter_mut().zip(&self.input) {
            *d = x * SCALE;
        }
        self.vad = self.state.process_frame(&mut self.scratch_out, &self.scratch_in);
        // The output belongs to the frame from two frames ago; that one is in the slot we are about to reuse.
        let dry = &mut self.dry[self.dry_slot];
        let s = self.strength;
        let mut bad = false;
        for i in 0..FRAME_SIZE {
            let wet = self.scratch_out[i] * (1.0 / SCALE);
            bad |= !wet.is_finite();
            self.output[i] = if s >= 1.0 {
                wet
            } else if s <= 0.0 {
                dry[i]
            } else {
                dry[i] + s * (wet - dry[i])
            };
            dry[i] = self.input[i];
        }
        self.dry_slot ^= 1;
        if bad {
            // Should never happen, but a poisoned state would stay silent forever.
            self.output.fill(0.0);
            self.state.clear();
        }
    }
}

/// Processes whole 480-sample frames directly, without the extra frame of buffering. Used for testing
/// against the C library, which works the same way.
pub struct FrameDenoiser(Box<DenoiseState>);

impl Default for FrameDenoiser {
    fn default() -> Self {
        FrameDenoiser(DenoiseState::new())
    }
}

impl FrameDenoiser {
    /// One frame of 480 samples at full scale ±1; returns the voice probability.
    pub fn process(&mut self, out: &mut [f32; FRAME_SIZE], input: &[f32; FRAME_SIZE]) -> f32 {
        let mut x = [0.0f32; FRAME_SIZE];
        for (d, &v) in x.iter_mut().zip(input) {
            *d = v * SCALE;
        }
        let vad = self.0.process_frame(out, &x);
        for v in out.iter_mut() {
            *v *= 1.0 / SCALE;
        }
        vad
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(n: usize, amp: f32, seed: &mut u32) -> Vec<f32> {
        (0..n)
            .map(|_| {
                *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (*seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 * amp - amp
            })
            .collect()
    }

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }

    #[test]
    fn removes_steady_noise() {
        let mut seed = 1;
        let mut buf = noise(48_000 * 3, 0.05, &mut seed);
        let before = rms(&buf[96_000..]);
        let mut ns = NoiseSuppressor::new();
        // Odd chunk sizes on purpose.
        for chunk in buf.chunks_mut(333) {
            ns.process(chunk);
        }
        let after = rms(&buf[96_000..]);
        assert!(after < before * 0.1, "white noise only went from {before} to {after}");
    }

    #[test]
    fn zero_strength_is_the_input_delayed() {
        let mut seed = 7;
        let input = noise(4800, 0.3, &mut seed);
        let mut buf = input.clone();
        let mut ns = NoiseSuppressor::new();
        ns.set_strength(0.0);
        ns.process(&mut buf);
        for i in LATENCY_SAMPLES..buf.len() {
            assert_eq!(buf[i], input[i - LATENCY_SAMPLES]);
        }
        assert!(buf[..LATENCY_SAMPLES].iter().all(|&v| v == 0.0));
    }

    #[test]
    fn survives_bad_input() {
        let mut ns = NoiseSuppressor::new();
        let mut buf = vec![f32::NAN; 2000];
        buf[5] = f32::INFINITY;
        ns.process(&mut buf);
        let mut more = vec![0.1f32; 4800];
        ns.process(&mut more);
        assert!(more.iter().all(|v| v.is_finite()));
    }
}
