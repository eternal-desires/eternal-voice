// Eternal Voice's icon: a lit pad with a short, loud waveform on it.
//
// It's drawn in code, so that the exe, the tray and the window share one source at every size.
// build.rs includes this file too, so it can't depend on anything else in the app.

/// Straight RGBA, top row first.
pub fn render(size: usize, muted: bool) -> Vec<u8> {
    const LIT: [f32; 3] = [255.0, 190.0, 38.0];
    const UNLIT: [f32; 3] = [120.0, 128.0, 136.0];
    const INK: [f32; 3] = [32.0, 35.0, 39.0];
    const RED: [f32; 3] = [229.0, 57.0, 53.0];
    // Centre x, half height, as fractions of the icon.
    const BARS: [(f32, f32); 4] = [(0.235, 0.085), (0.412, 0.205), (0.588, 0.315), (0.765, 0.135)];
    const SAMPLES: usize = 4;

    let pad = if muted { UNLIT } else { LIT };
    let mut out = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let (mut sum, mut alpha) = ([0.0f32; 3], 0.0f32);
            for s in 0..SAMPLES * SAMPLES {
                let at = |p: usize, i: usize| {
                    (p as f32 + (i as f32 + 0.5) / SAMPLES as f32) / size as f32
                };
                let (u, v) = (at(x, s % SAMPLES), at(y, s / SAMPLES));
                let color = if muted && (u - 0.78).hypot(v - 0.78) < 0.22 {
                    Some(RED)
                } else if BARS.iter().any(|&(c, h)| rounded(u - c, v - 0.5, 0.058, h, 0.058)) {
                    Some(INK)
                } else if rounded(u - 0.5, v - 0.5, 0.47, 0.47, 0.2) {
                    Some(pad)
                } else {
                    None
                };
                if let Some(c) = color {
                    alpha += 1.0;
                    for (s, c) in sum.iter_mut().zip(c) {
                        *s += c;
                    }
                }
            }
            let n = alpha.max(1.0);
            out.extend(sum.map(|s| (s / n).round() as u8));
            out.push((alpha * 255.0 / (SAMPLES * SAMPLES) as f32).round() as u8);
        }
    }
    out
}

/// Whether a point lies inside a rounded box centred on the origin.
fn rounded(x: f32, y: f32, half_w: f32, half_h: f32, radius: f32) -> bool {
    let r = radius.min(half_w).min(half_h);
    let dx = (x.abs() - half_w + r).max(0.0);
    let dy = (y.abs() - half_h + r).max(0.0);
    dx * dx + dy * dy <= r * r
}
