use egui::{Color32, CornerRadius, FontId, Margin, Stroke, Visuals};

/// Mapped from the CSS custom-properties in `styles.css`.
#[derive(Clone, Copy)]
pub struct ThemePalette {
    // surfaces
    pub bg: Color32,
    pub panel: Color32,
    pub panel_alt: Color32,
    pub surface: Color32,
    pub border: Color32,
    pub border_strong: Color32,

    // text
    pub text: Color32,
    pub text_muted: Color32,
    pub text_dim: Color32,

    // accent / selection
    pub accent: Color32,
    pub accent_text: Color32,
    pub selection_bg: Color32,
    pub sel_line: Color32,

    // pills (HT / LT / empty / Im / out)
    pub pill_ht_bg: Color32,
    pub pill_ht_fg: Color32,
    pub pill_lt_bg: Color32,
    pub pill_lt_fg: Color32,
    pub pill_empty_bg: Color32,
    pub pill_empty_fg: Color32,
    pub pill_im_bg: Color32,
    pub pill_im_fg: Color32,
    pub pill_out_bg: Color32,
    pub pill_out_fg: Color32,

    // status
    pub warn_bg: Color32,
    pub warn_fg: Color32,
    /// The legacy web TX Studio's `--bad`: a red outline on the ACTIVE out-of-phase component button,
    /// so imaginary data is not read as in-phase by mistake (#b91c1c light / #f87171 dark).
    pub bad: Color32,
    pub ok_bg: Color32,
    pub ok_fg: Color32,

    // curves & plot lines (from styles.css + app.js)
    pub heat_red: Color32,         // --heat  heating / high-T in-phase red
    pub heat_red_oop: Color32,     // out-of-phase HT heating (distinctly darker red)
    pub warm_blue: Color32,        // --warm  warming / low-T in-phase blue
    pub warm_blue_oop: Color32,    // out-of-phase LT warming (distinctly darker blue)
    pub cool_color: Color32,       // --cool  cooling after heating (dashed)
    pub cool_color_oop: Color32,   // out-of-phase cooling (distinctly darker blue)
    pub holder_color: Color32,     // empty-holder background (dotted)
    pub out_inphase_cool: Color32, // cooling on the right (out-of-phase) axis
    pub out_phase_color: Color32,  // --cool  imaginary susceptibility trace
    pub para_purple: Color32,    // --para   paramagnetic hyperbola fit
    pub model_olive: Color32,    // monzogranite mineral model
    pub ref_line: Color32,       // transition reference markers (Po, Mag …)
    pub zero_line: Color32,      // zero-reference / baseline
    pub stripe_bg: Color32,      // alternating row band

    // misc
    pub shadow_extra: Color32,
}

