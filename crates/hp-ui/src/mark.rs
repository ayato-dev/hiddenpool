//! The temporary mark of HiddenPool, until a designer draws the real one (07, open question 5):
//! a rounded square with two waves, computed because the tray wants plain pixels.

/// How finely a pixel is sampled on each axis for smooth edges.
const SAMPLES: u32 = 4;

const WAVE: [u8; 3] = [0xF6, 0xFB, 0xFA];

/// The picture of the tray icon as RGBA rows, `size`×`size` pixels. `on_dark` picks the
/// colours for a dark taskbar.
#[must_use]
pub fn tray_icon(size: u32, on_dark: bool) -> Vec<u8> {
    let square = if on_dark {
        [0x4F, 0xA8, 0x9A]
    } else {
        [0x21, 0x75, 0x6A]
    };
    let step = 1.0 / f64::from(size * SAMPLES);
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (mut inside, mut on_wave) = (0u32, 0u32);
            for sample in 0..SAMPLES * SAMPLES {
                let u = (f64::from(x * SAMPLES + sample % SAMPLES) + 0.5) * step;
                let v = (f64::from(y * SAMPLES + sample / SAMPLES) + 0.5) * step;
                if in_square(u, v) {
                    inside += 1;
                    on_wave += u32::from(in_wave(u, v));
                }
            }
            for (base, wave) in square.into_iter().zip(WAVE) {
                pixels.push(mix(base, wave, on_wave, inside));
            }
            pixels.push(mix(0, 255, inside, SAMPLES * SAMPLES));
        }
    }
    pixels
}

/// `from` moved towards `to` by `part` of `whole`.
fn mix(from: u8, to: u8, part: u32, whole: u32) -> u8 {
    let whole = whole.max(1);
    let sum = u32::from(from) * (whole - part.min(whole)) + u32::from(to) * part;
    u8::try_from(sum / whole).unwrap_or(u8::MAX)
}

/// A square with corners rounded by a quarter of its side, in unit coordinates.
fn in_square(u: f64, v: f64) -> bool {
    const RADIUS: f64 = 0.25;
    let corner = |t: f64| (RADIUS - t.min(1.0 - t)).max(0.0);
    corner(u).hypot(corner(v)) <= RADIUS
}

/// Two waves across the middle.
fn in_wave(u: f64, v: f64) -> bool {
    const HALF_WIDTH: f64 = 0.055;
    let crest = 0.07 * (u * std::f64::consts::TAU).sin();
    (0.2..=0.8).contains(&u)
        && [0.38, 0.62]
            .iter()
            .any(|middle| (v - middle - crest).abs() <= HALF_WIDTH)
}
