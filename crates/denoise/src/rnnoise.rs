//! One RNNoise frame: analysis, the network, pitch filtering and synthesis (denoise.c).

use super::fft::{Cpx, Fft};
use super::nnet::{self, RnnState, CONV1_IN, NB_GAINS};
use super::pitch;
use std::sync::OnceLock;

pub const FRAME_SIZE: usize = 480;
const WINDOW_SIZE: usize = 2 * FRAME_SIZE;
const FREQ_SIZE: usize = FRAME_SIZE + 1;
const NB_BANDS: usize = 32;
const NB_FEATURES: usize = 2 * NB_BANDS + 1;
pub const PITCH_MIN_PERIOD: usize = 60;
pub const PITCH_MAX_PERIOD: usize = 768;
pub const PITCH_FRAME_SIZE: usize = 960;
pub const PITCH_BUF_SIZE: usize = PITCH_MAX_PERIOD + PITCH_FRAME_SIZE;

const _: () = assert!(NB_GAINS == NB_BANDS && CONV1_IN == NB_FEATURES);

/// Band edges in FFT bins (ERB-like spacing, 32 bands up to 20 kHz).
const EBAND: [usize; NB_BANDS + 2] = [
    0, 2, 4, 6, 8, 10, 12, 15, 18, 21, 24, 28, 32, 36, 41, 47, 53, 60, 68, 77, 87, 98, 110, 124, 140, 157, 176, 198, 223, 251,
    282, 317, 356, 400,
];

struct Tables {
    fft: Fft,
    half_window: [f32; FRAME_SIZE],
    dct: [f32; NB_BANDS * NB_BANDS],
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let pi = std::f64::consts::PI;
        let mut half_window = [0.0f32; FRAME_SIZE];
        for (i, w) in half_window.iter_mut().enumerate() {
            let s = (0.5 * pi * (i as f64 + 0.5) / FRAME_SIZE as f64).sin();
            *w = (0.5 * pi * s * s).sin() as f32;
        }
        let mut dct = [0.0f32; NB_BANDS * NB_BANDS];
        for i in 0..NB_BANDS {
            for j in 0..NB_BANDS {
                let mut v = ((i as f64 + 0.5) * j as f64 * pi / NB_BANDS as f64).cos() as f32;
                if j == 0 {
                    v = (v as f64 * 0.5f64.sqrt()) as f32;
                }
                dct[i * NB_BANDS + j] = v;
            }
        }
        Tables { fft: Fft::new(WINDOW_SIZE), half_window, dct }
    })
}

/// The state of one RNNoise stream. Big (a few tens of KB), so keep it boxed.
pub struct DenoiseState {
    model: &'static nnet::Model,
    analysis_mem: [f32; FRAME_SIZE],
    synthesis_mem: [f32; FRAME_SIZE],
    pitch_buf: [f32; PITCH_BUF_SIZE],
    last_gain: f32,
    last_period: i32,
    mem_hp_x: [f32; 2],
    lastg: [f32; NB_BANDS],
    rnn: RnnState,
    delayed_x: [Cpx; FREQ_SIZE],
    delayed_p: [Cpx; FREQ_SIZE],
    delayed_ex: [f32; NB_BANDS],
    delayed_ep: [f32; NB_BANDS],
    delayed_exp: [f32; NB_BANDS],
    // Scratch, so a frame allocates nothing.
    win_in: [Cpx; WINDOW_SIZE],
    win_out: [Cpx; WINDOW_SIZE],
    pitch_lp: [f32; pitch::LP_SIZE],
}

impl DenoiseState {
    pub fn new() -> Box<DenoiseState> {
        Box::new(Self::fresh())
    }

    /// Back to silence, without allocating.
    pub fn clear(&mut self) {
        *self = Self::fresh();
    }

    fn fresh() -> DenoiseState {
        tables();
        DenoiseState {
            model: nnet::model(),
            analysis_mem: [0.0; FRAME_SIZE],
            synthesis_mem: [0.0; FRAME_SIZE],
            pitch_buf: [0.0; PITCH_BUF_SIZE],
            last_gain: 0.0,
            last_period: 0,
            mem_hp_x: [0.0; 2],
            lastg: [0.0; NB_BANDS],
            rnn: RnnState::default(),
            delayed_x: [Cpx::default(); FREQ_SIZE],
            delayed_p: [Cpx::default(); FREQ_SIZE],
            delayed_ex: [0.0; NB_BANDS],
            delayed_ep: [0.0; NB_BANDS],
            delayed_exp: [0.0; NB_BANDS],
            win_in: [Cpx::default(); WINDOW_SIZE],
            win_out: [Cpx::default(); WINDOW_SIZE],
            pitch_lp: [0.0; pitch::LP_SIZE],
        }
    }

