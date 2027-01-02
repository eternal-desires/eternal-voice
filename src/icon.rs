// Eternal Voice's icon: a lit pad with a short, loud waveform on it.
//
// It's drawn in code, so that the exe, the tray and the window share one source at every size.
// build.rs includes this file too, so it can't depend on anything else in the app.

/// A look the user can pick for the icon: its name, the pad, the bars, and an edge for dark pads
/// that would otherwise vanish on a dark taskbar. The first one is the original.
pub struct Style {
    // build.rs shares this file and has no use for names.
    #[allow(dead_code)]
    pub name: &'static str,
    pad: [f32; 3],
    bars: [f32; 3],
    edge: Option<[f32; 3]>,
}

const INK: [f32; 3] = [32.0, 35.0, 39.0];

const fn style(name: &'static str, pad: [f32; 3], bars: [f32; 3], edge: Option<[f32; 3]>) -> Style {
    Style { name, pad, bars, edge }
}

pub const STYLES: [Style; 11] = [
    style("Amber", [255.0, 190.0, 38.0], INK, None),
    style("Coral", [255.0, 115.0, 97.0], INK, None),
    style("Lime", [180.0, 220.0, 76.0], INK, None),
    style("Teal", [69.0, 211.0, 180.0], INK, None),
    style("Sky", [98.0, 189.0, 248.0], INK, None),
    style("Violet", [176.0, 155.0, 255.0], INK, None),
    style("Pink", [255.0, 143.0, 196.0], INK, None),
    style("Cyan", [30.0, 224.0, 236.0], INK, None),
    style("Snow", [236.0, 240.0, 243.0], INK, None),
    style("Midnight", [6.0, 6.0, 7.0], [245.0, 246.0, 247.0], Some([88.0, 92.0, 98.0])),
    style("Ember", [32.0, 35.0, 39.0], [255.0, 190.0, 38.0], Some([255.0, 190.0, 38.0])),
];

/// Centre x and half height of each bar, as fractions of the icon.
const BARS: [(f32, f32); 4] = [(0.235, 0.085), (0.412, 0.205), (0.588, 0.315), (0.765, 0.135)];

/// The exe carries every style as an icon of its own. This is the number of the first one. Only
/// Windows has icons inside of programs.
#[allow(dead_code)]
pub const RESOURCE: usize = 101;

/// The original icon. Straight RGBA, top row first.
#[allow(dead_code)]
pub fn render(size: usize, muted: bool) -> Vec<u8> {
    render_style(size, muted, 0)
}

/// One of the `STYLES`, by number. Muted, every style turns grey with a red dot.
pub fn render_style(size: usize, muted: bool, style: usize) -> Vec<u8> {
    const UNLIT: [f32; 3] = [120.0, 128.0, 136.0];
    const RED: [f32; 3] = [229.0, 57.0, 53.0];
    let look = &STYLES[style % STYLES.len()];
    const SAMPLES: usize = 4;

    let (pad, bars, edge) = if muted { (UNLIT, INK, None) } else { (look.pad, look.bars, look.edge) };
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
                    Some(bars)
                } else if rounded(u - 0.5, v - 0.5, 0.47, 0.47, 0.2) {
                    // A thin edge just inside the outline, for pads as dark as the taskbar.
                    match edge {
                        Some(e) if !rounded(u - 0.5, v - 0.5, 0.43, 0.43, 0.165) => Some(e),
                        _ => Some(pad),
                    }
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

/// One of the `STYLES` as a drawing, which Linux desktops can show at any size.
#[allow(dead_code)]
pub fn svg(style: usize) -> String {
    use std::fmt::Write;
    let look = &STYLES[style % STYLES.len()];
    let color = |c: [f32; 3]| format!("#{:02x}{:02x}{:02x}", c[0] as u8, c[1] as u8, c[2] as u8);
    let mut out = String::from("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1000 1000\">\n");
    // All of it in thousandths of the icon.
    let mut rect = |x: f32, y: f32, half: (f32, f32), radius: f32, fill: [f32; 3]| {
        let [x, y, w, h] = [x - half.0, y - half.1, half.0 * 2.0, half.1 * 2.0].map(|v| (v * 1000.0).round());
        let (r, fill) = ((radius * 1000.0).round(), color(fill));
        let _ = writeln!(out, "  <rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" rx=\"{r}\" fill=\"{fill}\"/>");
    };
    rect(0.5, 0.5, (0.47, 0.47), 0.2, look.edge.unwrap_or(look.pad));
    if look.edge.is_some() {
        rect(0.5, 0.5, (0.43, 0.43), 0.165, look.pad);
    }
    for (x, half) in BARS {
        rect(x, 0.5, (0.058, half), 0.058, look.bars);
    }
    out + "</svg>\n"
}

/// Whether a point lies inside a rounded box centred on the origin.
fn rounded(x: f32, y: f32, half_w: f32, half_h: f32, radius: f32) -> bool {
    let r = radius.min(half_w).min(half_h);
    let dx = (x.abs() - half_w + r).max(0.0);
    let dy = (y.abs() - half_h + r).max(0.0);
    dx * dx + dy * dy <= r * r
}
