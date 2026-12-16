//! Embedded application icon decoded from `arm_curve_studio.svg` / procedural vector fallback.

#[allow(dead_code)] // Used by the standalone binary target
pub fn rgba(size: u32) -> Vec<u8> {
    // Draw a crisp 256x256 (or `size`) dark rounded square with an ARM acquisition curve + linear tangent + rollover dot.
    let s = size as usize;
    let mut buf = vec![0u8; s * s * 4];
    let sf = size as f32;

    let set_px = |buf: &mut [u8], x: i32, y: i32, r: u8, g: u8, b: u8, a: u8| {
        if x < 0 || y < 0 || x >= size as i32 || y >= size as i32 {
            return;
        }
        let idx = ((y as usize) * s + (x as usize)) * 4;
        let alpha = a as f32 / 255.0;
        let inv = 1.0 - alpha;
        buf[idx] = (r as f32 * alpha + buf[idx] as f32 * inv) as u8;
        buf[idx + 1] = (g as f32 * alpha + buf[idx + 1] as f32 * inv) as u8;
        buf[idx + 2] = (b as f32 * alpha + buf[idx + 2] as f32 * inv) as u8;
        buf[idx + 3] = buf[idx + 3].max(a);
    };

    // Rounded background #14171c with subtle border #38bdf8
    let rad = sf * 0.18;
    for py in 0..size {
        for px in 0..size {
            let x = px as f32 + 0.5;
            let y = py as f32 + 0.5;
            let cx = x.clamp(rad, sf - rad);
            let cy = y.clamp(rad, sf - rad);
            let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
            if d <= rad {
                let border = d > rad - sf * 0.03;
                if border {
                    set_px(&mut buf, px as i32, py as i32, 56, 189, 248, 220);
                } else {
                    set_px(&mut buf, px as i32, py as i32, 20, 23, 28, 255);
                }
            }
        }
    }

    let draw_disc = |buf: &mut [u8], cx: f32, cy: f32, r: f32, col: [u8; 4]| {
        let min_x = (cx - r - 1.0).floor() as i32;
        let max_x = (cx + r + 1.0).ceil() as i32;
        let min_y = (cy - r - 1.0).floor() as i32;
        let max_y = (cy + r + 1.0).ceil() as i32;
        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let d = ((px as f32 + 0.5 - cx).powi(2) + (py as f32 + 0.5 - cy).powi(2)).sqrt();
                if d <= r {
                    set_px(buf, px, py, col[0], col[1], col[2], col[3]);
                }
            }
        }
    };

    let draw_seg = |buf: &mut [u8], x0: f32, y0: f32, x1: f32, y1: f32, r: f32, col: [u8; 4]| {
        let steps = ((x1 - x0).hypot(y1 - y0) * 2.0).ceil().max(1.0) as i32;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            draw_disc(buf, x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, r, col);
        }
    };

    // Green dashed linear tangent
    draw_seg(&mut buf, sf * 0.16, sf * 0.80, sf * 0.82, sf * 0.22, sf * 0.022, [52, 211, 153, 210]);
    // Cyan acquisition curve rolling over
    let pts = [
        (0.16_f32, 0.80_f32),
        (0.32, 0.66),
        (0.48, 0.52),
        (0.64, 0.42),
        (0.84, 0.36),
    ];
    for w in pts.windows(2) {
        draw_seg(
            &mut buf,
            w[0].0 * sf,
            w[0].1 * sf,
            w[1].0 * sf,
            w[1].1 * sf,
            sf * 0.032,
            [56, 189, 248, 255],
        );
    }
    // Red rollover dot
    draw_disc(&mut buf, sf * 0.48, sf * 0.52, sf * 0.065, [248, 113, 113, 255]);
    buf
}
