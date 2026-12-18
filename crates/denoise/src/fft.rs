//! The mixed-radix FFT that RNNoise uses (Xiph's kiss_fft as adapted in Opus), ported for the one size it needs.
//! Keeping the same butterflies and order of operations keeps the results close to the C library.

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Cpx {
    pub r: f32,
    pub i: f32,
}

impl Cpx {
    #[inline]
    fn mul(a: Cpx, b: Cpx) -> Cpx {
        Cpx { r: a.r * b.r - a.i * b.i, i: a.r * b.i + a.i * b.r }
    }
    #[inline]
    fn add(a: Cpx, b: Cpx) -> Cpx {
        Cpx { r: a.r + b.r, i: a.i + b.i }
    }
    #[inline]
    fn sub(a: Cpx, b: Cpx) -> Cpx {
        Cpx { r: a.r - b.r, i: a.i - b.i }
    }
}

pub struct Fft {
    n: usize,
    scale: f32,
    /// Radix and remaining length per stage, as kiss_fft stores them: p0, m0, p1, m1, ...
    factors: Vec<usize>,
    bitrev: Vec<usize>,
    twiddles: Vec<Cpx>,
}

impl Fft {
    pub fn new(n: usize) -> Fft {
        let twiddles = (0..n)
            .map(|i| {
                let phase = (-2.0 * std::f64::consts::PI / n as f64) * i as f64;
                Cpx { r: phase.cos() as f32, i: phase.sin() as f32 }
            })
            .collect();
        let factors = factor(n);
        let mut bitrev = vec![0; n];
        bitrev_table(0, &mut bitrev, 0, 1, &factors);
        Fft { n, scale: 1.0 / n as f32, factors, bitrev, twiddles }
    }

    /// Forward transform, scaled by 1/n like rnn_fft().
    pub fn forward(&self, input: &[Cpx], out: &mut [Cpx]) {
        for (i, x) in input[..self.n].iter().enumerate() {
            out[self.bitrev[i]] = Cpx { r: self.scale * x.r, i: self.scale * x.i };
        }
        self.run(out);
    }

    fn run(&self, f: &mut [Cpx]) {
        let mut fstride = [1usize; 8];
        let mut stages = 0;
        loop {
            let p = self.factors[2 * stages];
            let m = self.factors[2 * stages + 1];
            fstride[stages + 1] = fstride[stages] * p;
            stages += 1;
            if m == 1 {
                break;
            }
        }
        let mut m = self.factors[2 * stages - 1];
        for i in (0..stages).rev() {
            let m2 = if i != 0 { self.factors[2 * i - 1] } else { 1 };
            match self.factors[2 * i] {
                4 => self.bfly4(f, fstride[i], m, fstride[i], m2),
                3 => self.bfly3(f, fstride[i], m, fstride[i], m2),
                5 => self.bfly5(f, fstride[i], m, fstride[i], m2),
                p => unreachable!("radix {p}"),
            }
            m = m2;
        }
    }

    fn bfly4(&self, f: &mut [Cpx], fstride: usize, m: usize, n: usize, mm: usize) {
        if m == 1 {
            for i in 0..n {
                let o = 4 * i;
                let scratch0 = Cpx::sub(f[o], f[o + 2]);
                f[o] = Cpx::add(f[o], f[o + 2]);
                let mut scratch1 = Cpx::add(f[o + 1], f[o + 3]);
                f[o + 2] = Cpx::sub(f[o], scratch1);
                f[o] = Cpx::add(f[o], scratch1);
                scratch1 = Cpx::sub(f[o + 1], f[o + 3]);
                f[o + 1] = Cpx { r: scratch0.r + scratch1.i, i: scratch0.i - scratch1.r };
                f[o + 3] = Cpx { r: scratch0.r - scratch1.i, i: scratch0.i + scratch1.r };
            }
            return;
        }
        let tw = &self.twiddles;
        for i in 0..n {
            let base = i * mm;
            for j in 0..m {
                let o = base + j;
                let s0 = Cpx::mul(f[o + m], tw[j * fstride]);
                let s1 = Cpx::mul(f[o + 2 * m], tw[j * fstride * 2]);
                let s2 = Cpx::mul(f[o + 3 * m], tw[j * fstride * 3]);
                let s5 = Cpx::sub(f[o], s1);
                f[o] = Cpx::add(f[o], s1);
                let s3 = Cpx::add(s0, s2);
                let s4 = Cpx::sub(s0, s2);
                f[o + 2 * m] = Cpx::sub(f[o], s3);
                f[o] = Cpx::add(f[o], s3);
                f[o + m] = Cpx { r: s5.r + s4.i, i: s5.i - s4.r };
                f[o + 3 * m] = Cpx { r: s5.r - s4.i, i: s5.i + s4.r };
            }
        }
    }