    /// rnnoise_process_frame(): 480 samples at 48 kHz in 16-bit scale (±32768), output delayed by one frame.
    /// Returns the probability that the frame holds voice.
    pub fn process_frame(&mut self, out: &mut [f32], input: &[f32]) -> f32 {
        let mut x = [0.0f32; FRAME_SIZE];
        let mut big_x = [Cpx::default(); FREQ_SIZE];
        let mut p = [Cpx::default(); FREQ_SIZE];
        let mut ex = [0.0f32; NB_BANDS];
        let mut ep = [0.0f32; NB_BANDS];
        let mut exp = [0.0f32; NB_BANDS];
        let mut features = [0.0f32; NB_FEATURES];
        let mut g = [0.0f32; NB_GAINS];
        let mut gf = [0.0f32; FREQ_SIZE];
        gf[0] = 1.0;
        let mut vad_prob = 0.0;
        biquad(&mut x, &mut self.mem_hp_x, &input[..FRAME_SIZE]);
        let silence = self.compute_frame_features(&mut big_x, &mut p, &mut ex, &mut ep, &mut exp, &mut features, &x);
        if !silence {
            vad_prob = nnet::compute_rnn(self.model, &mut self.rnn, &mut g, &features);
            pitch_filter(&mut self.delayed_x, &self.delayed_p, &self.delayed_ex, &self.delayed_ep, &self.delayed_exp, &g);
            for i in 0..NB_BANDS {
                let alpha = 0.6f32;
                // Cap the decay at 0.6 per frame, and track the energy change for the next frame's floor.
                g[i] = g[i].max(alpha * self.lastg[i]);
                let ratio = g[i] as f64 * (self.delayed_ex[i] as f64 + 1e-3) / (ex[i] as f64 + 1e-3);
                self.lastg[i] = ratio.min(1.0) as f32;
            }
            interp_band_gain(&mut gf, &g);
            for (b, &gain) in self.delayed_x.iter_mut().zip(&gf) {
                b.r *= gain;
                b.i *= gain;
            }
        }
        self.frame_synthesis(out);
        self.delayed_x = big_x;
        self.delayed_p = p;
        self.delayed_ex = ex;
        self.delayed_ep = ep;
        self.delayed_exp = exp;
        vad_prob
    }

