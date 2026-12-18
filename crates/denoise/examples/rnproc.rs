//! rnproc <in.f32> <out.f32> [vad.f32] [--stream] [--strength N] [--gate DB]
//! Raw mono 48 kHz f32 files. Default: frame by frame like the C library. --stream: the streaming wrapper.
use denoise::{FrameDenoiser, NoiseGate, NoiseSuppressor, FRAME};
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut files = Vec::new();
    let (mut stream, mut strength, mut gate, mut hold) = (false, 100.0f32, None::<f32>, 0.0f32);
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--stream" => stream = true,
            "--strength" => { i += 1; strength = args[i].parse().unwrap(); }
            "--gate" => { i += 1; gate = Some(args[i].parse().unwrap()); }
            "--hold" => { i += 1; hold = args[i].parse().unwrap(); }
            f => files.push(f.to_string()),
        }
        i += 1;
    }
    let raw = std::fs::read(&files[0]).unwrap();
    let input: Vec<f32> = raw.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
    let mut vads = Vec::new();
    NoiseSuppressor::preload();
    let t = Instant::now();
    let out: Vec<f32> = if stream {
        let mut ns = NoiseSuppressor::new();
        ns.set_strength(strength);
        let mut g = gate.map(|db| { let mut g = NoiseGate::new(48_000); g.set_threshold_db(db); g.set_hold_ms(hold); g });
        let mut buf = input.clone();
        for chunk in buf.chunks_mut(441) {
            ns.process(chunk);
            if let Some(g) = g.as_mut() { g.process(chunk); }
        }
        buf
    } else {
        let mut d = FrameDenoiser::default();
        let mut out = Vec::with_capacity(input.len());
        for frame in input.chunks_exact(FRAME) {
            let mut o = [0.0f32; FRAME];
            vads.push(d.process(&mut o, frame.try_into().unwrap()));
            out.extend_from_slice(&o);
        }
        out
    };
    let el = t.elapsed();
    eprintln!("{} samples ({:.1} s of audio) in {:.3} s", input.len(), input.len() as f64 / 48000.0, el.as_secs_f64());
    let bytes: Vec<u8> = out.iter().flat_map(|v| v.to_le_bytes()).collect();
    std::fs::write(&files[1], bytes).unwrap();
    if let Some(v) = files.get(2) {
        let bytes: Vec<u8> = vads.iter().flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(v, bytes).unwrap();
    }
}