    fn bfly3(&self, f: &mut [Cpx], fstride: usize, m: usize, n: usize, mm: usize) {
        let tw = &self.twiddles;
        let epi3 = tw[fstride * m];
        for i in 0..n {
            let base = i * mm;
            for k in 0..m {
                let o = base + k;
                let s1 = Cpx::mul(f[o + m], tw[k * fstride]);
                let s2 = Cpx::mul(f[o + 2 * m], tw[k * fstride * 2]);
                let s3 = Cpx::add(s1, s2);
                let mut s0 = Cpx::sub(s1, s2);
                f[o + m] = Cpx { r: f[o].r - s3.r * 0.5, i: f[o].i - s3.i * 0.5 };
                s0 = Cpx { r: s0.r * epi3.i, i: s0.i * epi3.i };
                f[o] = Cpx::add(f[o], s3);
                f[o + 2 * m] = Cpx { r: f[o + m].r + s0.i, i: f[o + m].i - s0.r };
                f[o + m] = Cpx { r: f[o + m].r - s0.i, i: f[o + m].i + s0.r };
            }
        }
    }

    fn bfly5(&self, f: &mut [Cpx], fstride: usize, m: usize, n: usize, mm: usize) {
        let tw = &self.twiddles;
        let ya = tw[fstride * m];
        let yb = tw[fstride * 2 * m];
        for i in 0..n {
            let base = i * mm;
            for u in 0..m {
                let (o0, o1, o2, o3, o4) = (base + u, base + u + m, base + u + 2 * m, base + u + 3 * m, base + u + 4 * m);
                let s0 = f[o0];
                let s1 = Cpx::mul(f[o1], tw[u * fstride]);
                let s2 = Cpx::mul(f[o2], tw[2 * u * fstride]);
                let s3 = Cpx::mul(f[o3], tw[3 * u * fstride]);
                let s4 = Cpx::mul(f[o4], tw[4 * u * fstride]);
                let s7 = Cpx::add(s1, s4);
                let s10 = Cpx::sub(s1, s4);
                let s8 = Cpx::add(s2, s3);
                let s9 = Cpx::sub(s2, s3);
                f[o0] = Cpx { r: f[o0].r + (s7.r + s8.r), i: f[o0].i + (s7.i + s8.i) };
                let s5 = Cpx { r: s0.r + (s7.r * ya.r + s8.r * yb.r), i: s0.i + (s7.i * ya.r + s8.i * yb.r) };
                let s6 = Cpx { r: s10.i * ya.i + s9.i * yb.i, i: -(s10.r * ya.i + s9.r * yb.i) };
                f[o1] = Cpx::sub(s5, s6);
                f[o4] = Cpx::add(s5, s6);
                let s11 = Cpx { r: s0.r + (s7.r * yb.r + s8.r * ya.r), i: s0.i + (s7.i * yb.r + s8.i * ya.r) };
                let s12 = Cpx { r: s9.i * ya.i - s10.i * yb.i, i: s10.r * yb.i - s9.r * ya.i };
                f[o2] = Cpx::add(s11, s12);
                f[o3] = Cpx::sub(s11, s12);
            }
        }
    }
}

/// kf_factor(): powers of 4 first, then 2, 3, 5, reversed so the radix 4 stages come last.
fn factor(mut n: usize) -> Vec<usize> {
    let total = n;
    let mut radices = Vec::new();
    let mut p = 4;
    while n > 1 {
        while n % p != 0 {
            p = match p {
                4 => 2,
                2 => 3,
                _ => p + 2,
            };
            if p * p > n {
                p = n;
            }
        }
        n /= p;
        assert!(p <= 5, "unsupported FFT size {total}");
        radices.push(p);
        if p == 2 && radices.len() > 2 {
            let last = radices.len() - 1;
            radices[last] = 4;
            radices[1] = 2;
        }
    }
    radices.reverse();
    let mut factors = Vec::new();
    let mut m = total;
    for p in radices {
        m /= p;
        factors.push(p);
        factors.push(m);
    }
    factors
}

fn bitrev_table(fout: usize, f: &mut [usize], at: usize, fstride: usize, factors: &[usize]) {
    let (p, m) = (factors[0], factors[1]);
    if m == 1 {
        for j in 0..p {
            f[at + j * fstride] = fout + j;
        }
    } else {
        let mut fout = fout;
        for j in 0..p {
            bitrev_table(fout, f, at + j * fstride, fstride * p, &factors[2..]);
            fout += m;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_a_plain_dft() {
        let n = 960;
        let fft = Fft::new(n);
        assert_eq!(fft.factors, vec![5, 192, 3, 64, 4, 16, 4, 4, 4, 1]);
        let input: Vec<Cpx> = (0..n)
            .map(|i| Cpx { r: ((i * 7919) % 1000) as f32 / 500.0 - 1.0, i: ((i * 104729) % 777) as f32 / 400.0 - 1.0 })
            .collect();
        let mut out = vec![Cpx::default(); n];
        fft.forward(&input, &mut out);
        for k in [0, 1, 2, 17, 240, 479, 480, 481, 959] {
            let (mut r, mut im) = (0f64, 0f64);
            for (t, x) in input.iter().enumerate() {
                let a = -2.0 * std::f64::consts::PI * (k * t) as f64 / n as f64;
                r += x.r as f64 * a.cos() - x.i as f64 * a.sin();
                im += x.r as f64 * a.sin() + x.i as f64 * a.cos();
            }
            assert!((out[k].r as f64 - r / n as f64).abs() < 1e-5, "bin {k}");
            assert!((out[k].i as f64 - im / n as f64).abs() < 1e-5, "bin {k}");
        }
    }
}