/// Return the palette for `dark = true` or `dark = false`.
pub fn palette(dark: bool) -> ThemePalette {
    if dark {
        ThemePalette {
            bg:            Color32::from_rgb(0x11, 0x13, 0x17),
            panel:         Color32::from_rgb(0x17, 0x1a, 0x1f),
            panel_alt:     Color32::from_rgb(0x1e, 0x22, 0x28),
            surface:       Color32::from_rgb(0x16, 0x18, 0x1d),
            border:        Color32::from_rgb(0x26, 0x2a, 0x31),
            border_strong: Color32::from_rgb(0x33, 0x38, 0x42),

            text:       Color32::from_rgb(0xe6, 0xe8, 0xeb),
            text_muted: Color32::from_rgb(0xa3, 0xaa, 0xb5),
            text_dim:   Color32::from_rgb(0x6f, 0x77, 0x82),

            accent:      Color32::from_rgb(0x6a, 0xa0, 0xff),
            accent_text: Color32::from_rgb(0xff, 0xff, 0xff),
            selection_bg: Color32::from_rgb(0x1d, 0x2c, 0x48),
            sel_line:     Color32::from_rgb(0x36, 0x50, 0x8a),

            pill_ht_bg:    Color32::from_rgb(0x3a, 0x23, 0x16),
            pill_ht_fg:    Color32::from_rgb(0xfb, 0x92, 0x3c),
            pill_lt_bg:    Color32::from_rgb(0x10, 0x29, 0x3a),
            pill_lt_fg:    Color32::from_rgb(0x38, 0xbd, 0xf8),
            pill_empty_bg: Color32::from_rgb(0x3a, 0x31, 0x15),
            pill_empty_fg: Color32::from_rgb(0xf2, 0xc9, 0x4c),
            pill_im_bg:    Color32::from_rgb(0x26, 0x2a, 0x31),
            pill_im_fg:    Color32::from_rgb(0x6f, 0x77, 0x82),
            pill_out_bg:   Color32::TRANSPARENT,
            pill_out_fg:   Color32::from_rgb(0x6f, 0x77, 0x82),

            warn_bg: Color32::from_rgb(0x3a, 0x2c, 0x10),
            warn_fg: Color32::from_rgb(0xfb, 0xbf, 0x24),
            bad: Color32::from_rgb(0xf8, 0x71, 0x71),
            ok_bg:   Color32::from_rgba_unmultiplied(0x4a, 0xde, 0x80, 30),
            ok_fg:   Color32::from_rgb(0x4a, 0xde, 0x80),

            heat_red:          Color32::from_rgb(0xff, 0x5c, 0x61),
            heat_red_oop:      Color32::from_rgb(0xa3, 0x24, 0x29),
            warm_blue:         Color32::from_rgb(0x63, 0x90, 0xff),
            warm_blue_oop:     Color32::from_rgb(0x2a, 0x44, 0x94),
            cool_color:        Color32::from_rgb(0x6d, 0xd3, 0xff),
            cool_color_oop:    Color32::from_rgb(0x1e, 0x6f, 0xa3),
            holder_color:      Color32::from_rgb(0x33, 0x38, 0x42),
            out_inphase_cool:  Color32::from_rgb(0x1e, 0x6f, 0xa3),
            out_phase_color:   Color32::from_rgb(0x5c, 0xc8, 0xff),
            para_purple:       Color32::from_rgb(0xb1, 0x97, 0xfc),
            model_olive:       Color32::from_rgb(0x2d, 0xd4, 0xbf),
            ref_line:          Color32::from_rgb(0xfb, 0x92, 0x3c),
            zero_line:         Color32::from_rgb(0xf1, 0xf3, 0xf5),
            stripe_bg:         Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 7),

            shadow_extra: Color32::from_rgba_unmultiplied(0x00, 0x00, 0x00, 128),
        }
    } else {
        ThemePalette {
            bg:            Color32::from_rgb(0xff, 0xff, 0xff),
            panel:         Color32::from_rgb(0xf7, 0xf8, 0xfa),
            panel_alt:     Color32::from_rgb(0xee, 0xf0, 0xf3),
            surface:       Color32::from_rgb(0xf3, 0xf4, 0xf6),
            border:        Color32::from_rgb(0xe3, 0xe6, 0xea),
            border_strong: Color32::from_rgb(0xd3, 0xd7, 0xdd),

            text:       Color32::from_rgb(0x1c, 0x20, 0x27),
            text_muted: Color32::from_rgb(0x5b, 0x63, 0x70),
            text_dim:   Color32::from_rgb(0x8a, 0x91, 0x9c),

            accent:      Color32::from_rgb(0x2f, 0x6f, 0xde),
            accent_text: Color32::from_rgb(0xff, 0xff, 0xff),
            selection_bg: Color32::from_rgb(0xdd, 0xe8, 0xfb),
            sel_line:     Color32::from_rgb(0xa9, 0xc4, 0xf3),

            pill_ht_bg:    Color32::from_rgb(0xfd, 0xeb, 0xe1),
            pill_ht_fg:    Color32::from_rgb(0x9f, 0x1d, 0x22),
            pill_lt_bg:    Color32::from_rgb(0xe0, 0xf0, 0xfa),
            pill_lt_fg:    Color32::from_rgb(0x03, 0x69, 0xa1),
            pill_empty_bg: Color32::from_rgb(0xfb, 0xf0, 0xcf),
            pill_empty_fg: Color32::from_rgb(0x7c, 0x5a, 0x00),
            pill_im_bg:    Color32::from_rgb(0xee, 0xf0, 0xf3),
            pill_im_fg:    Color32::from_rgb(0x8a, 0x91, 0x9c),
            pill_out_bg:   Color32::TRANSPARENT,
            pill_out_fg:   Color32::from_rgb(0x8a, 0x91, 0x9c),

            warn_bg: Color32::from_rgb(0xff, 0xf4, 0xe0),
            warn_fg: Color32::from_rgb(0xb4, 0x53, 0x09),
            bad: Color32::from_rgb(0xb9, 0x1c, 0x1c),
            ok_bg:   Color32::from_rgba_unmultiplied(0x15, 0x80, 0x3d, 30),
            ok_fg:   Color32::from_rgb(0x15, 0x80, 0x3d),

            heat_red:          Color32::from_rgb(0xe0, 0x3e, 0x44),
            heat_red_oop:      Color32::from_rgb(0x7a, 0x11, 0x16),
            warm_blue:         Color32::from_rgb(0x3b, 0x6e, 0xf0),
            warm_blue_oop:     Color32::from_rgb(0x16, 0x2a, 0x6b),
            cool_color:        Color32::from_rgb(0x3a, 0xa6, 0xf5),
            cool_color_oop:    Color32::from_rgb(0x13, 0x51, 0x85),
            holder_color:      Color32::from_rgb(0xd3, 0xd7, 0xdd),
            out_inphase_cool:  Color32::from_rgb(0x13, 0x51, 0x85),
            out_phase_color:   Color32::from_rgb(0x2b, 0x8c, 0xee),
            para_purple:       Color32::from_rgb(0x7c, 0x3a, 0xed),
            model_olive:       Color32::from_rgb(0x0f, 0x76, 0x6e),
            ref_line:          Color32::from_rgb(0xc2, 0x41, 0x0c),
            zero_line:         Color32::from_rgb(0x1c, 0x20, 0x27),
            stripe_bg:         Color32::from_rgba_unmultiplied(0x10, 0x18, 0x28, 6),

            shadow_extra: Color32::from_rgba_unmultiplied(0x10, 0x18, 0x28, 36),
        }
    }
}

