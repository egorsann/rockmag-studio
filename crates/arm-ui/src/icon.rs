//! The application icon, drawn in code: a stereonet with a demagnetization path decaying to the origin.

fn blend(px: &mut [u8], c: [u8; 3], a: f32) {
    let a = a.clamp(0.0, 1.0);
    for k in 0..3 {
        px[k] = (px[k] as f32 * (1.0 - a) + c[k] as f32 * a) as u8;
    }
    px[3] = (px[3] as f32 + (255.0 - px[3] as f32) * a) as u8;
}

fn seg_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
}

pub fn rgba(n: u32) -> Vec<u8> {
    let s = n as f32;
    let mut out = vec![0u8; (n * n * 4) as usize];
    // path of the remanence (unit square coordinates)
    let path = [(0.30, 0.28), (0.44, 0.36), (0.52, 0.47), (0.58, 0.57), (0.62, 0.66), (0.64, 0.73)];
    for y in 0..n {
        for x in 0..n {
            let i = ((y * n + x) * 4) as usize;
            let (u, v) = ((x as f32 + 0.5) / s, (y as f32 + 0.5) / s);
            let px = &mut out[i..i + 4];
            // rounded square background
            let r = 0.18;
            let qx = (u - 0.5).abs() - (0.5 - r);
            let qy = (v - 0.5).abs() - (0.5 - r);
            let d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
            let aa = 1.5 / s;
            blend(px, [0x1b, 0x22, 0x30], 0.5 - d / aa);
            if d > 0.0 {
                continue;
            }
            let rc = ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt();
            // net
            blend(px, [0x26, 0x30, 0x42], (0.40 - rc) / aa);
            blend(px, [0xd9, 0xdc, 0xe1], 1.0 - ((rc - 0.40).abs() - 0.012) / aa);
            if rc < 0.40 {
                let cross = (u - 0.5).abs().min((v - 0.5).abs());
                blend(px, [0x5a, 0x66, 0x7a], 1.0 - (cross - 0.004) / aa);
            }
            // path
            let mut dm = f32::MAX;
            for w in path.windows(2) {
                dm = dm.min(seg_dist((u, v), w[0], w[1]));
            }
            blend(px, [0x6a, 0xa0, 0xff], 1.0 - (dm - 0.016) / aa);
            for (k, p) in path.iter().enumerate() {
                let dp = ((u - p.0).powi(2) + (v - p.1).powi(2)).sqrt();
                let c = if k == 0 { [0xff, 0xff, 0xff] } else { [0xe0, 0x40, 0x40] };
                blend(px, c, 1.0 - (dp - 0.034) / aa);
            }
        }
    }
    out
}

/// A Windows .ico with PNG images of the given sizes.
pub fn ico_bytes(sizes: &[u32]) -> Vec<u8> {
    let pngs: Vec<Vec<u8>> = sizes
        .iter()
        .map(|&n| {
            let mut buf = vec![];
            let enc = image::codecs::png::PngEncoder::new(&mut buf);
            use image::ImageEncoder;
            enc.write_image(&rgba(n), n, n, image::ExtendedColorType::Rgba8).expect("png");
            buf
        })
        .collect();
    let mut out = vec![0u8, 0, 1, 0];
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut off = 6 + 16 * sizes.len() as u32;
    for (k, &n) in sizes.iter().enumerate() {
        let b = if n >= 256 { 0 } else { n as u8 };
        out.extend_from_slice(&[b, b, 0, 0, 1, 0, 32, 0]);
        out.extend_from_slice(&(pngs[k].len() as u32).to_le_bytes());
        out.extend_from_slice(&off.to_le_bytes());
        off += pngs[k].len() as u32;
    }
    for p in pngs {
        out.extend(p);
    }
    out
}
