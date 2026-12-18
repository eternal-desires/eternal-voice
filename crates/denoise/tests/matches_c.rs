//! The port must give exactly what Xiph's C library (built with MSVC, /fp:precise, generic C path) gives for
//! the same model. The hashes below came from that build run on the signal made here.

use denoise::{FRAME, FrameDenoiser};

/// 3 s at 48 kHz, made with integers only: noise, a 200 Hz pulse train that turns on and off every
/// 0.5 s, and half a second of pure silence.
fn signal() -> Vec<f32> {
    let mut seed: u32 = 12345;
    let mut y: i32 = 0;
    (0..48_000 * 3)
        .map(|i: i32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = ((seed >> 16) & 0xffff) as i32 - 32768;
            let pulse = if i % 240 == 0 { 8000 } else { 0 };
            y = y * 7 / 8 + pulse;
            let on = (i / 24_000) % 2 == 0;
            let quiet = i / 48_000 == 1 && !on;
            let v = if quiet { 0 } else { noise.div_euclid(32) + if on { y } else { 0 } };
            v as f32 / 32768.0
        })
        .collect()
}

fn fnv1a(bytes: impl Iterator<Item = u8>) -> u64 {
    bytes.fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

#[test]
fn bit_exact_with_the_c_library() {
    let input = signal();
    let mut d = FrameDenoiser::default();
    let (mut out, mut vad) = (Vec::new(), Vec::new());
    for frame in input.chunks_exact(FRAME) {
        let mut o = [0.0f32; FRAME];
        vad.push(d.process(&mut o, frame.try_into().unwrap()));
        out.extend_from_slice(&o);
    }
    let h_out = fnv1a(out.iter().flat_map(|v| v.to_le_bytes()));
    let h_vad = fnv1a(vad.iter().flat_map(|v| v.to_le_bytes()));
    assert_eq!(h_vad, 0x4075_43fb_9a3d_29d8, "voice probabilities differ from the C library");
    assert_eq!(h_out, 0x3a03_e914_187b_eaa5, "audio differs from the C library");
}
