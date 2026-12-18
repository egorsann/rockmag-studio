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
    ui.label("RockMag Studio \u{2014} ARM Curve tab shortcuts:");
    ui.separator();
    for (key, desc) in &[
        ("Ctrl+Shift+Space", "Toggle fullscreen for the acquisition plot under the pointer"),
        ("Ctrl+O", "Open .jr6 / .txt \u{2026}"),
        ("Ctrl+R", "Reload current file"),
        ("Ctrl+E", "Export CSV \u{2026}"),
        ("Q / E", "Previous / next specimen"),
        ("Home or Esc", "Fit the plot to all data"),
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
