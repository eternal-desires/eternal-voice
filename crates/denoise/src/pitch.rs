//! Pitch analysis from RNNoise (pitch.c and celt_lpc.c, floating-point build).

use super::rnnoise::{PITCH_BUF_SIZE, PITCH_FRAME_SIZE, PITCH_MAX_PERIOD};

fn inner_prod(x: &[f32], y: &[f32], n: usize) -> f32 {
    let mut sum = 0.0f32;
    for i in 0..n {
        sum += x[i] * y[i];
    }
    sum
}

fn dual_inner_prod(x: &[f32], y1: &[f32], y2: &[f32], n: usize) -> (f32, f32) {
    let (mut a, mut b) = (0.0f32, 0.0f32);
    for i in 0..n {
        a += x[i] * y1[i];
        b += x[i] * y2[i];
    }
    (a, b)
}

fn pitch_xcorr(x: &[f32], y: &[f32], xcorr: &mut [f32], len: usize, max_pitch: usize) {
    for i in 0..max_pitch {
        xcorr[i] = inner_prod(x, &y[i..], len);
    }
}

fn autocorr(x: &[f32], ac: &mut [f32], lag: usize, n: usize) {
    let fast_n = n - lag;
    pitch_xcorr(x, x, ac, fast_n, lag + 1);
    for k in 0..=lag {
        let mut d = 0.0f32;
        for i in (k + fast_n)..n {
            d += x[i] * x[i - k];
        }
        ac[k] += d;
    }
}

fn lpc(out: &mut [f32], ac: &[f32], p: usize) {
    let mut error = ac[0];
    out[..p].fill(0.0);
    if ac[0] == 0.0 {
        return;
    }
    for i in 0..p {
        let mut rr = 0.0f32;
        for j in 0..i {
            rr += out[j] * ac[i - j];
        }
        rr += ac[i + 1];
        let r = -rr / error;
        out[i] = r;
        for j in 0..(i + 1) >> 1 {
            let tmp1 = out[j];
            let tmp2 = out[i - 1 - j];
            out[j] = tmp1 + r * tmp2;
            out[i - 1 - j] = tmp2 + r * tmp1;
        }
        error -= r * r * error;
        if error < 0.001 * ac[0] {
            break;
        }
    }
}

fn fir5(x: &mut [f32], num: &[f32; 5], n: usize) {
    let mut mem = [0.0f32; 5];
    for i in 0..n {
        let mut sum = x[i];
        sum += num[0] * mem[0];
        sum += num[1] * mem[1];
        sum += num[2] * mem[2];
        sum += num[3] * mem[3];
        sum += num[4] * mem[4];
        mem[4] = mem[3];
        mem[3] = mem[2];
        mem[2] = mem[1];
        mem[1] = mem[0];
        mem[0] = x[i];
        x[i] = sum;
    }
}

/// rnn_pitch_downsample() for one channel: halves the rate and whitens with a 4th order LPC plus a zero.
pub fn downsample(x: &[f32], x_lp: &mut [f32], len: usize) {
    for i in 1..len >> 1 {
        x_lp[i] = 0.5 * (0.5 * (x[2 * i - 1] + x[2 * i + 1]) + x[2 * i]);
    }
    x_lp[0] = 0.5 * (0.5 * x[1] + x[0]);
    let mut ac = [0.0f32; 5];
    autocorr(x_lp, &mut ac, 4, len >> 1);
    // Noise floor -40 dB, then lag windowing.
    ac[0] *= 1.0001;
    for i in 1..=4 {
        ac[i] -= ac[i] * (0.008 * i as f32) * (0.008 * i as f32);
    }
    let mut coefs = [0.0f32; 4];
    lpc(&mut coefs, &ac, 4);
    let mut tmp = 1.0f32;
    for c in coefs.iter_mut() {
        tmp *= 0.9;
        *c *= tmp;
    }
    let c1 = 0.8f32;
    let lpc2 = [coefs[0] + 0.8, coefs[1] + c1 * coefs[0], coefs[2] + c1 * coefs[1], coefs[3] + c1 * coefs[2], c1 * coefs[3]];
    fir5(x_lp, &lpc2, len >> 1);
}

