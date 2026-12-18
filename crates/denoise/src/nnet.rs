//! RNNoise's neural network (rnn.c, nnet.c and the generic C path of vec.h), floating-point weights only.

use std::sync::OnceLock;

/// Xiph's RNNoise "little" model (model release 0a8755f8), float arrays only. See model/README.md.
static BLOB: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/model/rnnoise_little.bin"));

pub const CONV1_IN: usize = 65;
const CONV1_OUT: usize = 128;
const CONV2_OUT: usize = 384;
const GRU: usize = 384;
pub const NB_GAINS: usize = 32;
const CAT: usize = CONV2_OUT + 3 * GRU;

struct Linear {
    bias: Vec<f32>,
    weights: Vec<f32>,
    /// Sparse layout: per block of 8 outputs, a count and then the first input of each 4-wide column group.
    idx: Option<Vec<i32>>,
    diag: Option<Vec<f32>>,
    inputs: usize,
    outputs: usize,
}

pub struct Model {
    conv1: Linear,
    conv2: Linear,
    gru: [(Linear, Linear); 3],
    dense_out: Linear,
    vad_dense: Linear,
}

/// The model, parsed on first use and shared by every denoiser.
pub fn model() -> &'static Model {
    static MODEL: OnceLock<Model> = OnceLock::new();
    MODEL.get_or_init(|| Model::parse(BLOB).expect("the built-in RNNoise model is damaged"))
}

struct Arrays<'a>(Vec<(&'a str, &'a [u8])>);

impl<'a> Arrays<'a> {
    fn parse(mut data: &'a [u8]) -> Option<Self> {
        let mut list = Vec::new();
        while !data.is_empty() {
            let head = data.get(..64)?;
            if &head[..4] != b"DNNw" {
                return None;
            }
            let int = |o: usize| i32::from_le_bytes(head[o..o + 4].try_into().unwrap());
            let (size, block) = (int(12) as usize, int(16) as usize);
            let name = &head[20..64];
            let name = std::str::from_utf8(&name[..name.iter().position(|&b| b == 0)?]).ok()?;
            if block < size || data.len() < 64 + block {
                return None;
            }
            list.push((name, &data[64..64 + size]));
            data = &data[64 + block..];
        }
        Some(Arrays(list))
    }

    fn raw(&self, name: &str) -> Option<&'a [u8]> {
        self.0.iter().find(|(n, _)| *n == name).map(|(_, d)| *d)
    }

    fn floats(&self, name: &str, count: usize) -> Option<Vec<f32>> {
        let raw = self.raw(name)?;
        (raw.len() == count * 4).then(|| raw.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect())
    }

    fn ints(&self, name: &str) -> Option<Vec<i32>> {
        Some(self.raw(name)?.chunks_exact(4).map(|c| i32::from_le_bytes(c.try_into().unwrap())).collect())
    }

    fn linear(&self, prefix: &str, sparse: bool, diag: bool, inputs: usize, outputs: usize) -> Option<Linear> {
        let bias = self.floats(&format!("{prefix}_bias"), outputs)?;
        let (idx, blocks) = if sparse {
            let idx = self.ints(&format!("{prefix}_weights_idx"))?;
            let blocks = check_idx(&idx, inputs, outputs)?;
            (Some(idx), blocks * 32)
        } else {
            (None, inputs * outputs)
        };
        let weights = self.floats(&format!("{prefix}_weights_float"), blocks)?;
        let diag = if diag { Some(self.floats(&format!("{prefix}_weights_diag"), outputs)?) } else { None };
        Some(Linear { bias, weights, idx, diag, inputs, outputs })
    }
}

/// Validates a sparse index table the way find_idx_check() does and returns the number of 8x4 blocks.
fn check_idx(idx: &[i32], inputs: usize, outputs: usize) -> Option<usize> {
    let (mut at, mut rows, mut total) = (0, outputs as i64, 0);
    while at < idx.len() {
        let n = usize::try_from(idx[at]).ok()?;
        at += 1;
        for &pos in idx.get(at..at + n)? {
            if pos < 0 || pos as usize + 3 >= inputs || pos & 3 != 0 {
                return None;
            }
        }
        at += n;
        rows -= 8;
        total += n;
    }
    (rows == 0).then_some(total)
}

