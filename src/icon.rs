//! The app icon (red rounded square with a white play triangle), drawn at runtime.

/// Returns `size * size` RGBA pixels.
pub fn rgba(size: u32) -> Vec<u8> {
    const SAMPLES: u32 = 4; // 4x4 supersampling for smooth edges
    let a = (0.39_f32, 0.28_f32);
    let b = (0.39_f32, 0.72_f32);
    let c = (0.74_f32, 0.50_f32);

    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (mut red, mut green, mut blue, mut covered) = (0u32, 0u32, 0u32, 0u32);
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let u = (x as f32 + (sx as f32 + 0.5) / SAMPLES as f32) / size as f32;
                    let v = (y as f32 + (sy as f32 + 0.5) / SAMPLES as f32) / size as f32;
                    if !in_rounded_square(u, v) {
                        continue;
                    }
                    covered += 1;
                    if in_triangle((u, v), a, b, c) {
                        red += 255;
                        green += 255;
                        blue += 255;
                    } else {
                        red += 235;
                        green += 69;
                        blue += 82;
                    }
                }
            }
            if covered == 0 {
                pixels.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                let alpha = 255 * covered / (SAMPLES * SAMPLES);
                pixels.extend_from_slice(&[
                    (red / covered) as u8,
                    (green / covered) as u8,
                    (blue / covered) as u8,
                    alpha as u8,
                ]);
            }
        }
    }
    pixels
}

fn in_rounded_square(x: f32, y: f32) -> bool {
    let (low, high, radius) = (0.04_f32, 0.96_f32, 0.22_f32);
    if x < low || x > high || y < low || y > high {
        return false;
    }
    let cx = x.clamp(low + radius, high - radius);
    let cy = y.clamp(low + radius, high - radius);
    (x - cx).powi(2) + (y - cy).powi(2) <= radius * radius
}

fn in_triangle(p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    fn side(p: (f32, f32), q: (f32, f32), r: (f32, f32)) -> f32 {
        (p.0 - r.0) * (q.1 - r.1) - (q.0 - r.0) * (p.1 - r.1)
    }
    let (d1, d2, d3) = (side(p, a, b), side(p, b, c), side(p, c, a));
    let has_negative = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_positive = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_negative && has_positive)
}