fn find_best_pitch(xcorr: &[f32], y: &[f32], len: usize, max_pitch: usize, best: &mut [usize; 2]) {
    let mut syy = 1.0f32;
    let mut best_num = [-1.0f32; 2];
    let mut best_den = [0.0f32; 2];
    *best = [0, 1];
    for j in 0..len {
        syy += y[j] * y[j];
    }
    for i in 0..max_pitch {
        if xcorr[i] > 0.0 {
            let xcorr16 = xcorr[i] * 1e-12;
            let num = xcorr16 * xcorr16;
            if num * best_den[1] > best_num[1] * syy {
                if num * best_den[0] > best_num[0] * syy {
                    best_num[1] = best_num[0];
                    best_den[1] = best_den[0];
                    best[1] = best[0];
                    best_num[0] = num;
                    best_den[0] = syy;
                    best[0] = i;
                } else {
                    best_num[1] = num;
                    best_den[1] = syy;
                    best[1] = i;
                }
            }
        }
        syy += y[i + len] * y[i + len] - y[i] * y[i];
        syy = syy.max(1.0);
    }
}

/// rnn_pitch_search(): returns the pitch lag in samples of the 2x downsampled signal.
pub fn search(x_lp: &[f32], y: &[f32], len: usize, max_pitch: usize) -> i32 {
    let lag = len + max_pitch;
    let mut x_lp4 = [0.0f32; PITCH_FRAME_SIZE >> 2];
    let mut y_lp4 = [0.0f32; (PITCH_FRAME_SIZE + PITCH_MAX_PERIOD) >> 2];
    let mut xcorr = [0.0f32; PITCH_MAX_PERIOD >> 1];
    for j in 0..len >> 2 {
        x_lp4[j] = x_lp[2 * j];
    }
    for j in 0..lag >> 2 {
        y_lp4[j] = y[2 * j];
    }
    // Coarse search with 4x decimation.
    pitch_xcorr(&x_lp4, &y_lp4, &mut xcorr, len >> 2, max_pitch >> 2);
    let mut best = [0usize; 2];
    find_best_pitch(&xcorr, &y_lp4, len >> 2, max_pitch >> 2, &mut best);
    // Finer search with 2x decimation.
    for i in 0..max_pitch >> 1 {
        xcorr[i] = 0.0;
        let near = |b: usize| (i as i32 - 2 * b as i32).abs() <= 2;
        if !near(best[0]) && !near(best[1]) {
            continue;
        }
        let sum = inner_prod(x_lp, &y[i..], len >> 1);
        xcorr[i] = sum.max(-1.0);
    }
    find_best_pitch(&xcorr, y, len >> 1, max_pitch >> 1, &mut best);
    // Refine by pseudo-interpolation.
    let offset = if best[0] > 0 && best[0] < (max_pitch >> 1) - 1 {
        let (a, b, c) = (xcorr[best[0] - 1], xcorr[best[0]], xcorr[best[0] + 1]);
        if (c - a) > 0.7 * (b - a) {
            1
        } else if (a - c) > 0.7 * (b - c) {
            -1
        } else {
            0
        }
    } else {
        0
    };
    2 * best[0] as i32 - offset
}

fn pitch_gain(xy: f32, xx: f32, yy: f32) -> f32 {
    (xy as f64 / ((1.0 + xx * yy) as f64).sqrt()) as f32
}

const SECOND_CHECK: [i32; 16] = [0, 0, 3, 2, 3, 2, 5, 2, 3, 2, 3, 2, 5, 2, 3, 2];