    #[allow(clippy::too_many_arguments)]
    fn compute_frame_features(
        &mut self,
        big_x: &mut [Cpx; FREQ_SIZE],
        big_p: &mut [Cpx; FREQ_SIZE],
        ex: &mut [f32; NB_BANDS],
        ep: &mut [f32; NB_BANDS],
        exp: &mut [f32; NB_BANDS],
        features: &mut [f32; NB_FEATURES],
        input: &[f32; FRAME_SIZE],
    ) -> bool {
        let t = tables();
        // Frame analysis.
        let mut x = [0.0f32; WINDOW_SIZE];
        x[..FRAME_SIZE].copy_from_slice(&self.analysis_mem);
        x[FRAME_SIZE..].copy_from_slice(input);
        self.analysis_mem.copy_from_slice(input);
        apply_window(&mut x, &t.half_window);
        self.forward_transform(big_x, &x);
        compute_band_energy(ex, big_x);
        // Pitch.
        self.pitch_buf.copy_within(FRAME_SIZE.., 0);
        self.pitch_buf[PITCH_BUF_SIZE - FRAME_SIZE..].copy_from_slice(input);
        pitch::downsample(&self.pitch_buf, &mut self.pitch_lp, PITCH_BUF_SIZE);
        let mut pitch_index = pitch::search(
            &self.pitch_lp[PITCH_MAX_PERIOD >> 1..],
            &self.pitch_lp,
            PITCH_FRAME_SIZE,
            PITCH_MAX_PERIOD - 3 * PITCH_MIN_PERIOD,
        );
        pitch_index = PITCH_MAX_PERIOD as i32 - pitch_index;
        let gain = pitch::remove_doubling(
            &self.pitch_lp,
            PITCH_MAX_PERIOD as i32,
            PITCH_MIN_PERIOD as i32,
            PITCH_FRAME_SIZE as i32,
            &mut pitch_index,
            self.last_period,
            self.last_gain,
        );
        self.last_period = pitch_index;
        self.last_gain = gain;
        let start = PITCH_BUF_SIZE - WINDOW_SIZE - pitch_index as usize;
        let mut pw = [0.0f32; WINDOW_SIZE];
        pw.copy_from_slice(&self.pitch_buf[start..start + WINDOW_SIZE]);
        apply_window(&mut pw, &t.half_window);
        self.forward_transform(big_p, &pw);
        compute_band_energy(ep, big_p);
        compute_band_corr(exp, big_x, big_p);
        for i in 0..NB_BANDS {
            exp[i] = (exp[i] as f64 / (0.001 + (ex[i] * ep[i]) as f64).sqrt()) as f32;
        }
        let (ly_feats, rest) = features.split_at_mut(NB_BANDS);
        dct(&mut rest[..NB_BANDS], exp, &t.dct);
        rest[NB_BANDS] = (0.01 * (pitch_index - 300) as f64) as f32;
        let mut ly = [0.0f32; NB_BANDS];
        let (mut log_max, mut follow, mut e) = (-2.0f32, -2.0f32, 0.0f32);
        for i in 0..NB_BANDS {
            ly[i] = (1e-2 + ex[i] as f64).log10() as f32;
            ly[i] = (log_max - 7.0).max((follow - 1.5).max(ly[i]));
            log_max = log_max.max(ly[i]);
            follow = (follow - 1.5).max(ly[i]);
            e += ex[i];
        }
        if e < 0.04 {
            // No audio: leave the state alone.
            features.fill(0.0);
            return true;
        }
        dct(ly_feats, &ly, &t.dct);
        features[0] -= 12.0;
        features[1] -= 4.0;
        false
    }

    fn forward_transform(&mut self, out: &mut [Cpx; FREQ_SIZE], input: &[f32; WINDOW_SIZE]) {
        for (c, &v) in self.win_in.iter_mut().zip(input) {
            *c = Cpx { r: v, i: 0.0 };
        }
        tables().fft.forward(&self.win_in, &mut self.win_out);
        out.copy_from_slice(&self.win_out[..FREQ_SIZE]);
    }

    fn frame_synthesis(&mut self, out: &mut [f32]) {
        let t = tables();
        // Inverse transform: mirror the spectrum, forward FFT, read it back reversed.
        self.win_in[..FREQ_SIZE].copy_from_slice(&self.delayed_x);
        for i in FREQ_SIZE..WINDOW_SIZE {
            let m = self.win_in[WINDOW_SIZE - i];
            self.win_in[i] = Cpx { r: m.r, i: -m.i };
        }
        t.fft.forward(&self.win_in, &mut self.win_out);
        let mut x = [0.0f32; WINDOW_SIZE];
        x[0] = WINDOW_SIZE as f32 * self.win_out[0].r;
        for i in 1..WINDOW_SIZE {
            x[i] = WINDOW_SIZE as f32 * self.win_out[WINDOW_SIZE - i].r;
        }
        apply_window(&mut x, &t.half_window);
        for i in 0..FRAME_SIZE {
            out[i] = x[i] + self.synthesis_mem[i];
        }
        self.synthesis_mem.copy_from_slice(&x[FRAME_SIZE..]);
    }
}

/// The 2nd order high-pass in front of everything (rnn_biquad), with the double-precision intermediate of the C code.
fn biquad(y: &mut [f32], mem: &mut [f32; 2], x: &[f32]) {
    const B: [f32; 2] = [-2.0, 1.0];
    const A: [f32; 2] = [-1.99599, 0.99600];
    for (yo, &xi) in y.iter_mut().zip(x) {
        let yi = xi + mem[0];
        mem[0] = (mem[1] as f64 + (B[0] as f64 * xi as f64 - A[0] as f64 * yi as f64)) as f32;
        mem[1] = (B[1] as f64 * xi as f64 - A[1] as f64 * yi as f64) as f32;
        *yo = yi;
    }
}

fn apply_window(x: &mut [f32; WINDOW_SIZE], w: &[f32; FRAME_SIZE]) {
    for i in 0..FRAME_SIZE {
        x[i] *= w[i];
        x[WINDOW_SIZE - 1 - i] *= w[i];
    }
}

