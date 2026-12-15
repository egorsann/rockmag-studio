//! Application icon for RockMag Studio: stereonet ring with a thermomagnetic / ARM curve motif.

fn blend(px: &mut [u8], c: [u8; 3], a: f32) {
    let a = a.clamp(0.0, 1.0);
    for k in 0..3 {
        px[k] = (px[k] as f32 * (1.0 - a) + c[k] as f32 * a) as u8;
    }
    px[3] = (px[3] as f32 + (255.0 - px[3] as f32) * a) as u8;
}

fn seg_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = (dx * dx + dy * dy).max(1e-12);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0);
    ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
}

pub fn rgba(n: u32) -> Vec<u8> {
    let s = n as f32;
    let mut out = vec![0u8; (n * n * 4) as usize];
    let curve_ht = [(0.19, 0.72), (0.35, 0.65), (0.50, 0.50), (0.62, 0.34), (0.72, 0.56), (0.81, 0.72)];
    let curve_arm = [(0.20, 0.74), (0.38, 0.54), (0.55, 0.39), (0.78, 0.28)];
    for y in 0..n {
        for x in 0..n {
            let i = ((y * n + x) * 4) as usize;
            let (u, v) = ((x as f32 + 0.5) / s, (y as f32 + 0.5) / s);
            let px = &mut out[i..i + 4];
            let r = 0.18;
            let qx = (u - 0.5).abs() - (0.5 - r);
            let qy = (v - 0.5).abs() - (0.5 - r);
            let d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
            let aa = 1.5 / s;
            blend(px, [0x14, 0x17, 0x1c], 0.5 - d / aa);
            if d > 0.0 {
                continue;
            }
            let rc = ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt();
            // Subtle stereonet circle + crosshairs
            blend(px, [0x1f, 0x29, 0x37], (0.41 - rc) / aa);
            blend(px, [0x64, 0x74, 0x8b], 1.0 - ((rc - 0.41).abs() - 0.010) / aa);
            if rc < 0.41 {
                let cross = (u - 0.5).abs().min((v - 0.5).abs());
                blend(px, [0x33, 0x41, 0x55], 1.0 - (cross - 0.004) / aa);
            }
            // Cyan acquisition curve
            let mut d_arm = f32::MAX;
            for w in curve_arm.windows(2) {
                d_arm = d_arm.min(seg_dist((u, v), w[0], w[1]));
            }
            blend(px, [0x38, 0xbd, 0xf8], 1.0 - (d_arm - 0.016) / aa);
            // Amber TX heating/Curie drop curve
            let mut d_ht = f32::MAX;
            for w in curve_ht.windows(2) {
                d_ht = d_ht.min(seg_dist((u, v), w[0], w[1]));
            }
            blend(px, [0xf5, 0x9e, 0x0b], 1.0 - (d_ht - 0.016) / aa);
            // AMS K1 red square / K3 blue circle accent
            let dk1 = (u - 0.34).abs().max((v - 0.34).abs());
            blend(px, [0xef, 0x44, 0x44], 1.0 - (dk1 - 0.028) / aa);
            let dk3 = ((u - 0.68).powi(2) + (v - 0.68).powi(2)).sqrt();
            blend(px, [0x3b, 0x82, 0xf6], 1.0 - (dk3 - 0.032) / aa);
        }
    }
    out
}

pub fn ico_bytes(sizes: &[u32]) -> Vec<u8> {
    let pngs: Vec<Vec<u8>> = sizes
        .iter()
        .map(|&n| {
            let mut buf = vec![];
            let enc = image::codecs::png::PngEncoder::new(&mut buf);
            use image::ImageEncoder;
            enc.write_image(&rgba(n), n, n, image::ExtendedColorType::Rgba8)
                .expect("png");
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