/// rnn_remove_doubling(): checks whether a fraction of the period fits better. `x` is the whole downsampled
/// buffer; returns the pitch gain and updates `t0` (in full-rate samples).
pub fn remove_doubling(
    x_all: &[f32],
    maxperiod: i32,
    minperiod: i32,
    n: i32,
    t0: &mut i32,
    prev_period: i32,
    prev_gain: f32,
) -> f32 {
    let minperiod0 = minperiod;
    let maxperiod = maxperiod / 2;
    let minperiod = minperiod / 2;
    *t0 /= 2;
    let prev_period = prev_period / 2;
    let n = n / 2;
    let base = maxperiod as usize;
    // x[k] in C is x_all[base + k]; negative k reach back into the history.
    let at = |k: i32| x_all[(base as i32 + k) as usize];
    if *t0 >= maxperiod {
        *t0 = maxperiod - 1;
    }
    let mut t = *t0;
    let t0v = *t0;
    let x = &x_all[base..];
    let (xx, xy) = dual_inner_prod(x, x, &x_all[base - t0v as usize..], n as usize);
    let mut yy_lookup = [0.0f32; PITCH_MAX_PERIOD + 1];
    yy_lookup[0] = xx;
    let mut yy = xx;
    for i in 1..=maxperiod {
        yy = yy + at(-i) * at(-i) - at(n - i) * at(n - i);
        yy_lookup[i as usize] = yy.max(0.0);
    }
    yy = yy_lookup[t0v as usize];
    let mut best_xy = xy;
    let mut best_yy = yy;
    let g0 = pitch_gain(xy, xx, yy);
    let mut g = g0;
    // Look for any pitch at T/k.
    for k in 2..=15 {
        let t1 = (2 * t0v + k) / (2 * k);
        if t1 < minperiod {
            break;
        }
        // Look for another strong correlation at t1b.
        let t1b = if k == 2 {
            if t1 + t0v > maxperiod { t0v } else { t0v + t1 }
        } else {
            (2 * SECOND_CHECK[k as usize] * t0v + k) / (2 * k)
        };
        let (mut xy1, xy2) = dual_inner_prod(x, &x_all[base - t1 as usize..], &x_all[base - t1b as usize..], n as usize);
        xy1 = 0.5 * (xy1 + xy2);
        let yy1 = 0.5 * (yy_lookup[t1 as usize] + yy_lookup[t1b as usize]);
        let g1 = pitch_gain(xy1, xx, yy1);
        let cont = if (t1 - prev_period).abs() <= 1 {
            prev_gain
        } else if (t1 - prev_period).abs() <= 2 && 5 * k * k < t0v {
            0.5 * prev_gain
        } else {
            0.0
        };
        let mut thresh = (0.3f32).max(0.7 * g0 - cont);
        // Bias against very high pitch (very short period) to avoid false-positives due to short-term correlation.
        if t1 < 3 * minperiod {
            thresh = (0.4f32).max(0.85 * g0 - cont);
        } else if t1 < 2 * minperiod {
            thresh = (0.5f32).max(0.9 * g0 - cont);
        }
        if g1 > thresh {
            best_xy = xy1;
            best_yy = yy1;
            t = t1;
            g = g1;
        }
    }
    best_xy = best_xy.max(0.0);
    let mut pg = if best_yy <= best_xy { 1.0 } else { best_xy / (best_yy + 1.0) };
    let mut xcorr = [0.0f32; 3];
    for (k, c) in xcorr.iter_mut().enumerate() {
        let lag = t + k as i32 - 1;
        *c = inner_prod(x, &x_all[(base as i32 - lag) as usize..], n as usize);
    }
    let offset = if (xcorr[2] - xcorr[0]) > 0.7 * (xcorr[1] - xcorr[0]) {
        1
    } else if (xcorr[0] - xcorr[2]) > 0.7 * (xcorr[1] - xcorr[2]) {
        -1
    } else {
        0
    };
    if pg > g {
        pg = g;
    }
    *t0 = 2 * t + offset;
    if *t0 < minperiod0 {
        *t0 = minperiod0;
    }
    pg
}

/// Size of the downsampled pitch buffer.
pub const LP_SIZE: usize = PITCH_BUF_SIZE >> 1;
