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
    ui.label("RockMag Studio \u{2014} TX tab shortcuts:");
    ui.separator();
    for (key, desc) in &[
        ("Ctrl+O", "Open folder"),
        ("Ctrl+F", "Search runs"),
        ("Ctrl+Shift+E", "Export all corrected curves"),
        ("F5", "Rescan current folder"),
        ("W", "Toggle In / Out-of-phase"),
        ("Shift+W", "Show Both components"),
        ("Q / E", "Previous / next run"),
        ("Esc", "Reset zoom or close modal"),
        ("Ctrl+1..4", "Switch between tabs"),
    ] {
        ui.horizontal(|ui| {
            ui.strong(*key);
            ui.label(*desc);
        });
    }
    ui.separator();
                    ui.label("Switch tabs: Ctrl+1 AMS, Ctrl+2 ARM, Ctrl+3 ARM Curve, Ctrl+4 TX");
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

/// The circled-i as a small inline glyph tinted with `color`, for status rows and hints that are not
/// menus; same raster as the menu button so every "i" in the suite looks alike.
pub fn glyph(ui: &mut egui::Ui, dark: bool, color: egui::Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::Vec2::splat(14.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let tex = info_icon_texture(ui.ctx(), dark);
        ui.painter().image(
            tex.id(),
            rect,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0)),
            color,
        );
    }
    resp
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