impl Model {
    fn parse(blob: &[u8]) -> Option<Model> {
        let a = Arrays::parse(blob)?;
        let gru = |n: usize| -> Option<(Linear, Linear)> {
            Some((
                a.linear(&format!("gru{n}_input"), true, false, GRU, 3 * GRU)?,
                a.linear(&format!("gru{n}_recurrent"), true, true, GRU, 3 * GRU)?,
            ))
        };
        Some(Model {
            conv1: a.linear("conv1", false, false, 3 * CONV1_IN, CONV1_OUT)?,
            conv2: a.linear("conv2", false, false, 3 * CONV1_OUT, CONV2_OUT)?,
            gru: [gru(1)?, gru(2)?, gru(3)?],
            dense_out: a.linear("dense_out", false, false, CAT, NB_GAINS)?,
            vad_dense: a.linear("vad_dense", false, false, CAT, 1)?,
        })
    }
}

/// The recurrent state, plus scratch space so that a frame needs no allocation.
pub struct RnnState {
    conv1: [f32; 2 * CONV1_IN],
    conv2: [f32; 2 * CONV1_OUT],
    gru: [[f32; GRU]; 3],
    cat: [f32; CAT],
    tmp: [f32; 3 * CONV1_OUT],
    zrh: [f32; 3 * GRU],
    recur: [f32; 3 * GRU],
}

impl Default for RnnState {
    fn default() -> Self {
        RnnState {
            conv1: [0.0; 2 * CONV1_IN],
            conv2: [0.0; 2 * CONV1_OUT],
            gru: [[0.0; GRU]; 3],
            cat: [0.0; CAT],
            tmp: [0.0; 3 * CONV1_OUT],
            zrh: [0.0; 3 * GRU],
            recur: [0.0; 3 * GRU],
        }
    }
}

fn tanh_approx(x: f32) -> f32 {
    const N0: f32 = 952.528_015_14;
    const N1: f32 = 96.392_356_87;
    const N2: f32 = 0.608_630_42;
    const D0: f32 = 952.723_999_02;
    const D1: f32 = 413.368_011_47;
    const D2: f32 = 11.886_009_22;
    let x2 = x * x;
    let num = (N2 * x2 + N1) * x2 + N0;
    let den = (D2 * x2 + D1) * x2 + D0;
    let y = num * x / den;
    // MAX32(-1, MIN32(1, y)), which also lets NaN through like the C code.
    let y = if 1.0 < y { 1.0 } else { y };
    if -1.0 > y { -1.0 } else { y }
}

fn sigmoid_approx(x: f32) -> f32 {
    0.5 + 0.5 * tanh_approx(0.5 * x)
}

fn tanh_all(v: &mut [f32]) {
    v.iter_mut().for_each(|x| *x = tanh_approx(*x));
}

fn sigmoid_all(v: &mut [f32]) {
    v.iter_mut().for_each(|x| *x = sigmoid_approx(*x));
}

fn compute_linear(l: &Linear, out: &mut [f32], input: &[f32]) {
    let n = l.outputs;
    let out = &mut out[..n];
    out.fill(0.0);
    match &l.idx {
        Some(idx) => {
            // sparse_sgemv8x4
            let (mut ip, mut w) = (0, 0);
            for block in out.chunks_exact_mut(8) {
                let cols = idx[ip] as usize;
                ip += 1;
                let mut acc = [0.0f32; 8];
                for _ in 0..cols {
                    let pos = idx[ip] as usize;
                    ip += 1;
                    let ws: &[f32; 32] = l.weights[w..w + 32].try_into().unwrap();
                    let xs: &[f32; 4] = input[pos..pos + 4].try_into().unwrap();
                    for k in 0..4 {
                        for r in 0..8 {
                            acc[r] += ws[8 * k + r] * xs[k];
                        }
                    }
                    w += 32;
                }
                block.copy_from_slice(&acc);
            }
        }
        None => {
            // sgemv: weights are stored input-major (column stride = outputs)
            for (j, &xj) in input[..l.inputs].iter().enumerate() {
                let col = &l.weights[j * n..j * n + n];
                for (o, &wv) in out.iter_mut().zip(col) {
                    *o += wv * xj;
                }
            }
        }
    }
    for (o, b) in out.iter_mut().zip(&l.bias) {
        *o += b;
    }
    if let Some(diag) = &l.diag {
        let m = l.inputs;
        for i in 0..m {
            out[i] += diag[i] * input[i];
            out[i + m] += diag[i + m] * input[i];
            out[i + 2 * m] += diag[i + 2 * m] * input[i];
        }
    }
}