/// Push the full egui visual / style settings onto `ctx` for the chosen theme.
#[cfg(test)]
mod tests {
    use super::palette;

    /// The legacy web TX Studio outlined the active out-of-phase button with `--bad`
    /// (#b91c1c light, #f87171 dark); the port has to carry the same cue.
    #[test]
    fn bad_matches_legacy_web_app() {
        assert_eq!(palette(true).bad.to_array(), [0xf8, 0x71, 0x71, 0xff]);
        assert_eq!(palette(false).bad.to_array(), [0xb9, 0x1c, 0x1c, 0xff]);
    }

    fn rel_lum(c: egui::Color32) -> f32 {
        0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32
    }

    #[test]
    fn oop_colors_are_distinctly_darker_than_ip() {
        for dark in [true, false] {
            let p = palette(dark);
            assert!(
                rel_lum(p.heat_red_oop) < rel_lum(p.heat_red) * 0.65,
                "dark={dark}: OOP heat red must be distinctly darker than IP"
            );
            assert!(
                rel_lum(p.warm_blue_oop) < rel_lum(p.warm_blue) * 0.65,
                "dark={dark}: OOP warm blue must be distinctly darker than IP"
            );
            assert!(
                rel_lum(p.cool_color_oop) < rel_lum(p.cool_color) * 0.65,
                "dark={dark}: OOP cool blue must be distinctly darker than IP"
            );
            for (name, c) in [("heat_red", p.heat_red), ("heat_red_oop", p.heat_red_oop)] {
                assert!(c.r() as i16 > c.b() as i16 + 40, "dark={dark}: {name} must stay red-dominant");
            }
            for (name, c) in [
                ("warm_blue", p.warm_blue),
                ("warm_blue_oop", p.warm_blue_oop),
                ("cool_color", p.cool_color),
                ("cool_color_oop", p.cool_color_oop),
            ] {
                assert!(c.b() as i16 > c.r() as i16 + 40, "dark={dark}: {name} must stay blue-dominant");
            }
        }
    }
}

