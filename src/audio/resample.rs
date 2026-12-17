//! A streaming windowed-sinc resampler for decoded files.

const PHASES: usize = 256;
const HALF_TAPS: usize = 16;

pub struct Resampler {
    /// Input frames consumed per output frame.
    step: f64,
    half: usize,
    table: Vec<f32>,
    buf: Vec<[f32; 2]>,
    pos: f64,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let step = from as f64 / to as f64;
        // When going down, lower the cutoff so that nothing folds back as noise.
        let cutoff = (1.0 / step).min(1.0) * 0.96;
        let half = (HALF_TAPS as f64 * step.max(1.0)).ceil() as usize;
        let taps = half * 2;
        let mut table = vec![0.0f32; (PHASES + 1) * taps];
        for p in 0..=PHASES {
            let frac = p as f64 / PHASES as f64;
            let row = &mut table[p * taps..(p + 1) * taps];
            let mut sum = 0.0;
            for (i, t) in row.iter_mut().enumerate() {
                let x = i as f64 - (half as f64 - 1.0) - frac;
                let v = sinc(x * cutoff) * blackman(x / half as f64);
                sum += v;
                *t = v as f32;
            }
            for t in row.iter_mut() {
                *t /= sum as f32;
            }
        }
        // Start with silence, so the very first input frame lines up with the first output frame.
        Self { step, half, table, buf: vec![[0.0; 2]; half - 1], pos: (half - 1) as f64 }
    }

    pub fn push(&mut self, input: &[[f32; 2]], out: &mut Vec<[f32; 2]>) {
        self.buf.extend_from_slice(input);
        let taps = self.half * 2;
        loop {
            let base = self.pos as usize;
            if base + self.half >= self.buf.len() {
                break;
            }
            let phase = (self.pos - base as f64) * PHASES as f64;
            let (p, mix) = (phase as usize, phase.fract() as f32);
            let a = &self.table[p * taps..(p + 1) * taps];
            let b = &self.table[(p + 1) * taps..(p + 2) * taps];
            let window = &self.buf[base + 1 - self.half..base + 1 + self.half];
            let mut sum = [0.0f32; 2];
            for ((s, a), b) in window.iter().zip(a).zip(b) {
                let k = a + (b - a) * mix;
                sum[0] += s[0] * k;
                sum[1] += s[1] * k;
            }
            out.push(sum);
            self.pos += self.step;
        }
        let used = (self.pos as usize).saturating_sub(self.half);
        if used > 0 {
            self.buf.drain(..used.min(self.buf.len()));
            self.pos -= used as f64;
        }
    }

    /// Pushes out the tail that was still waiting for future input.
    pub fn finish(&mut self, out: &mut Vec<[f32; 2]>) {
        let silence = vec![[0.0; 2]; self.half];
        self.push(&silence, out);
    }
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) }
}

fn blackman(x: f64) -> f64 {
    if x.abs() >= 1.0 {
        return 0.0;
    }
    let a = std::f64::consts::PI * x;
    0.42 + 0.5 * a.cos() + 0.08 * (2.0 * a).cos()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hz: f32, secs: f32) -> Vec<[f32; 2]> {
        (0..(rate as f32 * secs) as usize)
            .map(|i| {
                let v = (i as f32 * hz * std::f32::consts::TAU / rate as f32).sin();
                [v, -v]
            })
            .collect()
    }

    fn run(from: u32, input: &[[f32; 2]], block: usize) -> Vec<[f32; 2]> {
        let mut r = Resampler::new(from, 48_000);
        let mut out = Vec::new();
        for c in input.chunks(block) {
            r.push(c, &mut out);
        }
        r.finish(&mut out);
        out
    }

    #[test]
    fn keeps_pitch_level_and_length() {
        for from in [22_050, 44_100, 96_000] {
            let out = run(from, &tone(from, 1000.0, 1.0), 777);
            assert!((out.len() as i64 - 48_000).abs() < 40, "{from}: {} frames", out.len());
            let want = tone(48_000, 1000.0, 1.0);
            let worst = (200..47_000)
                .map(|i| (out[i][0] - want[i][0]).abs().max((out[i][1] - want[i][1]).abs()))
                .fold(0.0, f32::max);
            assert!(worst < 0.003, "{from}: off by {worst}");
        }
    }

    #[test]
    fn block_size_makes_no_difference() {
        let input = tone(44_100, 440.0, 0.2);
        let (a, b) = (run(44_100, &input, 64), run(44_100, &input, 100_000));
        // Rounding can tip the very last frame either way.
        assert!(a.len().abs_diff(b.len()) <= 1);
        assert!(a.iter().zip(&b).all(|(a, b)| (a[0] - b[0]).abs() < 1e-5));
    }

    #[test]
    fn removes_what_48k_cannot_hold() {
        let out = run(96_000, &tone(96_000, 30_000.0, 0.5), 1000);
        let peak = out[200..out.len() - 200].iter().map(|f| f[0].abs()).fold(0.0, f32::max);
        assert!(peak < 0.01, "30 kHz leaked through at {peak}");
    }
}