fn band_sum(out: &mut [f32; NB_BANDS], val: impl Fn(usize) -> f32) {
    let mut sum = [0.0f32; NB_BANDS + 2];
    for i in 0..NB_BANDS + 1 {
        let band_size = EBAND[i + 1] - EBAND[i];
        for j in 0..band_size {
            let frac = j as f32 / band_size as f32;
            let tmp = val(EBAND[i] + j);
            sum[i] += (1.0 - frac) * tmp;
            sum[i + 1] += frac * tmp;
        }
    }
    sum[1] = (sum[0] + sum[1]) * 2.0 / 3.0;
    sum[NB_BANDS] = (sum[NB_BANDS] + sum[NB_BANDS + 1]) * 2.0 / 3.0;
    out.copy_from_slice(&sum[1..NB_BANDS + 1]);
}

fn compute_band_energy(out: &mut [f32; NB_BANDS], x: &[Cpx; FREQ_SIZE]) {
    band_sum(out, |k| {
        let mut t = x[k].r * x[k].r;
        t += x[k].i * x[k].i;
        t
    });
}

fn compute_band_corr(out: &mut [f32; NB_BANDS], x: &[Cpx; FREQ_SIZE], p: &[Cpx; FREQ_SIZE]) {
    band_sum(out, |k| {
        let mut t = x[k].r * p[k].r;
        t += x[k].i * p[k].i;
        t
    });
}

/// Spreads band values over bins. Bins from 400 (20 kHz) up are left as they are.
fn interp_band_gain(g: &mut [f32; FREQ_SIZE], band: &[f32; NB_BANDS]) {
    for i in 1..NB_BANDS {
        let band_size = EBAND[i + 1] - EBAND[i];
        for j in 0..band_size {
            let frac = j as f32 / band_size as f32;
            g[EBAND[i] + j] = (1.0 - frac) * band[i - 1] + frac * band[i];
        }
    }
    for j in 0..EBAND[1] {
        g[j] = band[0];
    }
    for j in EBAND[NB_BANDS]..EBAND[NB_BANDS + 1] {
        g[j] = band[NB_BANDS - 1];
    }
}

fn dct(out: &mut [f32], input: &[f32; NB_BANDS], table: &[f32; NB_BANDS * NB_BANDS]) {
    let scale = (2.0f64 / 22.0).sqrt();
    for i in 0..NB_BANDS {
        let mut sum = 0.0f32;
        for j in 0..NB_BANDS {
            sum += input[j] * table[j * NB_BANDS + i];
        }
        out[i] = (sum as f64 * scale) as f32;
    }
}

fn pitch_filter(
    x: &mut [Cpx; FREQ_SIZE],
    p: &[Cpx; FREQ_SIZE],
    ex: &[f32; NB_BANDS],
    ep: &[f32; NB_BANDS],
    exp: &[f32; NB_BANDS],
    g: &[f32; NB_BANDS],
) {
    let mut r = [0.0f32; NB_BANDS];
    let mut rf = [0.0f32; FREQ_SIZE];
    let mut new_e = [0.0f32; NB_BANDS];
    let mut norm = [0.0f32; NB_BANDS];
    let mut normf = [0.0f32; FREQ_SIZE];
    for i in 0..NB_BANDS {
        r[i] = if exp[i] > g[i] {
            1.0
        } else {
            let (e2, g2) = (exp[i] * exp[i], g[i] * g[i]);
            ((e2 * (1.0 - g2)) as f64 / (0.001 + (g2 * (1.0 - e2)) as f64)) as f32
        };
        r[i] = (r[i].max(0.0).min(1.0) as f64).sqrt() as f32;
        r[i] = (r[i] as f64 * ((ex[i] as f64) / (1e-8 + ep[i] as f64)).sqrt()) as f32;
    }
    interp_band_gain(&mut rf, &r);
    for i in 0..FREQ_SIZE {
        x[i].r += rf[i] * p[i].r;
        x[i].i += rf[i] * p[i].i;
    }
    compute_band_energy(&mut new_e, x);
    for i in 0..NB_BANDS {
        norm[i] = ((ex[i] as f64) / (1e-8 + new_e[i] as f64)).sqrt() as f32;
    }
    interp_band_gain(&mut normf, &norm);
    for i in 0..FREQ_SIZE {
        x[i].r *= normf[i];
        x[i].i *= normf[i];
    }
}