pub fn apply_egui_theme(ctx: &egui::Context, dark: bool) {
    // Pin the egui theme slot so an OS-theme report from winit can never resolve to a
    // different style slot than the one we write below.
    ctx.set_theme(if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light });
    let p = palette(dark);

    ctx.set_visuals(if dark { Visuals::dark() } else { Visuals::light() });

    // Override the built-in visuals with our exact colours.
    ctx.global_style_mut(|s| {
        let v = &mut s.visuals;

        // --- base palette ---------------------------------------------------
        v.panel_fill              = p.bg;
        v.window_fill             = p.panel;
        v.faint_bg_color          = p.surface;
        v.extreme_bg_color        = p.panel_alt;
        v.code_bg_color           = p.panel_alt;

        // --- selection / hyperlinks ------------------------------------------
        v.selection.bg_fill    = p.selection_bg;
        v.selection.stroke     = Stroke::new(1.0, p.sel_line);
        v.hyperlink_color      = p.accent;
        v.override_text_color  = Some(p.text);

        // --- widgets ---------------------------------------------------------
        v.widgets.noninteractive.weak_bg_fill  = p.surface;
        v.widgets.noninteractive.bg_fill       = p.surface;
        v.widgets.noninteractive.bg_stroke     = Stroke::new(1.0, p.border);
        v.widgets.noninteractive.fg_stroke     = Stroke::new(1.0, p.text_muted);

        v.widgets.inactive.weak_bg_fill        = p.surface;
        v.widgets.inactive.bg_fill             = p.surface;
        v.widgets.inactive.bg_stroke           = Stroke::new(1.0, p.border_strong);
        v.widgets.inactive.fg_stroke           = Stroke::new(1.0, p.text);
        v.widgets.inactive.corner_radius       = CornerRadius::same(6);

        v.widgets.hovered.weak_bg_fill         = p.panel_alt;
        v.widgets.hovered.bg_fill              = p.panel_alt;
        v.widgets.hovered.bg_stroke            = Stroke::new(1.0, p.accent);
        v.widgets.hovered.fg_stroke            = Stroke::new(1.0, p.text);
        v.widgets.hovered.corner_radius        = CornerRadius::same(6);

        v.widgets.active.weak_bg_fill          = p.accent;
        v.widgets.active.bg_fill               = p.accent;
        v.widgets.active.bg_stroke             = Stroke::new(1.0, p.accent);
        v.widgets.active.fg_stroke             = Stroke::new(1.0, p.accent_text);
        v.widgets.active.corner_radius         = CornerRadius::same(6);

        v.widgets.open.weak_bg_fill            = p.accent;
        v.widgets.open.bg_fill                 = p.accent;
        v.widgets.open.fg_stroke               = Stroke::new(1.0, p.accent_text);

        // --- window / popup --------------------------------------------------
        v.window_stroke    = Stroke::new(1.0, p.border);
        v.window_corner_radius = CornerRadius::same(12);
        v.menu_corner_radius   = CornerRadius::same(8);
        v.popup_shadow     = egui::Shadow {
            offset:  [2, 4],
            blur:   16,
            spread:  4,
            color:  Color32::from_rgba_unmultiplied(
                        p.shadow_extra.r(),
                        p.shadow_extra.g(),
                        p.shadow_extra.b(),
                        p.shadow_extra.a(),
                    ),
        };

        // --- spacing ---------------------------------------------------------
        s.spacing.item_spacing = egui::vec2(7.0, 5.0);
        s.spacing.window_margin = Margin::same(16);
        s.spacing.menu_margin   = Margin::same(8);
        s.spacing.button_padding = egui::vec2(9.0, 4.0);
        s.spacing.interact_size = egui::vec2(32.0, 26.0);

        // --- fonts -----------------------------------------------------------
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(13.0));
        s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(13.0));
        s.text_styles.insert(egui::TextStyle::Small, FontId::proportional(11.5));
        s.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(12.5));
    });
}

// ---------------------------------------------------------------------------
// Pill / badge helper
// ---------------------------------------------------------------------------

/// Draw a small rounded "pill" label (like `.pill.ht`, `.pill.lt` etc. in the CSS).
pub fn badge(ui: &mut egui::Ui, label: &str, bg: Color32, fg: Color32) {
    let galley = ui.fonts_mut(|f| {
        f.layout_no_wrap(label.to_owned(), FontId::proportional(10.5), fg)
    });
    let desired = galley.rect.size() + egui::vec2(10.0, 2.0);
    let (rect, _resp) = ui.allocate_exact_size(desired, egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(4), bg);
    let text_pos = rect.center() - galley.rect.size() * 0.5;
    painter.galley(text_pos, galley, fg);
}

/// Variant that returns whether the badge was clicked.
pub fn badge_responsive(
    ui: &mut egui::Ui,
    label: &str,
    bg: Color32,
    fg: Color32,
) -> egui::Response {
    let galley = ui.fonts_mut(|f| {
        f.layout_no_wrap(label.to_owned(), FontId::proportional(10.5), fg)
    });

    let desired = galley.rect.size() + egui::vec2(10.0, 2.0);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(4), bg);

    let text_pos = rect.center() - galley.rect.size() * 0.5;
    painter.galley(text_pos, galley, fg);

    resp
}