fn conv1d(l: &Linear, out: &mut [f32], mem: &mut [f32], input: &[f32], tmp: &mut [f32]) {
    let hist = l.inputs - input.len();
    tmp[..hist].copy_from_slice(&mem[..hist]);
    tmp[hist..l.inputs].copy_from_slice(input);
    compute_linear(l, out, &tmp[..l.inputs]);
    tanh_all(&mut out[..l.outputs]);
    mem[..hist].copy_from_slice(&tmp[input.len()..l.inputs]);
}

fn gru(input: &Linear, recurrent: &Linear, state: &mut [f32; GRU], x: &[f32], zrh: &mut [f32; 3 * GRU], recur: &mut [f32; 3 * GRU]) {
    let n = GRU;
    compute_linear(input, zrh, x);
    compute_linear(recurrent, recur, state);
    for i in 0..2 * n {
        zrh[i] += recur[i];
    }
    sigmoid_all(&mut zrh[..2 * n]);
    for i in 0..n {
        zrh[2 * n + i] += recur[2 * n + i] * zrh[n + i];
    }
    tanh_all(&mut zrh[2 * n..]);
    for i in 0..n {
        let z = zrh[i];
        state[i] = z * state[i] + (1.0 - z) * zrh[2 * n + i];
    }
}

/// compute_rnn(): 65 features in, 32 band gains and a voice probability out.
pub fn compute_rnn(model: &Model, st: &mut RnnState, gains: &mut [f32; NB_GAINS], features: &[f32; CONV1_IN]) -> f32 {
    let mut conv1_out = [0.0f32; CONV1_OUT];
    let mut tmp = [0.0f32; 3 * CONV1_OUT];
    conv1d(&model.conv1, &mut conv1_out, &mut st.conv1, features, &mut tmp);
    conv1d(&model.conv2, &mut st.cat[..CONV2_OUT], &mut st.conv2, &conv1_out, &mut st.tmp);
    let cat_in: [f32; CONV2_OUT] = st.cat[..CONV2_OUT].try_into().unwrap();
    gru(&model.gru[0].0, &model.gru[0].1, &mut st.gru[0], &cat_in, &mut st.zrh, &mut st.recur);
    let g1 = st.gru[0];
    gru(&model.gru[1].0, &model.gru[1].1, &mut st.gru[1], &g1, &mut st.zrh, &mut st.recur);
    let g2 = st.gru[1];
    gru(&model.gru[2].0, &model.gru[2].1, &mut st.gru[2], &g2, &mut st.zrh, &mut st.recur);
    for (k, g) in st.gru.iter().enumerate() {
        st.cat[CONV2_OUT + k * GRU..CONV2_OUT + (k + 1) * GRU].copy_from_slice(g);
    }
    compute_linear(&model.dense_out, gains, &st.cat);
    sigmoid_all(gains);
    let mut vad = [0.0f32; 1];
    compute_linear(&model.vad_dense, &mut vad, &st.cat);
    sigmoid_all(&mut vad);
    vad[0]
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_built_in_model_loads() {
        let m = super::model();
        assert_eq!(m.conv1.weights.len(), 195 * 128);
        assert_eq!(m.gru[2].1.diag.as_ref().unwrap().len(), 1152);
        assert_eq!(m.vad_dense.weights.len(), 1536);
    }
}
