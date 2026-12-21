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

// ── circled-i info icon ────────────────────────────────────────────────────
/// A drawn circled-i for the shortcut menu button instead of the "(i)" text: ring + dot + stem,
/// rasterised with 4x supersampling so edges stay smooth at any scale. Returns widget-point-sized
/// pixels; hidpi simply renders it crisper. Colours follow the theme like the vector icons do.
pub fn info_icon_image(dark: bool) -> egui::ColorImage {
    const N: usize = 20;
    const SS: u32 = 4;
    let fg = if dark { (217u8, 220u8, 225u8) } else { (31u8, 41u8, 55u8) };
    let c = N as f32 / 2.0;
    let ring_out = 8.6f32;
    let ring_in = 6.5f32;
    let dot_y = c - 4.4f32;
    let dot_r = 1.45f32;
    let stem_x0 = c - 0.85f32;
    let stem_x1 = c + 0.85f32;
    let stem_y0 = c - 1.6f32;
    let stem_y1 = c + 5.0f32;
    let inside = |x: f32, y: f32| -> bool {
        let d = ((x - c).powi(2) + (y - c).powi(2)).sqrt();
        if d <= ring_out && d >= ring_in {
            return true;
        }
        if (x - c).powi(2) + (y - dot_y).powi(2) <= dot_r * dot_r {
            return true;
        }
        x >= stem_x0 && x <= stem_x1 && y >= stem_y0 && y <= stem_y1
    };
    let mut pixels = Vec::with_capacity(N * N);
    for py in 0..N {
        for px in 0..N {
            let mut hits = 0u32;
            for sy in 0..SS {
                for sx in 0..SS {
                    let x = px as f32 + (sx as f32 + 0.5) / SS as f32;
                    let y = py as f32 + (sy as f32 + 0.5) / SS as f32;
                    if inside(x, y) {
                        hits += 1;
                    }
                }
            }
            let a = (hits * 255 / (SS * SS)) as u8;
            pixels.push(egui::Color32::from_rgba_unmultiplied(fg.0, fg.1, fg.2, a));
        }
    }
    egui::ColorImage { size: [N, N], source_size: egui::vec2(N as f32, N as f32), pixels }
}

thread_local! {
    static INFO_ICON_TEX: std::cell::RefCell<Option<(bool, egui::TextureHandle)>> =
        const { std::cell::RefCell::new(None) };
    static INFO_RECT: std::cell::RefCell<Option<egui::Rect>> = const { std::cell::RefCell::new(None) };
    static INFO_OPENED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static INFO_STATE: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// The icon texture, cached per theme; regenerated only when the dark/light flag flips.
/// Help-menu rows: the shortcut list that used to live behind a menu-bar circled-i.
pub fn shortcut_rows(ui: &mut egui::Ui) {
    ui.label("RockMag Studio \u{2014} ARM tab shortcuts:");
    ui.separator();
    for (key, desc) in &[
        ("Ctrl+Shift+Space", "Maximize / restore pane under pointer (Aniso & Acquisition)"),
        ("Ctrl+O", "Open \u{2026}"),
        ("Ctrl+B", "Toggle sidebar (Aniso) / Browser page"),
        ("Ctrl+R", "Reload project / file (Aniso)"),
        ("Ctrl+G", "Group view"),
        ("Ctrl+N", "New geological file"),
        ("Ctrl+I", "Convert specimen file(s)"),
        ("Ctrl+C / Ctrl+F", "Copy graphics / Save graphics \u{2026} (Aniso)"),
        ("Ctrl+E", "Export graphics \u{2026} (PNG)"),
        ("Ctrl+A", "Select all visible subspecimens (Aniso)"),
        ("Shift+Ins", "Invert selection (Aniso)"),
        ("Ctrl+Shift+F12", "Clear selection (Aniso)"),
        ("Q / E / \u{2191} / \u{2193}", "Previous / next subspecimen"),
        ("Shift+Q / Shift+E", "Previous / next core (Aniso project) or \u{b1}10 specimens"),
        ("F1 / F2", "Specimen details / Anisotropy table (Aniso)"),
        ("F3 / F4 / W", "In-phase / out-of-phase AMS (Aniso)"),
        ("F5 / F6", "Specimen / Geographic coordinates (Aniso)"),
        ("1 / 2 / 3 (hold + drag)", "Filter drag-select to AARM / AIRM / AMS (Aniso project)"),
        ("Ctrl / Alt / Shift (drag)", "Stereonet drag-select K1 / K2 / K3 only"),
        ("Esc", "Close overlays \u{2192} clear selection \u{2192} reset zooms"),
        ("Ctrl+S", "Save group as \u{2026} (group view)"),
    ] {
        ui.horizontal(|ui| {
            ui.strong(*key);
            ui.label(*desc);
        });
    }
    ui.separator();
    ui.label("Switch tabs: Ctrl+1 AMS, Ctrl+2 ARM, Ctrl+3 TX");
}

pub fn info_icon_texture(ctx: &egui::Context, dark: bool) -> egui::TextureHandle {
    INFO_ICON_TEX.with(|c| {
        let mut c = c.borrow_mut();
        if let Some((d, t)) = &*c {
            if *d == dark {
                return t.clone();
            }
        }
        let tex = ctx.load_texture(
            "rockmag_info_icon",
            info_icon_image(dark),
            egui::TextureOptions::LINEAR,
        );
        *c = Some((dark, tex.clone()));
        tex
    })
}

/// Where the info button landed in the last frame (shell headless tests click it) and how many times
/// a menu opened from it.
pub fn stash_info_rect(r: egui::Rect) {
    INFO_RECT.with(|x| *x.borrow_mut() = Some(r));
}
pub fn last_info_rect() -> Option<egui::Rect> {
    INFO_RECT.with(|x| *x.borrow())
}
pub fn note_info_menu_opened() {
    INFO_OPENED.with(|n| n.set(n.get() + 1));
}
pub fn info_menu_open_count() -> u32 {
    INFO_OPENED.with(|n| n.get())
}
pub fn stash_info_state(hovered: bool, clicked: bool) {
    INFO_STATE.with(|s| s.set((hovered as u8) | ((clicked as u8) << 1)));
}
pub fn info_last_state() -> (bool, bool) {
    let v = INFO_STATE.with(|s| s.get());
    ((v & 1) != 0, (v & 2) != 0)
}
