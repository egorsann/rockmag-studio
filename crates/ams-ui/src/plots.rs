//! The four plots of the main window, drawn directly with egui's painter.

use crate::util::SafeClamp;
use ams_core::alteration::{K1Class, SwirZone, F_CRITICAL, SUB_F_CRITICAL};
use ams_core::density::project;
use ams_core::params::{N_PARAMS, PARAM_LABELS, PHASE_ANGLE};
use egui::{Align2, Color32, FontId, Key, Modifiers, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2};

#[derive(Clone, Debug)]
pub struct Pt {
    pub idx: usize,
    pub name: String,
    pub di: [(f64, f64); 3],
    /// Every plottable parameter (see `ams_core::params`), `NaN` where undefined.
    pub vals: [f64; N_PARAMS],
    /// Standard deviations of K1..K3 (for confidence intervals).
    pub sds: [f64; 3],
    pub selected: bool,
    /// Colour from colour-coding, when enabled.
    pub color: Option<Color32>,
}

#[derive(Default)]
pub struct PlotOut {
    pub click: Option<usize>,
    pub hover: Option<String>,
    /// Specimen indices inside a rubber band that was just released.
    pub band: Option<Vec<usize>>,
    /// Ctrl + click on something that stands for these specimens (a cube of the core viewer): switch them in or out of
    /// the selection.
    pub toggle: Option<Vec<usize>>,
}

/// A click on the marker of specimen `idx`: it selects just that specimen; with Ctrl (Cmd on a Mac) it joins the
/// selection, or leaves it when it is in, like a cube of the core viewer.
pub(crate) fn pick(ui: &Ui, out: &mut PlotOut, idx: usize) {
    if ui.input(|i| i.modifiers.ctrl || i.modifiers.command) {
        out.toggle = Some(vec![idx]);
    } else {
        out.click = Some(idx);
    }
}

/// Marker types a selection may touch: no modifier = all shown types; Ctrl = K1, Alt = K2, Shift = K3
/// (combinations select the union).
pub fn axis_mask(m: Modifiers) -> [bool; 3] {
    let (a, b, c) = (m.ctrl || m.command, m.alt, m.shift);
    if !(a || b || c) {
        [true; 3]
    } else {
        [a, b, c]
    }
}

/// Rubber-band state for a left- or right-button drag on `resp`: (rect while dragging, rect when released).
/// Middle-button drag is reserved for panning and never starts, draws, or finishes a selection band.
pub fn band(ui: &mut Ui, resp: &Response, key: &str) -> (Option<Rect>, Option<Rect>) {
    let id = resp.id.with(key);
    if resp.drag_started_by(egui::PointerButton::Middle)
        || resp.dragged_by(egui::PointerButton::Middle)
        || (resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.middle_down()))
    {
        ui.memory_mut(|m| m.data.remove::<Pos2>(id));
        return (None, None);
    }
    let sel_started = resp.drag_started_by(egui::PointerButton::Primary)
        || resp.drag_started_by(egui::PointerButton::Secondary);
    let sel_dragged = resp.dragged_by(egui::PointerButton::Primary)
        || resp.dragged_by(egui::PointerButton::Secondary);
    let sel_stopped = resp.drag_stopped_by(egui::PointerButton::Primary)
        || resp.drag_stopped_by(egui::PointerButton::Secondary);
    if sel_started {
        // where the button went down (the pointer has already moved on by the time a drag is detected)
        if let Some(p) = ui.input(|i| i.pointer.press_origin()).or_else(|| resp.interact_pointer_pos()) {
            ui.memory_mut(|m| m.data.insert_temp(id, p));
        }
    }
    let start: Option<Pos2> = ui.memory(|m| m.data.get_temp(id));
    let cur = resp.interact_pointer_pos().or_else(|| ui.input(|i| i.pointer.latest_pos()));
    let rect = |a: Pos2, b: Pos2| Rect::from_two_pos(a, b);
    let live = if sel_dragged { start.zip(cur).map(|(a, b)| rect(a, b)) } else { None };
    let done = if sel_stopped {
        let r = start.zip(cur).map(|(a, b)| rect(a, b)).filter(|r| r.width() > 3.0 || r.height() > 3.0);
        ui.memory_mut(|m| m.data.remove::<Pos2>(id));
        r
    } else {
        None
    };
    (live, done)
}

pub fn paint_band(ui: &Ui, clip: Rect, r: Rect, th: &Theme) {
    let pa = ui.painter_at(clip);
    pa.rect_filled(r, 0.0, th.accent.gamma_multiply(0.18));
    pa.rect_stroke(r, 0.0, Stroke::new(1.2, th.accent), egui::StrokeKind::Inside);
}

/// Whether a logarithmic axis means something for a parameter: not for directions (declination, inclination, lineation
/// plunge, foliation dip and dip direction), which are angles and can be 0 or negative, nor for the shape parameters T
/// and U, which run from -1 to 1.
pub fn log_makes_sense(param: usize) -> bool {
    !matches!(param, 5 | 6 | 12..=17 | 31..=33 | 35 | 36 | 37)
}

/// One plot axis: which parameter, optional fixed range, linear or log10.
#[derive(Clone, Debug)]
pub struct AxisCfg {
    pub param: usize,
    pub auto: bool,
    pub min: f64,
    pub max: f64,
    pub log: bool,
}

impl AxisCfg {
    pub fn new(param: usize) -> AxisCfg {
        AxisCfg { param, auto: true, min: 0.0, max: 1.0, log: false }
    }
    pub fn label(&self) -> &'static str {
        PARAM_LABELS[self.param.min(N_PARAMS - 1)]
    }

    /// The axis as it is drawn: a log setting left over from another parameter is ignored where log means nothing.
    pub fn sane(&self) -> AxisCfg {
        AxisCfg { log: self.log && log_makes_sense(self.param), ..self.clone() }
    }
}

/// Colour-coding of the markers by a parameter.
#[derive(Clone, Debug)]
pub struct ColorCfg {
    pub on: bool,
    pub param: usize,
    pub auto: bool,
    pub min: f64,
    pub max: f64,
    pub log: bool,
    /// 0 rainbow, 1 shades, 2 grayscales
    pub palette: u8,
    /// Colour by the data classes of the file instead of a parameter.
    pub by_class: bool,
    /// The parameter list also holds the hyperspectral parameters of the AMS dashboard code (a tick), and the one chosen
    /// (its key and its label, empty = a parameter of the list above is used).
    pub hy: bool,
    pub hy_key: String,
    pub hy_label: String,
}

impl Default for ColorCfg {
    fn default() -> Self {
        ColorCfg { on: false, param: 0, auto: true, min: 0.0, max: 1.0, log: false, palette: 0, by_class: false, hy: false, hy_key: String::new(), hy_label: String::new() }
    }
}

impl ColorCfg {
    /// The colour-coding as it is applied: a log setting left over from another parameter is ignored where log means nothing.
    pub fn sane(&self) -> ColorCfg {
        ColorCfg { log: self.log && (self.hyper_on() || log_makes_sense(self.param)), ..self.clone() }
    }

    /// The colour comes from a hyperspectral parameter.
    pub fn hyper_on(&self) -> bool {
        self.on && !self.by_class && self.hy && !self.hy_key.is_empty()
    }

    /// What the colour bar calls the quantity.
    pub fn label(&self) -> String {
        if self.hyper_on() && !self.hy_label.is_empty() { self.hy_label.clone() } else { PARAM_LABELS[self.param.min(N_PARAMS - 1)].to_string() }
    }

    /// (low, high) of the colour scale for the given values (log10 applied when `log`).
    pub fn range(&self, vals: impl Iterator<Item = f64>) -> (f64, f64) {
        let f = |v: f64| if self.log { if v > 0.0 { v.log10() } else { f64::NAN } } else { v };
        if !self.auto {
            let (a, b) = (f(self.min), f(self.max));
            if a.is_finite() && b.is_finite() && b > a {
                return (a, b);
            }
        }
        // an angle to the background mean has a natural scale (the dashboard's 0-90 degrees)
        if !self.hyper_on() && ams_core::params::is_deviation(self.param) {
            return (0.0, 90.0);
        }
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for v in vals.map(f).filter(|v| v.is_finite()) {
            lo = lo.min(v);
            hi = hi.max(v);
        }
        if lo.is_finite() { (lo, hi) } else { (0.0, 1.0) }
    }

    /// Colour for a value inside `range` (or `None` when the value is undefined).
    pub fn color(&self, v: f64, range: (f64, f64)) -> Option<Color32> {
        let x = if self.log { if v > 0.0 { v.log10() } else { return None } } else { v };
        if !x.is_finite() {
            return None;
        }
        let t = if range.1 > range.0 { ((x - range.0) / (range.1 - range.0)).clamp(0.0, 1.0) } else { 0.5 };
        Some(palette_color(self.palette, t))
    }
}

pub fn palette_color(palette: u8, t: f64) -> Color32 {
    match palette {
        0 => rainbow(t),
        1 => shades(t),
        _ => gray(t),
    }
}

/// Horizontal colour scale with the end values and the parameter name.
pub fn color_bar(ui: &Ui, rect: Rect, cfg: &ColorCfg, range: (f64, f64), th: &Theme) {
    let pa = ui.painter_at(rect.expand(2.0));
    let bar = Rect::from_min_max(Pos2::new(rect.min.x + 56.0, rect.min.y + 3.0), Pos2::new(rect.max.x - 56.0, rect.min.y + 13.0));
    let n = 120;
    for s in 0..n {
        let (x0, x1) = (bar.min.x + bar.width() * s as f32 / n as f32, bar.min.x + bar.width() * (s + 1) as f32 / n as f32 + 0.6);
        pa.rect_filled(Rect::from_min_max(Pos2::new(x0, bar.min.y), Pos2::new(x1, bar.max.y)), 0.0, palette_color(cfg.palette, s as f64 / (n - 1) as f64));
    }
    pa.rect_stroke(bar, 0.0, Stroke::new(1.0, th.line()), egui::StrokeKind::Outside);
    let f = FontId::proportional(10.5);
    let txt = |v: f64| {
        let v = if cfg.log { 10f64.powf(v) } else { v };
        if v != 0.0 && (v.abs() < 0.01 || v.abs() >= 10000.0) { format!("{v:.2E}") } else { format!("{v:.3}").trim_end_matches('0').trim_end_matches('.').to_string() }
    };
    pa.text(Pos2::new(bar.min.x - 5.0, bar.center().y), Align2::RIGHT_CENTER, txt(range.0), f.clone(), th.ink());
    pa.text(Pos2::new(bar.max.x + 5.0, bar.center().y), Align2::LEFT_CENTER, txt(range.1), f.clone(), th.ink());
    let name = format!("{}{}", cfg.label(), if cfg.log { " (log)" } else { "" });
    pa.text(Pos2::new(bar.center().x, bar.max.y + 2.0), Align2::CENTER_TOP, name, f, th.faint());
}

pub struct Theme {
    pub dark: bool,
    pub k_colors: [Color32; 3],
    pub accent: Color32,
}

impl Theme {
    pub fn ink(&self) -> Color32 {
        if self.dark { Color32::from_rgb(230, 232, 235) } else { Color32::from_gray(30) }
    }
    pub fn faint(&self) -> Color32 {
        if self.dark { Color32::from_rgb(111, 119, 130) } else { Color32::from_gray(190) }
    }
    pub fn canvas(&self) -> Color32 {
        if self.dark { Color32::from_rgb(17, 19, 23) } else { Color32::WHITE }
    }
}

impl Theme {
    /// Axis frames, ticks and the net circle: softer than the text on the dark background.
    pub fn line(&self) -> Color32 {
        if self.dark { Color32::from_rgb(138, 146, 158) } else { Color32::from_gray(30) }
    }
    /// Thin outline around markers.
    pub fn edge(&self) -> Color32 {
        Color32::from_rgb(10, 10, 12)
    }
    /// Colour-coded markers are a little softer on the dark background.
    pub fn soft(&self, c: Color32) -> Color32 {
        if !self.dark {
            return c;
        }
        let lum = 0.3 * c.r() as f32 + 0.59 * c.g() as f32 + 0.11 * c.b() as f32;
        let m = |x: u8| ((x as f32 * 0.78 + lum * 0.22) * 0.93 + 14.0).min(255.0) as u8;
        Color32::from_rgb(m(c.r()), m(c.g()), m(c.b()))
    }
}

pub fn rainbow(t: f64) -> Color32 {
    let h = (1.0 - t.clamp(0.0, 1.0)) * 0.72; // red (high) .. blue (low)
    let (r, g, b) = hsv(h, 0.85, 0.92);
    Color32::from_rgb(r, g, b)
}
pub fn shades(t: f64) -> Color32 {
    let t = t.clamp(0.0, 1.0) as f32;
    Color32::from_rgb((200.0 - 170.0 * t) as u8, (215.0 - 150.0 * t) as u8, (250.0 - 90.0 * t) as u8)
}
pub fn gray(t: f64) -> Color32 {
    let v = (230.0 - 200.0 * t.clamp(0.0, 1.0)) as u8;
    Color32::from_gray(v)
}

fn hsv(h: f64, s: f64, v: f64) -> (u8, u8, u8) {
    let i = (h * 6.0).floor();
    let f = h * 6.0 - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - f * s), v * (1.0 - (1.0 - f) * s));
    let (r, g, b) = match (i as i64).rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    ((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
}

pub fn nice_ticks(lo: f64, hi: f64, target: usize) -> (Vec<f64>, usize) {
    let span = (hi - lo).abs().max(1e-12);
    let raw = span / target.max(1) as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let norm = raw / mag;
    let step = mag * if norm < 1.5 { 1.0 } else if norm < 3.5 { 2.0 } else if norm < 7.5 { 5.0 } else { 10.0 };
    let mut v = vec![];
    let mut x = (lo / step).ceil() * step;
    while x <= hi + step * 1e-9 {
        v.push(if x.abs() < step * 1e-9 { 0.0 } else { x });
        x += step;
    }
    let dec = (-step.log10().floor()).max(0.0) as usize;
    (v, dec)
}

/// Axis range with a little padding, never degenerate.
pub fn range_of(vals: impl Iterator<Item = f64>, pad: f64) -> (f64, f64) {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in vals.filter(|v| v.is_finite()) {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    if !lo.is_finite() {
        return (0.0, 1.0);
    }
    if (hi - lo).abs() < 1e-12 {
        return (lo - 0.5, hi + 0.5);
    }
    let d = (hi - lo) * pad;
    (lo - d, hi + d)
}

/// The plot rectangle `draw_axes` leaves inside `outer`.
pub fn plot_rect(outer: Rect, ylog: bool) -> Rect {
    Rect::from_min_max(Pos2::new(outer.min.x + if ylog { 62.0 } else { 54.0 }, outer.min.y + 12.0), Pos2::new(outer.max.x - 16.0, outer.max.y - 46.0))
}

/// Zoom and pan of an x-y plot: the visible part of the full range as fractions (x from the left, y from the bottom).
/// Ctrl + scroll zooms about the pointer, scroll or middle-drag pans a zoomed plot, Esc resets.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ZoomView {
    pub x: (f64, f64),
    pub y: (f64, f64),
}

impl Default for ZoomView {
    fn default() -> Self {
        ZoomView { x: (0.0, 1.0), y: (0.0, 1.0) }
    }
}

impl ZoomView {
    pub const MAX: f64 = 60.0;

    pub fn is_zoomed(&self) -> bool {
        self.x.0.abs() > 1e-9 || (self.x.1 - 1.0).abs() > 1e-9 || self.y.0.abs() > 1e-9 || (self.y.1 - 1.0).abs() > 1e-9
    }

    pub fn reset(&mut self) {
        *self = ZoomView::default();
    }

    fn zoom_axis(a: (f64, f64), u: f64, factor: f64) -> (f64, f64) {
        let w = a.1 - a.0;
        let nw = (w / factor).clamp(1.0 / Self::MAX, 1.0);
        if factor < 1.0 && nw >= 1.0 - 1e-9 {
            return (0.0, 1.0);
        }
        let na = (a.0 + u * w - u * nw).clamp_safe(-0.85, 1.85 - nw);
        (na, na + nw)
    }

    fn pan_axis(a: (f64, f64), d: f64) -> (f64, f64) {
        let w = a.1 - a.0;
        let na = (a.0 + d * w).clamp_safe(-0.85, 1.85 - w);
        (na, na + w)
    }

    /// Zooms by `factor` about the point (`u`, `v`) of the visible window (0..1, v from the bottom).
    pub fn zoom_about(&mut self, u: f64, v: f64, factor: f64) {
        self.x = Self::zoom_axis(self.x, u, factor);
        self.y = Self::zoom_axis(self.y, v, factor);
    }

    /// Moves the window by fractions of itself.
    pub fn pan(&mut self, du: f64, dv: f64) {
        self.x = Self::pan_axis(self.x, du);
        self.y = Self::pan_axis(self.y, dv);
    }

    /// The visible ranges inside the full ones.
    pub fn apply(&self, xr: (f64, f64), yr: (f64, f64)) -> ((f64, f64), (f64, f64)) {
        let at = |r: (f64, f64), f: (f64, f64)| (r.0 + (r.1 - r.0) * f.0, r.0 + (r.1 - r.0) * f.1);
        (at(xr, self.x), at(yr, self.y))
    }
}

/// Zoom factor for a pinch gesture or `Ctrl`/`Cmd` + scroll wheel event.
/// Returns `None` for plain scroll (without `Ctrl`/`Cmd`), so plain wheel never zooms.
pub fn ctrl_scroll_zoom_factor(ui: &Ui) -> Option<f32> {
    ui.input(|i| {
        let zd = i.zoom_delta();
        if (zd - 1.0).abs() > 1e-4 {
            return Some(zd.powf(0.7));
        }
        if i.modifiers.ctrl || i.modifiers.command {
            let mut raw_y = 0.0f32;
            for ev in &i.raw.events {
                if let egui::Event::MouseWheel { unit, delta, modifiers, .. } = ev {
                    if modifiers.ctrl || modifiers.command || i.modifiers.ctrl || i.modifiers.command {
                        let scale = match unit {
                            egui::MouseWheelUnit::Point => 1.0,
                            egui::MouseWheelUnit::Line => 40.0,
                            egui::MouseWheelUnit::Page => 200.0,
                        };
                        raw_y += delta.y * scale;
                    }
                }
            }
            let sy = if raw_y.abs() > 1e-4 {
                raw_y
            } else {
                i.smooth_scroll_delta.y
            };
            if sy.abs() > 1e-4 {
                return Some((sy * 0.004).exp().clamp(0.5, 2.0));
            }
        }
        None
    })
}

/// Format the corner indicator text for a zoomed or panned [`ZoomView`].
pub fn zoom_view_badge(view: &ZoomView) -> String {
    let z = 1.0 / (view.x.1 - view.x.0).min(view.y.1 - view.y.0);
    if z > 1.01 {
        format!("zoom \u{d7}{z:.1}   Esc resets")
    } else {
        "panned   Esc resets".to_string()
    }
}

/// Ctrl + scroll (or a pinch) zooms about the pointer, scroll pans when zoomed, middle-drag pans at any zoom level.
pub fn handle_zoom(ui: &Ui, resp: &Response, plot: Rect, view: &mut ZoomView) {
    let mods = ui.input(|i| i.modifiers);
    let hovered = resp.hovered() || ui.rect_contains_pointer(resp.rect);
    if hovered {
        let hover_pos = resp
            .hover_pos()
            .or_else(|| ui.input(|i| i.pointer.hover_pos()))
            .filter(|p| resp.rect.contains(*p));
        if let Some(h) = hover_pos {
            let scroll = ui.input(|i| i.smooth_scroll_delta);
            if let Some(factor) = ctrl_scroll_zoom_factor(ui) {
                let u = ((h.x - plot.min.x) / plot.width().max(1.0)).clamp(0.0, 1.0) as f64;
                let v = ((plot.max.y - h.y) / plot.height().max(1.0)).clamp(0.0, 1.0) as f64;
                view.zoom_about(u, v, factor as f64);
            } else if view.is_zoomed() && scroll != Vec2::ZERO && !(mods.ctrl || mods.command) {
                view.pan(-(scroll.x / plot.width().max(1.0)) as f64, (scroll.y / plot.height().max(1.0)) as f64);
            }
        }
    }
    let mid_pan = resp.dragged_by(egui::PointerButton::Middle)
        || (resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.middle_down()));
    if mid_pan {
        let d = if resp.dragged_by(egui::PointerButton::Middle) {
            resp.drag_delta()
        } else {
            ui.input(|i| i.pointer.delta())
        };
        if d != Vec2::ZERO {
            view.pan(-(d.x / plot.width().max(1.0)) as f64, (d.y / plot.height().max(1.0)) as f64);
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
}

/// A small label box next to a marker (Alt + hover), kept inside `bounds`.
pub fn label_box(pa: &egui::Painter, bounds: Rect, at: Pos2, text: String, th: &Theme) {
    label_box_r(pa, bounds, at, 7.5, text, th);
}

pub fn label_box_r(pa: &egui::Painter, bounds: Rect, at: Pos2, ring_radius: f32, text: String, th: &Theme) {
    let galley = pa.layout_no_wrap(text, FontId::proportional(12.5), th.ink());
    let size = galley.size() + Vec2::new(12.0, 6.0);
    let mut pos = at + Vec2::new(11.0, -size.y - 6.0);
    pos.x = pos.x.min(bounds.max.x - size.x - 2.0).max(bounds.min.x + 2.0);
    pos.y = pos.y.max(bounds.min.y + 2.0).min(bounds.max.y - size.y - 2.0);
    let r = Rect::from_min_size(pos, size);
    pa.rect(r, 4.0, th.canvas(), Stroke::new(1.0, th.line()), egui::StrokeKind::Inside);
    pa.galley(pos + Vec2::new(6.0, 3.0), galley, th.ink());
    pa.circle_stroke(at, ring_radius, Stroke::new(1.6, th.accent));
}

pub struct Frame2D {
    pub plot: Rect,
    x: (f64, f64),
    y: (f64, f64),
}

impl Frame2D {
    pub fn new(plot: Rect, x: (f64, f64), y: (f64, f64)) -> Self {
        Self { plot, x, y }
    }

    pub fn to_screen(&self, x: f64, y: f64) -> Pos2 {
        Pos2::new(
            self.plot.min.x + ((x - self.x.0) / (self.x.1 - self.x.0)) as f32 * self.plot.width(),
            self.plot.max.y - ((y - self.y.0) / (self.y.1 - self.y.0)) as f32 * self.plot.height(),
        )
    }
}

fn log_ticks(pa: &egui::Painter, lo: f64, hi: f64, mut draw: impl FnMut(f64, bool, Option<String>)) {
    let span = hi - lo;
    // Near-unity anisotropy ratios often span less than one labelled log interval.
    if span < 0.6 {
        let (ticks, digits) = nice_ticks(10f64.powf(lo), 10f64.powf(hi), 4);
        for value in ticks.into_iter().filter(|v| *v > 0.0) {
            draw(value.log10(), true, Some(format!("{value:.digits$}")));
        }
        return;
    }
    for k in (lo.floor() as i32)..=(hi.ceil() as i32) {
        for m in 1..=9 {
            let v = k as f64 + (m as f64).log10();
            if v < lo - 1e-9 || v > hi + 1e-9 {
                continue;
            }
            let major = m == 1;
            if !major && span > 3.0 {
                continue;
            }
            let label = (major || (span < 2.0 && (m == 2 || m == 5))).then(|| format!("{m}E{k:+}"));
            draw(v, major, label);
        }
    }
    let _ = pa;
}

pub fn draw_axes(ui: &Ui, outer: Rect, x: (f64, f64), y: (f64, f64), xlabel: &str, ylabel: &str, th: &Theme, xlog: bool, ylog: bool) -> Frame2D {
    draw_axes_ex(ui, outer, x, y, xlabel, ylabel, th, xlog, ylog, false)
}

/// `xcat`: the X axis holds categories, which the caller labels itself (no numeric ticks).
fn draw_axes_ex(ui: &Ui, outer: Rect, x: (f64, f64), y: (f64, f64), xlabel: &str, ylabel: &str, th: &Theme, xlog: bool, ylog: bool, xcat: bool) -> Frame2D {
    let pa = ui.painter_at(outer);
    let plot = plot_rect(outer, ylog);
    let f = Frame2D { plot, x, y };
    pa.rect_filled(plot, 2.0, th.canvas());
    let font = FontId::proportional(11.0);
    if xcat {
        // categories: the caller writes the labels
    } else if xlog {
        log_ticks(&pa, x.0, x.1, |v, major, label| {
            let s = f.to_screen(v, y.0);
            pa.line_segment([Pos2::new(s.x, plot.max.y), Pos2::new(s.x, plot.max.y + if major { 5.0 } else { 3.0 })], Stroke::new(1.0, th.line()));
            pa.line_segment([Pos2::new(s.x, plot.min.y), Pos2::new(s.x, plot.max.y)], Stroke::new(0.5, th.faint().gamma_multiply(if major { 0.5 } else { 0.25 })));
            if let Some(l) = label {
                pa.text(Pos2::new(s.x, plot.max.y + 7.0), Align2::CENTER_TOP, l, font.clone(), th.ink());
            }
        });
    } else {
        let (xt, xd) = nice_ticks(x.0, x.1, (plot.width() / 70.0) as usize);
        for v in xt {
            let s = f.to_screen(v, y.0);
            pa.line_segment([Pos2::new(s.x, plot.max.y), Pos2::new(s.x, plot.max.y + 4.0)], Stroke::new(1.0, th.line()));
            pa.line_segment([Pos2::new(s.x, plot.min.y), Pos2::new(s.x, plot.max.y)], Stroke::new(0.5, th.faint().gamma_multiply(0.5)));
            pa.text(Pos2::new(s.x, plot.max.y + 6.0), Align2::CENTER_TOP, format!("{v:.xd$}"), font.clone(), th.ink());
        }
    }
    if ylog {
        log_ticks(&pa, y.0, y.1, |v, major, label| {
            let s = f.to_screen(x.0, v);
            pa.line_segment([Pos2::new(plot.min.x - if major { 5.0 } else { 3.0 }, s.y), Pos2::new(plot.min.x, s.y)], Stroke::new(1.0, th.line()));
            pa.line_segment([Pos2::new(plot.min.x, s.y), Pos2::new(plot.max.x, s.y)], Stroke::new(0.5, th.faint().gamma_multiply(if major { 0.5 } else { 0.25 })));
            if let Some(l) = label {
                pa.text(Pos2::new(plot.min.x - 7.0, s.y), Align2::RIGHT_CENTER, l, font.clone(), th.ink());
            }
        });
    } else {
        let (yt, yd) = nice_ticks(y.0, y.1, (plot.height() / 36.0) as usize);
        for v in yt {
            let s = f.to_screen(x.0, v);
            pa.line_segment([Pos2::new(plot.min.x - 4.0, s.y), Pos2::new(plot.min.x, s.y)], Stroke::new(1.0, th.line()));
            pa.line_segment([Pos2::new(plot.min.x, s.y), Pos2::new(plot.max.x, s.y)], Stroke::new(0.5, th.faint().gamma_multiply(0.5)));
            pa.text(Pos2::new(plot.min.x - 7.0, s.y), Align2::RIGHT_CENTER, format!("{v:.yd$}"), font.clone(), th.ink());
        }
    }
    pa.rect_stroke(plot, 2.0, Stroke::new(1.0, th.line()), egui::StrokeKind::Inside);
    pa.text(Pos2::new(plot.center().x, outer.max.y - 6.0), Align2::CENTER_BOTTOM, xlabel, FontId::proportional(12.5), th.ink());
    pa.text(Pos2::new(outer.min.x + 8.0, plot.center().y), Align2::CENTER_CENTER, ylabel, FontId::proportional(12.5), th.ink());
    f
}

const SEL_RING_DARK: Color32 = Color32::from_rgb(255, 235, 40);
const SEL_RING_LIGHT: Color32 = Color32::from_rgb(233, 142, 0);

fn marker(pa: &egui::Painter, c: Pos2, shape: u8, size: f32, fill: Color32, outline: Color32, selected: bool) {
    marker_ex(pa, c, shape, size, fill, outline, 0.8, selected, false, false)
}

/// [`marker`] with the width of the outline given.
fn marker_w(pa: &egui::Painter, c: Pos2, shape: u8, size: f32, fill: Color32, outline: Color32, width: f32, selected: bool) {
    marker_ex(pa, c, shape, size, fill, outline, width, selected, false, false)
}

fn dashed_outline(th: &Theme) -> Color32 {
    if th.dark { Color32::from_rgb(210, 216, 224) } else { th.edge() }
}

/// [`marker_w`] with an optional dashed outline (used when a marker fails an F or sub-F test).
/// Selected markers preserve their fill and outline and are encircled by a yellow/amber ring,
/// matching the ARM Anisotropy stereonets.
fn marker_ex(pa: &egui::Painter, c: Pos2, shape: u8, size: f32, fill: Color32, outline: Color32, width: f32, selected: bool, dashed: bool, dark: bool) {
    let w = if dashed { width.max(1.15) } else { width };
    let st = Stroke::new(w, outline);
    let s = if selected { size + 1.0 } else { size };
    if selected {
        let ring_col = if dark { SEL_RING_DARK } else { SEL_RING_LIGHT };
        let ring_r = (s * 1.25).max(s + 2.7);
        pa.circle_stroke(c, ring_r, Stroke::new(1.9, ring_col));
    }
    let (dash, gap) = (2.6 * (s / 5.0).clamp(0.75, 1.5), 2.0 * (s / 5.0).clamp(0.75, 1.5));
    match shape {
        0 => {
            let r = Rect::from_center_size(c, Vec2::splat(s * 1.7));
            pa.rect_filled(r, 0.0, fill);
            if dashed {
                let loop_pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
                pa.extend(Shape::dashed_line(&loop_pts, st, dash, gap));
            } else {
                pa.rect_stroke(r, 0.0, st, egui::StrokeKind::Middle);
            }
        }
        1 => {
            let pts = vec![Pos2::new(c.x, c.y - s * 1.05), Pos2::new(c.x + s * 1.0, c.y + s * 0.8), Pos2::new(c.x - s * 1.0, c.y + s * 0.8)];
            if dashed {
                let mut loop_pts = pts.clone();
                loop_pts.push(pts[0]);
                pa.add(Shape::convex_polygon(pts, fill, Stroke::NONE));
                pa.extend(Shape::dashed_line(&loop_pts, st, dash, gap));
            } else {
                pa.add(Shape::convex_polygon(pts, fill, st));
            }
        }
        _ => {
            pa.circle_filled(c, s, fill);
            if dashed {
                let ring: Vec<Pos2> = (0..=24)
                    .map(|k| {
                        let a = std::f32::consts::TAU * k as f32 / 24.0;
                        Pos2::new(c.x + s * a.cos(), c.y + s * a.sin())
                    })
                    .collect();
                pa.extend(Shape::dashed_line(&ring, st, dash, gap));
            } else {
                pa.circle_stroke(c, s, st);
            }
        }
    }
}

pub struct StereoOpts {
    pub show: [bool; 3],
    pub size: f32,
    /// Draw the individual data points.
    pub data: bool,
    pub caption: bool,
    pub legend: bool,
    /// Join the points of each axis in file order with a line.
    pub connect: bool,
    /// Magnetic foliation: great circle perpendicular to each K3.
    pub foliation: bool,
    /// Planes entered by hand: great circles drawn below the data (empty unless the net is geographic).
    pub planes: Vec<PlaneDraw>,
    /// K1 class of every record (indexed by record), when K1 is coloured against the host fabric.
    pub k1_class: Option<Vec<K1Class>>,
    /// Non-magnetic SWIR 5-zone legend counts and criteria note for the circled (i).
    pub swir5: Option<SwirLegend>,
}

/// Counts and criteria text for the SWIR 5-zone alteration overlay on a plot.
#[derive(Clone, Debug)]
pub struct SwirLegend {
    pub items: Vec<(SwirZone, usize)>,
    pub zones: Vec<Option<SwirZone>>,
    pub note: String,
}

/// Number keys 1..=9 held on the keyboard, mapped dynamically to the 1-based position of `items` in the legend.
pub fn legend_zone_keys(ui: &Ui, items: &[(SwirZone, usize)]) -> Option<Vec<SwirZone>> {
    const KEYS: [Key; 9] = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
    let wanted: Vec<SwirZone> = ui.input(|i| {
        items.iter().take(KEYS.len()).enumerate().filter_map(|(k, (z, _))| i.key_down(KEYS[k]).then_some(*z)).collect()
    });
    (!wanted.is_empty()).then_some(wanted)
}

fn swir_allows(sw: Option<&SwirLegend>, wanted: Option<&[SwirZone]>, idx: usize) -> bool {
    let Some(w) = wanted else { return true };
    sw.and_then(|s| s.zones.get(idx).copied().flatten()).map_or(false, |z| w.contains(&z))
}

/// Horizontal zone colour key drawn below Scatter / Line / Polar plots when SWIR classification and Legend are on.
pub fn swir_legend_bar(ui: &Ui, rect: Rect, items: &[(SwirZone, usize)], th: &Theme) {
    let pa = ui.painter_at(rect.expand(4.0));
    let font = FontId::proportional(10.0);
    let mut widths: Vec<f32> = Vec::with_capacity(items.len());
    let mut labels: Vec<String> = Vec::with_capacity(items.len());
    for (k, (z, n)) in items.iter().enumerate() {
        let lbl = format!("{}: {} (n={n})", k + 1, z.label());
        let w = pa.layout_no_wrap(lbl.clone(), font.clone(), th.ink()).size().x + 20.0;
        labels.push(lbl);
        widths.push(w);
    }
    let draw_row = |range: std::ops::Range<usize>, y: f32| {
        let total: f32 = widths[range.clone()].iter().sum();
        let mut x = (rect.center().x - total / 2.0).max(rect.min.x + 6.0);
        for k in range {
            if x + 12.0 > rect.max.x {
                break;
            }
            let [r, g, b] = items[k].0.rgb();
            marker(&pa, Pos2::new(x + 5.0, y), 2, 3.8, th.soft(Color32::from_rgb(r, g, b)), th.edge(), false);
            pa.text(Pos2::new(x + 12.0, y), Align2::LEFT_CENTER, &labels[k], font.clone(), th.ink());
            x += widths[k];
        }
    };
    let total: f32 = widths.iter().sum();
    if total <= rect.width() - 8.0 || items.len() <= 1 {
        draw_row(0..items.len(), rect.center().y);
    } else {
        let split = (items.len() + 1) / 2;
        draw_row(0..split, rect.min.y + 6.5);
        draw_row(split..items.len(), rect.max.y - 6.5);
    }
}

/// The colours of the three K1 classes on the stereonet (fill, outline, outline width), from the theme's K1 colour: pale in the
/// cluster, full with a dark outline when turned within the foliation, dark with a cyan outline when off the foliation.
pub fn k1_class_style(class: K1Class, k1: Color32, dark: bool) -> Option<(Color32, Color32, f32)> {
    use K1Class::*;
    let mix = |a: Color32, b: Color32, t: f32| {
        let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
        Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
    };
    match class {
        Cluster => Some((mix(k1, if dark { Color32::from_gray(40) } else { Color32::WHITE }, 0.6), mix(k1, Color32::BLACK, 0.2), 0.8)),
        InPlane => Some((k1, Color32::BLACK, 1.3)),
        OffPlane => Some((mix(k1, Color32::BLACK, 0.55), if dark { Color32::from_rgb(64, 216, 236) } else { Color32::from_rgb(0, 168, 196) }, 1.6)),
        Unresolved => None,
    }
}

/// The K1 classes a selection is limited to while the keys 1 (cluster), 2 (within the foliation) and 3 (off the foliation)
/// are held; `None` when none is held.
pub fn k1_class_keys(ui: &Ui) -> Option<[bool; 3]> {
    let k = ui.input(|i| [i.key_down(Key::Num1), i.key_down(Key::Num2), i.key_down(Key::Num3)]);
    k.iter().any(|&x| x).then_some(k)
}

/// Does a K1 of class `c` belong to the classes held (`keys` from [`k1_class_keys`])?
pub fn k1_class_taken(c: K1Class, keys: [bool; 3]) -> bool {
    match c {
        K1Class::Cluster => keys[0],
        K1Class::InPlane => keys[1],
        K1Class::OffPlane => keys[2],
        K1Class::Unresolved => false,
    }
}

/// Indices of the F-test (overall, K1 vs K2, K2 vs K3) in the parameter list.
const FTEST_F: usize = 18;
const FTEST_F12: usize = 19;
const FTEST_F23: usize = 20;

fn fails_ftest(v: f64, critical: f64) -> bool {
    v.is_finite() && v > 0.0 && v < critical
}

/// Failing F / sub-F tests for `p`: `(label, recorded_value, critical_value)`.
/// When `axis` is given (`0` = K1, `1` = K2, `2` = K3), only the tests governing that axis are checked (`F` + `F12` for K1,
/// `F` + `F23` for K3, all three for K2). When `axis` is `None` (specimen-level plots), all three tests are checked.
pub fn ftest_failures(p: &Pt, axis: Option<usize>) -> Vec<(&'static str, f64, f64)> {
    let mut out = vec![];
    if fails_ftest(p.vals[FTEST_F], F_CRITICAL) {
        out.push(("F", p.vals[FTEST_F], F_CRITICAL));
    }
    if matches!(axis, None | Some(0) | Some(1)) && fails_ftest(p.vals[FTEST_F12], SUB_F_CRITICAL) {
        out.push(("F12", p.vals[FTEST_F12], SUB_F_CRITICAL));
    }
    if matches!(axis, None | Some(1) | Some(2)) && fails_ftest(p.vals[FTEST_F23], SUB_F_CRITICAL) {
        out.push(("F23", p.vals[FTEST_F23], SUB_F_CRITICAL));
    }
    out
}

pub fn fails_f_or_sub_f(p: &Pt, axis: Option<usize>) -> bool {
    !ftest_failures(p, axis).is_empty()
}

pub fn ftest_failure_reason(p: &Pt, axis: Option<usize>) -> Option<String> {
    let fails = ftest_failures(p, axis);
    if fails.is_empty() {
        return None;
    }
    let parts: Vec<String> = fails.into_iter().map(|(name, v, c)| format!("{name}: {v:.2} < {c:.4}")).collect();
    Some(format!("fails {}", parts.join(", ")))
}

fn alt_label(mut base: String, p: &Pt, axis: Option<usize>) -> String {
    if let Some(reason) = ftest_failure_reason(p, axis) {
        base.push('\n');
        base.push_str(&reason);
    }
    base
}

/// Does this cube fail the F12 test (K1 and K2 not told apart)? A value of 0 means no F-test was recorded (an imported
/// table without one), not a failure.
pub fn fails_f12(p: &Pt) -> bool {
    fails_ftest(p.vals[FTEST_F12], SUB_F_CRITICAL)
}

/// Overall F-test filter held on the keyboard while drag-selecting:
/// `Some(true)` when `F` is held (F-test passing, `F >= F_CRITICAL`),
/// `Some(false)` when `F + Shift` is held (F-test failing, `0 < F < F_CRITICAL`),
/// `None` when `F` is not held (or `Ctrl`/`Cmd`/`Alt` is held).
pub fn f_test_band_filter(ui: &Ui) -> Option<bool> {
    if ui.ctx().egui_wants_keyboard_input() {
        return None;
    }
    ui.input(|i| {
        if i.modifiers.ctrl || i.modifiers.command || i.modifiers.alt || !i.key_down(Key::F) {
            None
        } else {
            Some(!i.modifiers.shift)
        }
    })
}

pub fn main_f_matches(f: f64, want_pass: bool) -> bool {
    if want_pass {
        f.is_finite() && f >= F_CRITICAL
    } else {
        fails_ftest(f, F_CRITICAL)
    }
}

pub fn f_test_allows(p: &Pt, want_pass: Option<bool>) -> bool {
    want_pass.map_or(true, |pass| main_f_matches(p.vals[FTEST_F], pass))
}

/// The text behind the (i) at the bottom right of the stereonet: which of the cubes shown drop out of the other plots, and
/// how many fail F12 (the key 4 selection).
pub fn net_note(pts: &[Pt]) -> String {
    let undefined: Vec<&Pt> = pts.iter().filter(|p| !p.vals[5].is_finite()).collect();
    let neg = undefined.iter().filter(|p| !(p.vals[0] > 0.0)).count();
    let k3 = undefined.len() - neg;
    let mut s = if undefined.is_empty() {
        format!("Every cube shown (n={}) has its shape parameters, so none is missing from the other plots.", pts.len())
    } else {
        let mut why = vec![];
        if k3 > 0 {
            why.push(format!("K3 \u{2264} 0 (n={k3}): one principal susceptibility is negative (Anisoft writes T = -2)"));
        }
        if neg > 0 {
            why.push(format!("Km \u{2264} 0 (n={neg})"));
        }
        format!(
            "Not shown in the other plots (n={}): L, F, P, Pj, T, U, Q and E are blank for these cubes, so they are missing from \
             every scatter plot, histogram and polar plot that uses one of them. Their axes are still on this net.\n  {}",
            undefined.len(),
            why.join("\n  ")
        )
    };
    let f12 = pts.iter().filter(|p| fails_f12(p)).count();
    s += &format!(
        "\n\nF12 fails (n={f12}): F12 below {SUB_F_CRITICAL}, so K1 and K2 are not told apart. They are plotted like the others; hold 4 \
         while selecting to take only these.\n\nSelect by main F-test (across all panes): hold F while dragging for passing cubes, or F + Shift for failing cubes."
    );
    s
}

fn k1_class_name(c: K1Class) -> &'static str {
    match c {
        K1Class::Cluster => "in the cluster",
        K1Class::InPlane => "within the foliation",
        K1Class::OffPlane => "off the foliation",
        K1Class::Unresolved => "not resolved",
    }
}

/// A plane drawn as a great circle: dip direction and dip in degrees, its colour and the comment next to it.
pub struct PlaneDraw {
    pub dip_dir: f64,
    pub dip: f64,
    pub color: Color32,
    /// The name shown on Alt + mouse-over (the comment, or the numbers when there is none).
    pub name: String,
    /// Write the name small at one end of the circle, outside the net.
    pub show_label: bool,
}

/// The rim end of a plane's great circle that carries its label: the northern one (the eastern one for a plane that
/// strikes east-west), as unit-circle coordinates.
pub fn plane_label_end(dip_dir: f64, dip: f64) -> (f64, f64) {
    let c = plane_circle(dip_dir, dip);
    let (a, b) = (c[0], c[180]);
    if (a.1 - b.1).abs() > 1e-6 {
        if a.1 > b.1 { a } else { b }
    } else if a.0 > b.0 {
        a
    } else {
        b
    }
}

/// Distance from `p` to the polyline, and the nearest point on it.
fn nearest_on_line(line: &[Pos2], p: Pos2) -> Option<(f32, Pos2)> {
    let mut best: Option<(f32, Pos2)> = None;
    for w in line.windows(2) {
        let (a, b) = (w[0], w[1]);
        let ab = b - a;
        let len2 = ab.length_sq().max(1e-9);
        let t = (((p - a).dot(ab)) / len2).clamp(0.0, 1.0);
        let q = a + ab * t;
        let d = q.distance(p);
        if best.map_or(true, |x| d < x.0) {
            best = Some((d, q));
        }
    }
    best
}

/// The great circle of a plane in the lower-hemisphere equal-area net, as unit-circle coordinates (x east, y north),
/// from one end at the rim to the other. The last-but-middle point is where the plane dips steepest (azimuth = dip direction).
pub fn plane_circle(dip_dir: f64, dip: f64) -> Vec<(f64, f64)> {
    let (dd, dp) = (dip_dir.to_radians(), dip.to_radians());
    let strike = dd - std::f64::consts::FRAC_PI_2;
    let s = [strike.sin(), strike.cos(), 0.0];
    let d = [dp.cos() * dd.sin(), dp.cos() * dd.cos(), dp.sin()];
    (0..=180)
        .map(|k| {
            let phi = std::f64::consts::PI * k as f64 / 180.0;
            let (sp, cp) = phi.sin_cos();
            let w = [s[0] * cp + d[0] * sp, s[1] * cp + d[1] * sp, s[2] * cp + d[2] * sp];
            let (dec, inc) = ams_core::tensor::dec_inc(w);
            project(dec, inc)
        })
        .collect()
}

pub fn stereonet(ui: &mut Ui, rect: Rect, pts: &[Pt], opts: &StereoOpts, th: &Theme, label: &str, view: &mut NetView) -> PlotOut {
    stereonet_ex(ui, rect, pts, opts, th, label, view, true).0
}

/// [`stereonet`] that optionally yields click/hover/rubber-band ownership to the caller
/// (while keeping zoom and middle-drag pan on the single underlying `Response`).
pub fn stereonet_ex(ui: &mut Ui, rect: Rect, pts: &[Pt], opts: &StereoOpts, th: &Theme, label: &str, view: &mut NetView, interactive: bool) -> (PlotOut, Response) {
    let resp = ui.interact(rect, ui.scope_id().with("stereo"), Sense::click_and_drag());
    let mods = ui.input(|i| i.modifiers);
    // keys 1 / 2 / 3 held: only K1 markers of those classes (when K1 is coloured by class)
    let class_keys = opts.k1_class.as_ref().and_then(|_| k1_class_keys(ui));
    let swir_keys = if opts.k1_class.is_none() { opts.swir5.as_ref().and_then(|sw| legend_zone_keys(ui, &sw.items)) } else { None };
    let f_key = f_test_band_filter(ui);
    let mask = if class_keys.is_some() {
        [true, false, false]
    } else if f_key.is_some() && !mods.ctrl && !mods.command && !mods.alt {
        [true; 3]
    } else {
        axis_mask(mods)
    };
    let class_of = |idx: usize| opts.k1_class.as_ref().and_then(|v| v.get(idx).copied());
    let takes = |idx: usize, a: usize| a != 0 || class_keys.map_or(true, |k| class_of(idx).map_or(false, |c| k1_class_taken(c, k)));
    // key 4 held: only the cubes that fail F12 (disabled while SWIR zone keys are held, where 4 selects zone 4)
    let f12_key = swir_keys.is_none() && ui.input(|i| i.key_down(Key::Num4));
    // zoom (Ctrl + scroll, or a pinch) about the pointer; plain scroll pans when zoomed; middle-drag pans at any zoom level
    let hovered = resp.hovered() || ui.rect_contains_pointer(rect);
    if hovered {
        let hover_pos = resp
            .hover_pos()
            .or_else(|| ui.input(|i| i.pointer.hover_pos()))
            .filter(|p| rect.contains(*p));
        if let Some(h) = hover_pos {
            let scroll = ui.input(|i| i.smooth_scroll_delta);
            if let Some(factor) = ctrl_scroll_zoom_factor(ui) {
                view.zoom_about(rect, h, factor);
            } else if view.is_zoomed() && scroll != Vec2::ZERO && !(mods.ctrl || mods.command) {
                view.off += scroll;
                view.clamp(rect);
            }
        }
    }
    let mid_pan = resp.dragged_by(egui::PointerButton::Middle)
        || (resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.middle_down()));
    if mid_pan {
        let d = if resp.dragged_by(egui::PointerButton::Middle) {
            resp.drag_delta()
        } else {
            ui.input(|i| i.pointer.delta())
        };
        if d != Vec2::ZERO {
            view.off += d;
            view.clamp(rect);
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    let (live, done) = if !interactive { (None, None) } else { band(ui, &resp, "band") };
    let pa = ui.painter_at(rect);
    let (c, r) = net_geometry(rect, view);
    pa.circle_filled(c, r, th.canvas());
    pa.circle_stroke(c, r, Stroke::new(1.2, th.line()));
    // tick marks every 10 deg along the N-S and E-W diameters, like the original net
    for deg in (10..90).step_by(10) {
        let (x, _) = project(90.0, deg as f64);
        let rr = r * x as f32;
        for s in [-1.0f32, 1.0] {
            for (dx, dy) in [(1.0f32, 0.0f32), (0.0, 1.0)] {
                let q = Pos2::new(c.x + s * dx * rr, c.y - s * dy * rr);
                let (tx, ty) = (dy * 3.0, dx * 3.0);
                pa.line_segment([Pos2::new(q.x - tx, q.y - ty), Pos2::new(q.x + tx, q.y + ty)], Stroke::new(1.0, th.line()));
            }
        }
    }
    pa.line_segment([Pos2::new(c.x - 4.0, c.y), Pos2::new(c.x + 4.0, c.y)], Stroke::new(1.0, th.line()));
    pa.line_segment([Pos2::new(c.x, c.y - 4.0), Pos2::new(c.x, c.y + 4.0)], Stroke::new(1.0, th.line()));
    let f = FontId::proportional(11.0);
    pa.text(Pos2::new(c.x, c.y - r - 3.0), Align2::CENTER_BOTTOM, "N", f.clone(), th.ink());
    pa.text(Pos2::new(c.x + r + 4.0, c.y), Align2::LEFT_CENTER, "90", f.clone(), th.ink());
    pa.text(Pos2::new(c.x, c.y + r + 3.0), Align2::CENTER_TOP, "180", f.clone(), th.ink());
    pa.text(Pos2::new(c.x - r - 4.0, c.y), Align2::RIGHT_CENTER, "270", f.clone(), th.ink());
    if opts.caption {
        pa.text(Pos2::new(rect.min.x + 10.0, rect.min.y + 10.0), Align2::LEFT_TOP, label, FontId::proportional(12.0), th.ink());
        pa.text(
            Pos2::new(rect.max.x - 10.0, rect.min.y + 10.0),
            Align2::RIGHT_TOP,
            format!("Equal-Area\nProjection\nN = {}", pts.len()),
            FontId::proportional(12.0),
            th.ink(),
        );
    }
    // planes entered by hand: below everything that follows, so the data always overlay them
    let mut plane_lines: Vec<Vec<Pos2>> = vec![];
    for pl in &opts.planes {
        let line: Vec<Pos2> = plane_circle(pl.dip_dir, pl.dip).into_iter().map(|(x, y)| Pos2::new(c.x + x as f32 * r, c.y - y as f32 * r)).collect();
        pa.add(Shape::line(line.clone(), egui::epaint::PathStroke::new(2.0, pl.color.gamma_multiply(0.9))));
        plane_lines.push(line);
        if pl.show_label && !pl.name.is_empty() {
            // small, outside the net at one end of the circle; its size does not follow the zoom, so it takes a zoom
            // in to read it (Alt + mouse-over names the plane at any zoom)
            let (ex, ey) = plane_label_end(pl.dip_dir, pl.dip);
            let (ux, uy) = (ex as f32, -ey as f32);
            let n = (ux * ux + uy * uy).sqrt().max(1e-6);
            let (ux, uy) = (ux / n, uy / n);
            let azimuth = (ex.atan2(ey).to_degrees().rem_euclid(360.0)) as f32;
            // near N / 90 / 180 / 270 the net's own letters are there: a little further out
            let near_cardinal = [0.0f32, 90.0, 180.0, 270.0, 360.0].iter().any(|k| (azimuth - k).abs() < 12.0);
            let off = 5.0 + if near_cardinal { 14.0 } else { 0.0 };
            let at = Pos2::new(c.x + ux * (r + off), c.y + uy * (r + off));
            let anchor = if ux > 0.35 {
                Align2::LEFT_CENTER
            } else if ux < -0.35 {
                Align2::RIGHT_CENTER
            } else if uy < 0.0 {
                Align2::CENTER_BOTTOM
            } else {
                Align2::CENTER_TOP
            };
            pa.text(at, anchor, &pl.name, FontId::proportional(8.5), pl.color);
        }
    }
    if opts.foliation {
        for p in pts {
            let v = ams_core::tensor::from_dec_inc(p.di[2].0, p.di[2].1);
            let h = if v[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
            let a = ams_core::tensor::cross(v, h);
            let na = ams_core::tensor::norm(a);
            let a = [a[0] / na, a[1] / na, a[2] / na];
            let b = ams_core::tensor::cross(v, a);
            let line: Vec<Pos2> = (0..=90)
                .filter_map(|i| {
                    let t = std::f64::consts::TAU * i as f64 / 90.0;
                    let (s, c2) = t.sin_cos();
                    let w = [a[0] * c2 + b[0] * s, a[1] * c2 + b[1] * s, a[2] * c2 + b[2] * s];
                    let (d, inc) = ams_core::tensor::dec_inc(w);
                    let (x, y) = project(d, inc);
                    Some(Pos2::new(c.x + x as f32 * r, c.y - y as f32 * r))
                })
                .collect();
            // the great circle is drawn point by point; break where it re-enters the net on the other side
            let mut seg: Vec<Pos2> = vec![];
            for q in line {
                if seg.last().map_or(false, |l| l.distance(q) > r * 0.6) && seg.len() > 1 {
                    pa.add(Shape::line(std::mem::take(&mut seg), egui::epaint::PathStroke::new(0.7, p.color.unwrap_or(th.k_colors[2]).gamma_multiply(0.55))));
                }
                seg.push(q);
            }
            if seg.len() > 1 {
                pa.add(Shape::line(seg, egui::epaint::PathStroke::new(0.7, p.color.unwrap_or(th.k_colors[2]).gamma_multiply(0.55))));
            }
        }
    }
    if opts.connect {
        for a in 0..3 {
            if !opts.show[a] {
                continue;
            }
            let line: Vec<Pos2> = pts.iter().map(|p| { let (x, y) = project(p.di[a].0, p.di[a].1); Pos2::new(c.x + x as f32 * r, c.y - y as f32 * r) }).collect();
            if line.len() > 1 {
                pa.add(Shape::line(line, egui::epaint::PathStroke::new(0.8, th.k_colors[a].gamma_multiply(0.6))));
            }
        }
    }

    let hover = resp.hover_pos();
    let mut best: Option<(f32, usize, usize)> = None;
    // nearest marker of any shown axis, for the Alt label (the Alt key also restricts selection to K2)
    let mut nearest: Option<(f32, usize, usize, Pos2)> = None;
    let mut inside: Vec<usize> = vec![];
    // draw unselected first, selected on top
    for pass in [false, true] {
        for (pi, p) in pts.iter().enumerate().filter(|(_, p)| p.selected == pass) {
            for a in 0..3 {
                if !opts.show[a] {
                    continue;
                }
                let (x, y) = project(p.di[a].0, p.di[a].1);
                let s = Pos2::new(c.x + x as f32 * r, c.y - y as f32 * r);
                let fill = p.color.map(|c| th.soft(c)).unwrap_or(th.k_colors[a]);
                let styled = if a == 0 { class_of(p.idx).and_then(|c| k1_class_style(c, th.k_colors[0], th.dark)) } else { None };
                if opts.data || p.selected {
                    let fails = fails_f_or_sub_f(p, Some(a));
                    match styled {
                        Some((f, o, w)) => marker_ex(&pa, s, 0, opts.size, f, o, w, p.selected, fails, th.dark),
                        None => marker_ex(&pa, s, a as u8, opts.size, fill, if fails { dashed_outline(th) } else { th.edge() }, 0.8, p.selected, fails, th.dark),
                    }
                }
                if let Some(h) = hover {
                    let d = s.distance(h);
                    if d < 9.0 && nearest.map_or(true, |b| d < b.0) {
                        nearest = Some((d, pi, a, s));
                    }
                }
                if !mask[a] || !takes(p.idx, a) || !swir_allows(opts.swir5.as_ref(), swir_keys.as_deref(), p.idx) || (f12_key && !fails_f12(p)) || !f_test_allows(p, f_key) {
                    continue;
                }
                if let Some(h) = hover {
                    let d = s.distance(h);
                    if d < 9.0 && best.map_or(true, |b| d < b.0) {
                        best = Some((d, pi, a));
                    }
                }
                if let Some(b) = done {
                    if b.contains(s) && !inside.contains(&p.idx) {
                        inside.push(p.idx);
                    }
                }
            }
        }
    }
    if opts.legend {
        for (a, name) in ["K1", "K2", "K3"].iter().enumerate() {
            let y = rect.max.y - 54.0 + a as f32 * 15.0 + 8.0;
            marker(&pa, Pos2::new(rect.min.x + 18.0, y), a as u8, 4.0, th.k_colors[a], th.edge(), false);
            pa.text(Pos2::new(rect.min.x + 32.0, y), Align2::LEFT_CENTER, *name, f.clone(), th.ink());
        }
        // the K1 classes, with their counts among the shown points, above the axes
        if let Some(cls) = &opts.k1_class {
            for (k, c) in [K1Class::Cluster, K1Class::InPlane, K1Class::OffPlane].into_iter().enumerate() {
                let n = pts.iter().filter(|p| cls.get(p.idx) == Some(&c)).count();
                let y = rect.max.y - 54.0 - (3 - k) as f32 * 15.0 + 8.0;
                if let Some((fl, o, w)) = k1_class_style(c, th.k_colors[0], th.dark) {
                    marker_w(&pa, Pos2::new(rect.min.x + 18.0, y), 0, 4.0, fl, o, w, false);
                }
                pa.text(Pos2::new(rect.min.x + 32.0, y), Align2::LEFT_CENTER, format!("K1 {} (n={n})  key {}", ["cluster", "in foliation", "off foliation"][k], k + 1), f.clone(), th.ink());
            }
        }
        // the SWIR 5-zone swatches, above the axes (and above K1 classes when both are shown)
        if let Some(sw) = &opts.swir5 {
            let extra = if opts.k1_class.is_some() { 45.0 } else { 0.0 };
            for (k, (z, n)) in sw.items.iter().enumerate() {
                let y = rect.max.y - 54.0 - extra - (sw.items.len() - k) as f32 * 15.0 + 8.0;
                let [r, g, b] = z.rgb();
                marker(&pa, Pos2::new(rect.min.x + 18.0, y), 2, 4.0, th.soft(Color32::from_rgb(r, g, b)), th.edge(), false);
                pa.text(Pos2::new(rect.min.x + 32.0, y), Align2::LEFT_CENTER, format!("{} (n={n})  key {}", z.label(), k + 1), f.clone(), th.ink());
            }
        }
    }
    let mut out = PlotOut::default();
    if let Some(l) = live {
        paint_band(ui, rect, l, th);
    }
    if done.is_some() {
        out.band = Some(inside);
    }
    // Alt + hover: the sub-specimen ID next to the marker, at once
    let mut labelled = false;
    if mods.alt {
        if let Some((_, pi, a, s)) = nearest {
            let p = &pts[pi];
            let base = match (a, class_of(p.idx)) {
                (0, Some(c)) => format!("{}  K1 {}", p.name, k1_class_name(c)),
                _ => format!("{}  K{}", p.name, a + 1),
            };
            label_box_r(&pa, rect, s, opts.size + 3.5, alt_label(base, p, Some(a)), th);
            labelled = true;
        }
    }
    // Alt + mouse-over a plane: its name (with many planes the small labels can overlap)
    if mods.alt && !labelled {
        if let Some(h) = hover {
            let best_plane = plane_lines.iter().enumerate().filter_map(|(k, l)| nearest_on_line(l, h).map(|(d, q)| (d, k, q))).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((d, k, q)) = best_plane.filter(|b| b.0 < 8.0) {
                let _ = d;
                label_box(&pa, rect, q, opts.planes[k].name.clone(), th);
                labelled = true;
            }
        }
    }
    let _ = labelled;
    let mut note = net_note(pts);
    if let Some(sw) = &opts.swir5 {
        note.push_str("\n\n");
        note.push_str(&sw.note);
    }
    fit_info_icon(ui, &pa, rect, th, &format!("net-note-{label}"), note);
    if view.is_zoomed() {
        let badge = if view.zoom > 1.0001 {
            format!("zoom \u{d7}{:.1}   Esc resets", view.zoom)
        } else {
            "panned   Esc resets".to_string()
        };
        pa.text(
            Pos2::new(rect.max.x - 30.0, rect.max.y - 8.0),
            Align2::RIGHT_BOTTOM,
            badge,
            FontId::proportional(11.0),
            th.faint(),
        );
    }
    if interactive {
        if let Some((_, pi, a)) = best {
            let p = &pts[pi];
            out.hover = Some(format!("Dec = {:5.1}   Inc = {:4.1}", p.di[a].0, p.di[a].1));
            if !labelled {
                resp.clone().on_hover_text(format!("{} K{}", p.name, a + 1));
            }
            if resp.clicked() {
                pick(ui, &mut out, p.idx);
            }
        }
    }
    (out, resp)
}

/// Index of the deviatoric susceptibility K' in the parameter list.
pub const KPRIME: usize = 34;

/// Critical phase angle (deg) from Hrouda (2022), separating pure in-phase / low-loss from out-of-phase behaviour.
pub const HROUDA_PHASE_ANGLE: f64 = 1.0;

/// The parameters in SI that are printed divided by a power of ten: Kmean and K'.
fn is_si(param: usize) -> bool {
    param == 0 || param == KPRIME
}

/// Exponent used to print a parameter divided by a power of ten (Kmean and K' only), from the values of that parameter.
pub fn scale_exp(param: usize, vals: impl Iterator<Item = f64>) -> i32 {
    if !is_si(param) {
        return 0;
    }
    let hi = vals.filter(|v| v.is_finite()).map(f64::abs).fold(0.0f64, f64::max);
    if hi > 0.0 { hi.log10().floor() as i32 } else { 0 }
}

fn axis_label(cfg: &AxisCfg, exp: i32) -> String {
    let name = if cfg.param == KPRIME { "K'" } else { cfg.label() };
    if is_si(cfg.param) && !cfg.log {
        format!("{name} [E{exp:+03} SI]")
    } else if is_si(cfg.param) {
        format!("{name} [SI]")
    } else if ams_core::params::is_deviation(cfg.param) {
        format!("{} [deg]", cfg.label())
    } else {
        format!("{}{}", cfg.label(), if cfg.log { " (log)" } else { "" })
    }
}

/// The pure minerals whose K' is near the K' values on this axis (inside their range and the two just below it), as
/// (name, K' in SI, position on the axis). Empty unless the axis is K'. `scale` is the divisor of a linear axis.
/// Pure mineral K' marks (used by `axis_marks_vals`).
#[allow(dead_code)]
fn mineral_marks(cfg: &AxisCfg, pts: &[Pt], scale: f64) -> Vec<(&'static str, f64, f64)> {
    if cfg.param != KPRIME {
        return vec![];
    }
    let v: Vec<f64> = pts.iter().map(|p| p.vals[KPRIME]).filter(|x| x.is_finite() && *x > 0.0).collect();
    let (lo, hi) = (v.iter().copied().fold(f64::INFINITY, f64::min), v.iter().copied().fold(0.0f64, f64::max));
    ams_core::params::minerals_near(lo, hi, 2)
        .into_iter()
        .map(|(n, k)| (n, k, if cfg.log { k.log10() } else { k * scale }))
        .collect()
}

/// One named reference line across a 2D plot axis.
pub struct RefMark {
    pub label: String,
    pub at: f64,
    pub strong: bool,
}

/// Reference lines for one axis computed from raw finite values: pure-mineral K' marks on `K_prime*`,
/// and the 1 deg threshold (Hrouda 2022) on `Phase_Angle*`.
pub fn axis_marks_vals(param: usize, log: bool, vals: impl Iterator<Item = f64>, scale: f64) -> Vec<RefMark> {
    if param == KPRIME {
        let v: Vec<f64> = vals.filter(|x| x.is_finite() && *x > 0.0).collect();
        let (lo, hi) = (v.iter().copied().fold(f64::INFINITY, f64::min), v.iter().copied().fold(0.0f64, f64::max));
        ams_core::params::minerals_near(lo, hi, 2)
            .into_iter()
            .map(|(name, k)| RefMark {
                label: format!("{name}  K' {k:.2E}"),
                at: if log { k.log10() } else { k * scale },
                strong: false,
            })
            .collect()
    } else if param == PHASE_ANGLE {
        let at = if log { HROUDA_PHASE_ANGLE.log10() } else { HROUDA_PHASE_ANGLE * scale };
        vec![RefMark { label: "1\u{00b0} (Hrouda 2022)".into(), at, strong: true }]
    } else {
        vec![]
    }
}

/// Reference lines for one axis: pure-mineral K' marks on `K_prime*`, and the 1 deg threshold (Hrouda 2022) on `Phase_Angle*`.
fn axis_marks(cfg: &AxisCfg, pts: &[Pt], scale: f64) -> Vec<RefMark> {
    axis_marks_vals(cfg.param, cfg.log, pts.iter().map(|p| p.vals[cfg.param]), scale)
}

/// Dashed reference lines across the plot, each labelled; `vertical` when the axis runs along x.
pub fn ref_lines(pa: &egui::Painter, f: &Frame2D, th: &Theme, marks: &[RefMark], vertical: bool) {
    let font = FontId::proportional(10.5);
    for (i, m) in marks.iter().enumerate() {
        let (a, b) = if vertical { (f.to_screen(m.at, f.y.0), f.to_screen(m.at, f.y.1)) } else { (f.to_screen(f.x.0, m.at), f.to_screen(f.x.1, m.at)) };
        let inside = if vertical { m.at >= f.x.0 && m.at <= f.x.1 } else { m.at >= f.y.0 && m.at <= f.y.1 };
        if !inside {
            continue;
        }
        let (col, width, dash) = if m.strong { (th.line(), 1.2, 5.0) } else { (th.faint(), 1.0, 3.0) };
        pa.extend(Shape::dashed_line(&[a, b], Stroke::new(width, col), dash, 3.0));
        let galley = pa.layout_no_wrap(m.label.clone(), font.clone(), col);
        let sz = galley.size();
        let pos = if vertical {
            // staggered vertically; flip left of the line when near the right edge so the label stays inside the plot
            let y = f.plot.min.y + 3.0 + 12.0 * (i % 3) as f32;
            let x = if a.x + 3.0 + sz.x <= f.plot.max.x - 2.0 { a.x + 3.0 } else { (a.x - 3.0 - sz.x).max(f.plot.min.x + 2.0) };
            Pos2::new(x, y)
        } else {
            let y = if a.y - 1.0 - sz.y >= f.plot.min.y + 2.0 { a.y - 1.0 - sz.y } else { a.y + 2.0 };
            Pos2::new(f.plot.min.x + 4.0, y)
        };
        pa.galley(pos, galley, col);
    }
}

/// Transformed values of one axis: (specimen position in `pts`, value), with the number of values dropped by a log axis.
fn axis_values(pts: &[Pt], cfg: &AxisCfg, scale: f64) -> (Vec<(usize, f64)>, usize) {
    let mut hidden = 0;
    let v = pts
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let x = p.vals[cfg.param.min(N_PARAMS - 1)];
            if !x.is_finite() {
                return None;
            }
            if cfg.log {
                if x > 0.0 { Some((i, x.log10())) } else { hidden += 1; None }
            } else {
                Some((i, x * scale))
            }
        })
        .collect();
    (v, hidden)
}

fn axis_range(cfg: &AxisCfg, vals: &[f64], scale: f64, pad: f64) -> (f64, f64) {
    if !cfg.auto {
        let t = |v: f64| if cfg.log { if v > 0.0 { v.log10() } else { f64::NAN } } else { v * scale };
        let (a, b) = (t(cfg.min), t(cfg.max));
        if a.is_finite() && b.is_finite() && b > a {
            return (a, b);
        }
    }
    range_of(vals.iter().copied(), pad)
}

/// Histogram of one parameter (N vs parameter).
pub fn histogram(ui: &mut Ui, rect: Rect, pts: &[Pt], bins: usize, cfg: &AxisCfg, th: &Theme, salt: &str) -> PlotOut {
    let exp = scale_exp(cfg.param, pts.iter().map(|p| p.vals[cfg.param]));
    let scale = if cfg.log { 1.0 } else { 10f64.powi(-exp) };
    let (vals, hidden) = axis_values(pts, cfg, scale);
    let marks = axis_marks(cfg, pts, scale);
    let mut all: Vec<f64> = vals.iter().map(|v| v.1).collect();
    all.extend(marks.iter().map(|m| m.at));
    let (mut lo, mut hi) = axis_range(cfg, &all, scale, 0.0);
    if (hi - lo).abs() < 1e-30 {
        lo -= 0.5;
        hi += 0.5;
    }
    let nb = bins.max(1);
    let mut counts = vec![0usize; nb];
    for (_, v) in &vals {
        if *v < lo || *v > hi {
            continue;
        }
        let b = (((v - lo) / (hi - lo)) * nb as f64).floor() as usize;
        counts[b.min(nb - 1)] += 1;
    }
    let ymax = (*counts.iter().max().unwrap_or(&1)).max(1) as f64;
    let f = draw_axes(ui, rect, (lo, hi), (0.0, (ymax * 1.1).ceil()), &axis_label(cfg, exp), "N", th, cfg.log, false);
    let pa = ui.painter_at(rect);
    if hidden > 0 {
        pa.text(Pos2::new(f.plot.max.x - 6.0, f.plot.min.y + 6.0), Align2::RIGHT_TOP, format!("{hidden} values <= 0 not shown"), FontId::proportional(11.0), th.faint());
    }
    let mut out = PlotOut::default();
    let resp = ui.interact(f.plot, ui.scope_id().with(("hist", salt)), Sense::hover());
    let w = (hi - lo) / nb as f64;
    for (i, n) in counts.iter().enumerate() {
        if *n == 0 {
            continue;
        }
        let x0 = lo + i as f64 * w;
        let r = Rect::from_min_max(f.to_screen(x0, *n as f64), f.to_screen(x0 + w, 0.0));
        pa.rect_filled(r, 0.0, th.accent.gamma_multiply(0.75));
        pa.rect_stroke(r, 0.0, Stroke::new(1.0, th.line()), egui::StrokeKind::Inside);
        if resp.hover_pos().map_or(false, |h| r.contains(h)) {
            let mid = x0 + w / 2.0;
            let shown = if cfg.log { 10f64.powf(mid) } else { mid / scale };
            out.hover = Some(format!("{} = {:.3E}   N = {n}", cfg.label(), shown));
        }
    }
    ref_lines(&ui.painter_at(f.plot), &f, th, &marks, true);
    out
}

/// The fit of the pairs shown, kept between frames: it takes about 20 ms, so it is redone only when the values change.
fn cached_fit(ui: &Ui, salt: &str, xv: &[f64], yv: &[f64]) -> Option<ams_core::curvefit::BentFit> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    xv.len().hash(&mut h);
    for v in xv.iter().chain(yv) {
        v.to_bits().hash(&mut h);
    }
    let sig = h.finish();
    let id = ui.scope_id().with(("bent-fit", salt));
    if let Some((s, f)) = ui.data(|d| d.get_temp::<(u64, Option<ams_core::curvefit::BentFit>)>(id)) {
        if s == sig {
            return f;
        }
    }
    let f = ams_core::curvefit::bent_power_law(xv, yv);
    ui.data_mut(|d| d.insert_temp(id, (sig, f.clone())));
    f
}

/// The fitted curve over the plot (and the bend). Returns the note about it, which is shown on hover of the info icon in
/// the corner of the plot, not on the plot itself.
fn draw_fit(pa: &egui::Painter, f: &Frame2D, fit: Option<&ams_core::curvefit::BentFit>, spec: &ScatterSpec, xv: &[f64], scales: (f64, f64)) -> String {
    let (xsc, ysc) = scales;
    let (xn, yn) = (spec.x.label(), spec.y.label());
    let colour = Color32::from_rgb(192, 57, 43);
    let Some(fit) = fit else {
        return "Curve fit: needs 12 points with both values above 0.".to_string();
    };
    let (lo, hi) = xv.iter().fold((f64::MAX, f64::MIN), |(l, h), &v| (l.min(v), h.max(v)));
    let (a, b) = (lo.log10() - 0.05, hi.log10() + 0.05);
    // to the axes: a log axis holds log10 of the value, a linear one the value divided by its power of ten
    let tx = |lx: f64| if spec.x.log { lx } else { 10f64.powf(lx) * xsc };
    let ty = |ly: f64| if spec.y.log { ly } else { 10f64.powf(ly) * ysc };
    let line: Vec<Pos2> = (0..=240).map(|i| a + (b - a) * i as f64 / 240.0).map(|lx| f.to_screen(tx(lx), ty(fit.log_y(lx)))).collect();
    let clip = pa.with_clip_rect(f.plot);
    let stroke = Stroke::new(2.2, colour);
    if fit.bent() {
        clip.add(Shape::line(line, egui::epaint::PathStroke::new(2.2, colour)));
        clip.circle(f.to_screen(tx(fit.x0), ty(fit.y0)), 5.0, Color32::WHITE, stroke);
    } else {
        clip.extend(Shape::dashed_line(&line, stroke, 7.0, 4.0));
    }
    if fit.bent() {
        format!("Curve fit (bent power law, log-log):\n{yn} ~ {xn}^{:.2} below the bend, ^{:+.2} above it\nbend at {xn} {:.1e} ({yn} {:.1e}), RMS {:.2} dex", fit.s1, fit.s2, 10f64.powf(fit.x0), 10f64.powf(fit.y0), fit.rms)
    } else {
        format!("Curve fit (bent power law, log-log):\n{yn} ~ {xn}^{:.2}, a straight power law\n(no bend worth fitting), RMS {:.2} dex", fit.line.0, fit.line_rms)
    }
}

/// Colours of the clusters, from the lower X up.
const CLUSTER_COL: [Color32; 6] = [
    Color32::from_rgb(43, 108, 176),
    Color32::from_rgb(221, 138, 29),
    Color32::from_rgb(30, 150, 140),
    Color32::from_rgb(130, 80, 170),
    Color32::from_rgb(200, 70, 120),
    Color32::from_rgb(140, 110, 60),
];

/// The mixture of the chosen number of clusters of the pairs shown, and the one-cluster fit for the AIC / BIC comparison.
#[derive(Clone)]
struct GmmPair {
    main: ams_core::gmm::Gmm,
    one: Option<ams_core::gmm::Gmm>,
}

/// The mixture, kept between frames (the fit takes about 60 ms) and redone only when the values change.
fn cached_gmm(ui: &Ui, salt: &str, k: usize, xv: &[f64], yv: &[f64]) -> Option<GmmPair> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    xv.len().hash(&mut h);
    for v in xv.iter().chain(yv) {
        v.to_bits().hash(&mut h);
    }
    k.hash(&mut h);
    let sig = h.finish();
    let id = ui.scope_id().with(("gmm", salt));
    if let Some((s, g)) = ui.data(|d| d.get_temp::<(u64, Option<GmmPair>)>(id)) {
        if s == sig {
            return g;
        }
    }
    let g = ams_core::gmm::fit_log_log(xv, yv, k).map(|main| GmmPair { main, one: ams_core::gmm::fit_log_log(xv, yv, 1) });
    ui.data_mut(|d| d.insert_temp(id, (sig, g.clone())));
    g
}

/// The 1 and 2 sigma ellipses of the clusters and their centres. Returns the note (weights, centres, AIC and BIC), which
/// is shown on hover of the info icon in the corner of the plot.
fn draw_gmm(pa: &egui::Painter, f: &Frame2D, th: &Theme, g: Option<&GmmPair>, spec: &ScatterSpec, scales: (f64, f64)) -> String {
    let (xsc, ysc) = scales;
    let Some(g) = g else {
        return format!("Gaussian mixture, {} clusters: needs {} points with both values above 0.", spec.gmm_k.clamp(2, CLUSTER_COL.len()), 10 * spec.gmm_k.clamp(2, CLUSTER_COL.len()));
    };
    let tx = |lx: f64| if spec.x.log { lx } else { 10f64.powf(lx) * xsc };
    let ty = |ly: f64| if spec.y.log { ly } else { 10f64.powf(ly) * ysc };
    let clip = pa.with_clip_rect(f.plot);
    let m = &g.main;
    for j in 0..m.k() {
        let col = CLUSTER_COL[j.min(CLUSTER_COL.len() - 1)];
        for (ns, dashed) in [(1.0, false), (2.0, true)] {
            let line: Vec<Pos2> = m.ellipse(j, ns, 90).iter().map(|p| f.to_screen(tx(p[0]), ty(p[1]))).collect();
            if dashed {
                clip.extend(Shape::dashed_line(&line, Stroke::new(1.4, col), 6.0, 4.0));
            } else {
                clip.add(Shape::line(line, egui::epaint::PathStroke::new(1.6, col)));
            }
        }
        let c = f.to_screen(tx(m.means[j][0]), ty(m.means[j][1]));
        let s = Stroke::new(2.2, th.ink());
        clip.line_segment([c + Vec2::new(-5.0, -5.0), c + Vec2::new(5.0, 5.0)], s);
        clip.line_segment([c + Vec2::new(-5.0, 5.0), c + Vec2::new(5.0, -5.0)], s);
    }
    let (xn, yn) = (spec.x.label(), spec.y.label());
    let mut text = format!("Gaussian mixture, {} clusters (log-log):", m.k());
    for j in 0..m.k() {
        text += &format!("\n{}: {:.0} %   {xn} {:.1e}   {yn} {:.1e}", j + 1, m.weights[j] * 100.0, 10f64.powf(m.means[j][0]), 10f64.powf(m.means[j][1]));
    }
    text += &format!("\nAIC {:.0}   BIC {:.0}", m.aic(), m.bic());
    if let Some(o) = &g.one {
        text += &format!("   (1 cluster: AIC {:.0}, BIC {:.0})", o.aic(), o.bic());
    }
    text
}

/// A small circled (i) in the bottom right corner of the plot; the notes on the fits show when the pointer rests on it.
fn fit_info_icon(ui: &Ui, pa: &egui::Painter, plot: Rect, th: &Theme, salt: &str, text: String) {
    let c = Pos2::new(plot.max.x - 13.0, plot.max.y - 13.0);
    let resp = ui.interact(Rect::from_center_size(c, Vec2::splat(20.0)), ui.scope_id().with(("fit-info", salt)), Sense::hover());
    let col = if resp.hovered() { th.ink() } else { th.faint() };
    pa.circle_stroke(c, 6.5, Stroke::new(1.1, col));
    pa.text(c + Vec2::new(0.0, 0.3), Align2::CENTER_CENTER, "i", FontId::proportional(9.5), col);
    resp.on_hover_text(text);
}

pub struct ScatterSpec<'a> {
    pub x: &'a AxisCfg,
    pub y: &'a AxisCfg,
    pub zero_line: bool,
    pub diagonal: bool,
    pub conf: bool,
    pub connect: bool,
    /// Join the points in the order of their x values (a line plot) instead of file order.
    pub sort_x: bool,
    /// Draw the bent power law fitted to the points (log-log, whatever the axes are).
    pub fit: bool,
    /// Draw a Gaussian mixture fitted to the points (log-log) and colour the points by cluster.
    pub gmm: bool,
    /// The number of clusters of the mixture.
    pub gmm_k: usize,
    /// Non-magnetic SWIR 5-zone alteration criteria note (points already carry the zone colours when active).
    pub swir5: Option<&'a SwirLegend>,
    pub salt: &'a str,
}

pub fn scatter(ui: &mut Ui, rect: Rect, pts: &[Pt], spec: &ScatterSpec, size: f32, th: &Theme, view: &mut ZoomView) -> PlotOut {
    let xexp = scale_exp(spec.x.param, pts.iter().map(|p| p.vals[spec.x.param]));
    let yexp = scale_exp(spec.y.param, pts.iter().map(|p| p.vals[spec.y.param]));
    let (xs_, xh) = axis_values(pts, spec.x, if spec.x.log { 1.0 } else { 10f64.powi(-xexp) });
    let (ys_, yh) = axis_values(pts, spec.y, if spec.y.log { 1.0 } else { 10f64.powi(-yexp) });
    let mut ymap = std::collections::HashMap::new();
    for (i, v) in &ys_ {
        ymap.insert(*i, *v);
    }
    let xs: Vec<(usize, f64, f64)> = xs_.iter().filter_map(|(i, x)| ymap.get(i).map(|y| (*i, *x, *y))).collect();
    let (xsc, ysc) = (if spec.x.log { 1.0 } else { 10f64.powi(-xexp) }, if spec.y.log { 1.0 } else { 10f64.powi(-yexp) });
    let (xm, ym) = (axis_marks(spec.x, pts, xsc), axis_marks(spec.y, pts, ysc));
    let xr = axis_range(spec.x, &xs.iter().map(|v| v.1).chain(xm.iter().map(|m| m.at)).collect::<Vec<_>>(), xsc, 0.06);
    let yr = axis_range(spec.y, &xs.iter().map(|v| v.2).chain(ym.iter().map(|m| m.at)).collect::<Vec<_>>(), ysc, 0.06);
    // zoom and pan first, so that the axes are drawn for the range that is visible
    let plot0 = plot_rect(rect, spec.y.log);
    let resp = ui.interact(plot0, ui.scope_id().with(spec.salt), Sense::click_and_drag());
    handle_zoom(ui, &resp, plot0, view);
    let (xr, yr) = view.apply(xr, yr);
    let f = draw_axes(ui, rect, xr, yr, &axis_label(spec.x, xexp), &axis_label(spec.y, yexp), th, spec.x.log, spec.y.log);
    let pa = ui.painter_at(rect);
    if xh + yh > 0 {
        pa.text(Pos2::new(f.plot.max.x - 6.0, f.plot.min.y + 6.0), Align2::RIGHT_TOP, format!("{} values <= 0 not shown", xh + yh), FontId::proportional(11.0), th.faint());
    }
    let clip = ui.painter_at(f.plot);
    if spec.zero_line && !spec.y.log && yr.0 < 0.0 && yr.1 > 0.0 {
        clip.line_segment([f.to_screen(xr.0, 0.0), f.to_screen(xr.1, 0.0)], Stroke::new(1.2, th.line()));
    }
    ref_lines(&clip, &f, th, &xm, true);
    ref_lines(&clip, &f, th, &ym, false);
    // what the fits say, for the info icon in the corner
    let mut notes: Vec<String> = vec![];
    if spec.fit {
        // the pairs on the plot, as the values of the two parameters themselves
        let (xv, yv): (Vec<f64>, Vec<f64>) = xs.iter().map(|(i, _, _)| (pts[*i].vals[spec.x.param], pts[*i].vals[spec.y.param])).unzip();
        let fit = cached_fit(ui, spec.salt, &xv, &yv);
        notes.push(draw_fit(&pa, &f, fit.as_ref(), spec, &xv, (xsc, ysc)));
    }
    // the mixture's cluster of every point on the plot (by the point's index), when it is on
    let mut cluster: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    if spec.gmm {
        let (xv, yv): (Vec<f64>, Vec<f64>) = xs.iter().map(|(i, _, _)| (pts[*i].vals[spec.x.param], pts[*i].vals[spec.y.param])).unzip();
        let g = cached_gmm(ui, spec.salt, spec.gmm_k.clamp(2, CLUSTER_COL.len()), &xv, &yv);
        if let Some(g) = &g {
            for (&u, &l) in g.main.used.iter().zip(&g.main.labels) {
                cluster.insert(xs[u].0, l);
            }
        }
        notes.push(draw_gmm(&pa, &f, th, g.as_ref(), spec, (xsc, ysc)));
    }
    if let Some(sw) = spec.swir5 {
        notes.push(sw.note.clone());
    }
    if spec.diagonal {
        // y = x in data units: valid when both axes use the same transformation
        let (a, b) = (xr.0.max(yr.0), xr.1.min(yr.1));
        if b > a {
            clip.line_segment([f.to_screen(a, a), f.to_screen(b, b)], Stroke::new(1.2, th.faint()));
        }
    }
    if spec.connect {
        let mut order: Vec<&(usize, f64, f64)> = xs.iter().collect();
        if spec.sort_x {
            order.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        }
        let pts2: Vec<Pos2> = order.iter().map(|(_, x, y)| f.to_screen(*x, *y)).collect();
        if pts2.len() > 1 {
            clip.add(Shape::line(pts2, egui::epaint::PathStroke::new(1.0, th.faint())));
        }
    }
    let (live, done) = band(ui, &resp, "band");
    let swir_keys = if !spec.gmm { spec.swir5.and_then(|sw| legend_zone_keys(ui, &sw.items)) } else { None };
    let f_key = f_test_band_filter(ui);
    let mut inside: Vec<usize> = vec![];
    let hover = resp.hover_pos();
    let mut best: Option<(f32, usize)> = None;
    for pass in [false, true] {
        for (i, x, y) in xs.iter().filter(|(i, _, _)| pts[*i].selected == pass) {
            let s = f.to_screen(*x, *y);
            if spec.conf && !spec.y.log && (9..=11).contains(&spec.y.param) {
                let sd = pts[*i].sds[spec.y.param - 9] * 10f64.powi(-yexp);
                let (a, b) = (f.to_screen(*x, y - sd), f.to_screen(*x, y + sd));
                clip.line_segment([a, b], Stroke::new(1.0, th.line()));
            }
            let fails = fails_f_or_sub_f(&pts[*i], None);
            let fill = cluster.get(i).map(|&l| th.soft(CLUSTER_COL[l.min(CLUSTER_COL.len() - 1)])).or_else(|| pts[*i].color.map(|c| th.soft(c))).unwrap_or(th.accent);
            marker_ex(&clip, s, 2, size, fill, if fails { dashed_outline(th) } else { th.edge() }, 0.8, pts[*i].selected, fails, th.dark);
            if !swir_allows(spec.swir5, swir_keys.as_deref(), pts[*i].idx) || !f_test_allows(&pts[*i], f_key) {
                continue;
            }
            if let Some(b) = done {
                if b.contains(s) {
                    inside.push(pts[*i].idx);
                }
            }
            if let Some(h) = hover {
                let d = s.distance(h);
                if d < 9.0 && best.map_or(true, |b| d < b.0) {
                    best = Some((d, *i));
                }
            }
        }
    }
    let mut out = PlotOut::default();
    if let Some(l) = live {
        paint_band(ui, f.plot, l, th);
    }
    if done.is_some() {
        out.band = Some(inside);
    }
    if view.is_zoomed() {
        pa.text(Pos2::new(rect.max.x - 8.0, rect.max.y - 4.0), Align2::RIGHT_BOTTOM, zoom_view_badge(view), FontId::proportional(11.0), th.faint());
    }
    if xs.is_empty() {
        pa.text(f.plot.center(), Align2::CENTER_CENTER, "No specimens to show", FontId::proportional(13.0), th.faint());
    }
    if !notes.is_empty() {
        fit_info_icon(ui, &pa, f.plot, th, spec.salt, notes.join("\n\n"));
    }
    if let Some((_, i)) = best {
        let p = &pts[i];
        let show = |param: usize| if is_si(param) { format!("{:.3E}", p.vals[param]) } else { format!("{:.4}", p.vals[param]) };
        out.hover = Some(format!("{}   {} = {}   {} = {}", p.name, spec.x.label(), show(spec.x.param), spec.y.label(), show(spec.y.param)));
        // Alt + hover: the sub-specimen ID next to the marker, at once
        if ui.input(|i| i.modifiers.alt) {
            if let Some((_, x, y)) = xs.iter().find(|(k, _, _)| *k == i) {
                label_box(&pa, f.plot, f.to_screen(*x, *y), alt_label(p.name.clone(), p, None), th);
            }
        }
        if resp.clicked() {
            pick(ui, &mut out, p.idx);
        }
    }
    out
}

/// The rings of the polar plot: the Pj (or P) values to label (above 1) and the radius, in plot units (Pj - 1, or log10
/// of Pj when `log`), of the outer arc, which is the first ring at or beyond the largest value.
pub fn polar_scale(max_pj: f64, log: bool) -> (Vec<f64>, f64) {
    let max_pj = if max_pj.is_finite() { max_pj.max(1.0) } else { 1.0 };
    if log {
        const LADDER: [f64; 18] = [1.01, 1.02, 1.05, 1.1, 1.2, 1.5, 2.0, 3.0, 5.0, 10.0, 20.0, 30.0, 50.0, 100.0, 200.0, 500.0, 1000.0, 10000.0];
        let top = LADDER.iter().copied().find(|v| *v >= max_pj * (1.0 - 1e-9)).unwrap_or_else(|| 10f64.powf(max_pj.log10().ceil()));
        let rmax = top.log10();
        // rings from the corner outwards, none closer than 8 % of the radius to the one before (the outer ring stays)
        let mut ticks: Vec<f64> = vec![];
        let mut last = 0.0;
        for v in LADDER.iter().copied().filter(|v| *v <= top * (1.0 + 1e-9)) {
            if (v.log10() - last) / rmax >= 0.08 || (v - top).abs() < 1e-9 {
                if (v - top).abs() < 1e-9 && (v.log10() - last) / rmax < 0.08 {
                    ticks.pop();
                }
                ticks.push(v);
                last = v.log10();
            }
        }
        (ticks, rmax)
    } else {
        const STEPS: [f64; 14] = [0.01, 0.02, 0.05, 0.1, 0.2, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0];
        let range = (max_pj - 1.0).max(0.01);
        let step = STEPS.iter().copied().find(|s| range / s <= 8.0).unwrap_or(1000.0);
        let n = ((range / step) - 1e-9).ceil().max(1.0) as usize;
        ((1..=n).map(|k| 1.0 + k as f64 * step).collect(), n as f64 * step)
    }
}

/// Shared T versus P/Pj wedge. The projection takes T and the untransformed ratio.
pub fn polar_axes(ui: &mut Ui, rect: Rect, max_p: f64, pname: &str, log: bool, th: &Theme, salt: &str, view: &mut ZoomView) -> (Response, Pos2, impl Fn(f64, f64) -> Pos2) {
    let (ticks, rmax) = polar_scale(max_p, log);
    let rad = move |v: f64| if log { v.log10() } else { v - 1.0 };
    let pa = ui.painter_at(rect);
    let resp = ui.interact(rect, ui.scope_id().with(salt), Sense::click_and_drag());
    // the wedge: the T = 0 axis is horizontal, the corner on the left; room left for the Pj labels, right for the T = 0 label
    let (lm, rm, tm, bm) = (34.0f32, 96.0f32, 20.0f32, 20.0f32);
    let (aw, ah) = (rect.width() - lm - rm, rect.height() - tm - bm);
    let big = aw.min(ah / (2.0 * std::f32::consts::FRAC_1_SQRT_2)).max(30.0);
    let o0 = Pos2::new(rect.min.x + lm + (aw - big).max(0.0) / 2.0, rect.center().y);
    // zoom and pan (Ctrl + scroll about the pointer, scroll or middle-drag to pan, Esc resets) act on the box that holds
    // the wedge: `view` is the visible part of it as fractions, like the other plots
    let half = big * std::f32::consts::FRAC_1_SQRT_2;
    let full = Rect::from_min_max(Pos2::new(o0.x, o0.y - half), Pos2::new(o0.x + big, o0.y + half));
    handle_zoom(ui, &resp, full, view);
    let view = *view;
    let zoom = move |p: Pos2| -> Pos2 {
        let (u, v) = (((p.x - full.min.x) / full.width()) as f64, ((full.max.y - p.y) / full.height()) as f64);
        let (wx, wy) = ((view.x.1 - view.x.0).max(1e-9), (view.y.1 - view.y.0).max(1e-9));
        Pos2::new(full.min.x + (((u - view.x.0) / wx) as f32) * full.width(), full.max.y - (((v - view.y.0) / wy) as f32) * full.height())
    };
    let o = zoom(o0);
    let at = move |t: f64, r: f64| -> Pos2 {
        let (s, c) = (t * std::f64::consts::FRAC_PI_4).sin_cos();
        zoom(Pos2::new(o0.x + (r / rmax) as f32 * big * c as f32, o0.y - (r / rmax) as f32 * big * s as f32))
    };
    // more segments when zoomed in, so the rings stay round
    let seg = (40.0 / (view.x.1 - view.x.0).max(1e-3)).clamp(40.0, 600.0) as usize;
    let arc = |r: f64| -> Vec<Pos2> { (0..=seg).map(|k| at(-1.0 + 2.0 * k as f64 / seg as f64, r)).collect() };
    let grid = Stroke::new(1.0, th.faint().gamma_multiply(0.7));
    for t in &ticks {
        if (rad(*t) - rmax).abs() > 1e-9 {
            pa.add(Shape::line(arc(rad(*t)), grid));
        }
    }
    let frame = Stroke::new(1.2, th.line());
    pa.add(Shape::line(arc(rmax), frame));
    pa.line_segment([o, at(1.0, rmax)], frame);
    pa.line_segment([o, at(-1.0, rmax)], frame);
    // T = 0: the baseline
    pa.line_segment([o, at(0.0, rmax)], Stroke::new(1.8, th.ink()));
    // ticks on the arc at T = -1, -0.5, 0, 0.5, 1
    for t in [-1.0, -0.5, 0.0, 0.5, 1.0] {
        let (p, q) = (at(t, rmax), at(t, rmax * 1.0));
        let (s, c) = (t * std::f64::consts::FRAC_PI_4).sin_cos();
        let out = Vec2::new(c as f32, -s as f32) * 5.0;
        pa.line_segment([p, q + out], frame);
    }
    let f = FontId::proportional(11.0);
    // beside the ends of the arc, so they stay clear of the Pj labels along the lower edge
    pa.text(at(1.0, rmax) + Vec2::new(8.0, -2.0), Align2::LEFT_BOTTOM, "T = +1 (Oblate)", f.clone(), th.ink());
    pa.text(at(-1.0, rmax) + Vec2::new(8.0, 2.0), Align2::LEFT_TOP, "T = -1 (Prolate)", f.clone(), th.ink());
    pa.text(at(0.0, rmax) + Vec2::new(10.0, 0.0), Align2::LEFT_CENTER, "T = 0", f.clone(), th.ink());
    // the Pj values along the lower edge, 1 at the corner
    let label = |v: f64| if v < 10.0 { format!("{v:.2}") } else if v < 100.0 { format!("{v:.1}") } else { format!("{v:.0}") };
    pa.text(o + Vec2::new(-5.0, 3.0), Align2::RIGHT_TOP, label(1.0), f.clone(), th.faint());
    for t in &ticks {
        let q = at(-1.0, rad(*t));
        pa.text(q + Vec2::new(-5.0, 3.0), Align2::RIGHT_TOP, label(*t), f.clone(), th.faint());
    }
    pa.text(Pos2::new(rect.min.x + 8.0, rect.min.y + 6.0), Align2::LEFT_TOP, format!("T angle, {pname} radius{}", if log { " (log)" } else { "" }), f.clone(), th.faint());

    (resp, o + Vec2::new(big / 2.0, 0.0), move |t, v| at(t, rad(v)))
}

/// The T / Pj plot as it is usually shown in publications: a wedge of +-45 degrees, T as the angle (T = +1, oblate,
/// at the top end; T = -1, prolate, at the bottom end; T = 0 along the horizontal axis) and Pj (or P) as the radius
/// starting at 1 in the corner, linear or logarithmic.
pub fn polar(ui: &mut Ui, rect: Rect, pts: &[Pt], p_param: usize, log: bool, size: f32, th: &Theme, salt: &str, view: &mut ZoomView, swir5: Option<&SwirLegend>) -> PlotOut {
    let pname = if p_param == 3 { "P" } else { "Pj" };
    // (index, T, Pj): both have to be defined
    let vals: Vec<(usize, f64, f64)> = pts
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let (t, v) = (p.vals[5], p.vals[p_param]);
            (t.is_finite() && v.is_finite() && v > 0.0).then(|| (i, t.clamp(-1.0, 1.0), v.max(1.0)))
        })
        .collect();
    let pa = ui.painter_at(rect);
    let (resp, centre, position) = polar_axes(ui, rect, vals.iter().map(|v| v.2).fold(1.0, f64::max), pname, log, th, salt, view);
    let (live, done) = band(ui, &resp, "band");
    let swir_keys = swir5.and_then(|sw| legend_zone_keys(ui, &sw.items));
    let f_key = f_test_band_filter(ui);
    let hover = resp.hover_pos();
    let mut inside: Vec<usize> = vec![];
    let mut best: Option<(f32, usize, Pos2)> = None;
    for pass in [false, true] {
        for (i, t, v) in vals.iter().filter(|(i, _, _)| pts[*i].selected == pass) {
            let s = position(*t, *v);
            let fails = fails_f_or_sub_f(&pts[*i], None);
            marker_ex(&pa, s, 2, size, pts[*i].color.map(|c| th.soft(c)).unwrap_or(th.accent), if fails { dashed_outline(th) } else { th.edge() }, 0.8, pts[*i].selected, fails, th.dark);
            if !swir_allows(swir5, swir_keys.as_deref(), pts[*i].idx) || !f_test_allows(&pts[*i], f_key) {
                continue;
            }
            if let Some(b) = done {
                if b.contains(s) {
                    inside.push(pts[*i].idx);
                }
            }
            if let Some(h) = hover {
                let d = s.distance(h);
                if d < 9.0 && best.map_or(true, |b| d < b.0) {
                    best = Some((d, *i, s));
                }
            }
        }
    }
    let mut out = PlotOut::default();
    if let Some(l) = live {
        paint_band(ui, rect, l, th);
    }
    if done.is_some() {
        out.band = Some(inside);
    }
    if view.is_zoomed() {
        pa.text(Pos2::new(rect.max.x - 8.0, rect.max.y - 4.0), Align2::RIGHT_BOTTOM, zoom_view_badge(view), FontId::proportional(11.0), th.faint());
    }
    if vals.is_empty() {
        pa.text(centre, Align2::CENTER_CENTER, "No specimens to show", FontId::proportional(13.0), th.faint());
    }
    if let Some(sw) = swir5 {
        fit_info_icon(ui, &pa, rect, th, salt, sw.note.clone());
    }
    if let Some((_, i, s)) = best {
        let p = &pts[i];
        out.hover = Some(format!("{}   T = {:.4}   {} = {:.4}", p.name, p.vals[5], pname, p.vals[p_param]));
        if ui.input(|i| i.modifiers.alt) {
            label_box(&pa, rect, s, alt_label(p.name.clone(), p, None), th);
        }
        if resp.clicked() {
            pick(ui, &mut out, p.idx);
        }
    }
    out
}

/// Which plot the top right pane draws.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum XyKind {
    Histogram,
    Scatter,
    Line,
    Bar,
    Box,
}

impl XyKind {
    pub const ALL: [XyKind; 5] = [XyKind::Histogram, XyKind::Scatter, XyKind::Line, XyKind::Bar, XyKind::Box];

    pub fn name(self) -> &'static str {
        match self {
            XyKind::Histogram => "Histogram (N vs parameter)",
            XyKind::Scatter => "Scatter plot",
            XyKind::Line => "Line plot",
            XyKind::Bar => "Bar plot (mean of Y per class of X)",
            XyKind::Box => "Box plot (Y per class of X)",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            XyKind::Histogram => "Histogram",
            XyKind::Scatter => "Scatter",
            XyKind::Line => "Line",
            XyKind::Bar => "Bar",
            XyKind::Box => "Box",
        }
    }
}

/// How a bar or box plot forms its groups.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GroupBy {
    /// Equal classes of the X parameter.
    Classes,
    /// One group per sample (the specimen name without its sub-specimen part, ZZ01 for ZZ01-A1).
    Sample,
}

/// Bar plot (mean and SD of Y) or box plot (quartiles, whiskers at 1.5 IQR, outliers) of Y per group: classes of X,
/// or one group per sample.
pub fn binned_plot(ui: &mut Ui, rect: Rect, pts: &[Pt], kind: XyKind, x: &AxisCfg, y: &AxisCfg, bins: usize, group: GroupBy, th: &Theme, view: &mut ZoomView, salt: &str) -> PlotOut {
    let xexp = scale_exp(x.param, pts.iter().map(|p| p.vals[x.param]));
    let yexp = scale_exp(y.param, pts.iter().map(|p| p.vals[y.param]));
    let (xscale, yscale) = (if x.log { 1.0 } else { 10f64.powi(-xexp) }, if y.log { 1.0 } else { 10f64.powi(-yexp) });
    let (xs_, _) = axis_values(pts, x, xscale);
    let (ys_, _) = axis_values(pts, y, yscale);
    let ymap: std::collections::HashMap<usize, f64> = ys_.into_iter().collect();
    let data: Vec<(usize, f64, f64)> = xs_.iter().filter_map(|(i, xv)| ymap.get(i).map(|yv| (*i, *xv, *yv))).collect();
    let by_sample = group == GroupBy::Sample;
    let xm = if by_sample { vec![] } else { axis_marks(x, pts, xscale) };
    let ym = axis_marks(y, pts, yscale);
    let mut labels: Vec<String> = vec![];
    let (xlo, xhi, nb, mut groups): (f64, f64, usize, Vec<Vec<f64>>) = if by_sample {
        // one group per sample, in the order a person reads the names
        let mut map: Vec<(String, Vec<f64>)> = vec![];
        for (i, _, yv) in &data {
            let sample = ams_core::recombine::split_id(&pts[*i].name).0;
            match map.iter_mut().find(|(n, _)| *n == sample) {
                Some((_, v)) => v.push(*yv),
                None => map.push((sample, vec![*yv])),
            }
        }
        map.sort_by(|a, b| ams_core::recombine::natural_cmp(&a.0, &b.0));
        let n = map.len().max(1);
        labels = map.iter().map(|(n, _)| n.clone()).collect();
        (0.0, n as f64, n, map.into_iter().map(|(_, v)| v).collect())
    } else {
        let (a, b) = axis_range(x, &data.iter().map(|v| v.1).chain(xm.iter().map(|m| m.at)).collect::<Vec<_>>(), xscale, 0.0);
        let (lo, hi) = if (b - a).abs() < 1e-30 { (a - 0.5, b + 0.5) } else { (a, b) };
        let nb = bins.clamp(1, 60);
        let w = (hi - lo) / nb as f64;
        let mut g: Vec<Vec<f64>> = vec![vec![]; nb];
        for (_, xv, yv) in &data {
            if *xv < lo || *xv > hi {
                continue;
            }
            g[(((xv - lo) / w).floor() as usize).min(nb - 1)].push(*yv);
        }
        (lo, hi, nb, g)
    };
    let w = (xhi - xlo) / nb as f64;
    for g in &mut groups {
        g.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    }
    let quant = |g: &[f64], q: f64| -> f64 {
        let pos = q * (g.len() - 1) as f64;
        let (i, fr) = (pos.floor() as usize, pos - pos.floor());
        if i + 1 < g.len() { g[i] * (1.0 - fr) + g[i + 1] * fr } else { g[i] }
    };
    let mean_sd = |g: &[f64]| -> (f64, f64) {
        let m = g.iter().sum::<f64>() / g.len() as f64;
        let sd = if g.len() > 1 { (g.iter().map(|v| (v - m).powi(2)).sum::<f64>() / (g.len() - 1) as f64).sqrt() } else { 0.0 };
        (m, sd)
    };
    // the Y range that holds everything that is drawn
    let mut ext: Vec<f64> = vec![];
    for g in groups.iter().filter(|g| !g.is_empty()) {
        if kind == XyKind::Bar {
            let (m, sd) = mean_sd(g);
            ext.extend([m - sd, m + sd, 0.0]);
        } else {
            ext.extend([g[0], g[g.len() - 1]]);
        }
    }
    ext.extend(ym.iter().map(|m| m.at));
    let yr = if y.auto || ext.is_empty() { range_of(ext.iter().copied(), 0.08) } else { axis_range(y, &[], yscale, 0.0) };
    let plot0 = plot_rect(rect, y.log);
    let resp = ui.interact(plot0, ui.scope_id().with(salt), Sense::click_and_drag());
    handle_zoom(ui, &resp, plot0, view);
    let (xr, yr) = view.apply((xlo, xhi), yr);
    let xlabel = if by_sample { "Sample (specimen name)".to_string() } else { axis_label(x, xexp) };
    let f = draw_axes_ex(ui, rect, xr, yr, &xlabel, &axis_label(y, yexp), th, x.log && !by_sample, y.log, by_sample);
    let pa = ui.painter_at(f.plot);
    let mut out = PlotOut::default();
    let hover = resp.hover_pos();
    let base = f.to_screen(xr.0, 0.0_f64.clamp_safe(yr.0, yr.1)).y;
    if by_sample {
        // the sample names under their groups (every other one when they would touch)
        let outer = ui.painter_at(rect);
        let step_px = f.to_screen(1.0, 0.0).x - f.to_screen(0.0, 0.0).x;
        let skip = ((62.0 / step_px.max(1.0)).ceil() as usize).max(1);
        for (b, l) in labels.iter().enumerate() {
            let cx = f.to_screen(b as f64 + 0.5, 0.0).x;
            if b % skip == 0 && cx > f.plot.min.x && cx < f.plot.max.x {
                outer.text(Pos2::new(cx, f.plot.max.y + 6.0), Align2::CENTER_TOP, l, FontId::proportional(11.0), th.ink());
            }
        }
    }
    for (b, g) in groups.iter().enumerate() {
        if g.is_empty() {
            continue;
        }
        let (x0, x1) = (xlo + b as f64 * w, xlo + (b + 1) as f64 * w);
        let pad = w * 0.12;
        let (sl, sr) = (f.to_screen(x0 + pad, 0.0).x, f.to_screen(x1 - pad, 0.0).x);
        let mid = (sl + sr) / 2.0;
        let fill = th.accent.gamma_multiply(0.75);
        let stroke = Stroke::new(1.2, th.line());
        let info;
        if kind == XyKind::Bar {
            let (m, sd) = mean_sd(g);
            let top = f.to_screen(x0, m).y;
            let r = Rect::from_min_max(Pos2::new(sl, top.min(base)), Pos2::new(sr, top.max(base)));
            pa.rect_filled(r, 0.0, fill);
            pa.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Inside);
            let (a, c) = (f.to_screen(x0, m - sd).y, f.to_screen(x0, m + sd).y);
            pa.line_segment([Pos2::new(mid, a), Pos2::new(mid, c)], stroke);
            for yy in [a, c] {
                pa.line_segment([Pos2::new(mid - 4.0, yy), Pos2::new(mid + 4.0, yy)], stroke);
            }
            info = if by_sample { format!("{}: N = {}   mean = {:.4}   SD = {:.4}", labels.get(b).cloned().unwrap_or_default(), g.len(), m / yscale, sd / yscale) } else { format!("{} {:.3} to {:.3}: N = {}   mean = {:.4}   SD = {:.4}", x.label(), x0 / xscale, x1 / xscale, g.len(), m / yscale, sd / yscale) };
        } else {
            let (q1, med, q3) = (quant(g, 0.25), quant(g, 0.5), quant(g, 0.75));
            let iqr = q3 - q1;
            let lo_w = g.iter().copied().find(|v| *v >= q1 - 1.5 * iqr).unwrap_or(g[0]);
            let hi_w = g.iter().rev().copied().find(|v| *v <= q3 + 1.5 * iqr).unwrap_or(g[g.len() - 1]);
            let r = Rect::from_min_max(Pos2::new(sl, f.to_screen(x0, q3).y), Pos2::new(sr, f.to_screen(x0, q1).y));
            pa.rect_filled(r, 0.0, fill);
            pa.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Inside);
            pa.line_segment([Pos2::new(sl, f.to_screen(x0, med).y), Pos2::new(sr, f.to_screen(x0, med).y)], Stroke::new(2.0, th.ink()));
            pa.line_segment([Pos2::new(mid, f.to_screen(x0, q3).y), Pos2::new(mid, f.to_screen(x0, hi_w).y)], stroke);
            pa.line_segment([Pos2::new(mid, f.to_screen(x0, q1).y), Pos2::new(mid, f.to_screen(x0, lo_w).y)], stroke);
            for v in [lo_w, hi_w] {
                pa.line_segment([Pos2::new(mid - 5.0, f.to_screen(x0, v).y), Pos2::new(mid + 5.0, f.to_screen(x0, v).y)], stroke);
            }
            for v in g.iter().filter(|v| **v < lo_w || **v > hi_w) {
                pa.circle_stroke(Pos2::new(mid, f.to_screen(x0, *v).y), 2.5, Stroke::new(1.0, th.line()));
            }
            let head = if by_sample { labels.get(b).cloned().unwrap_or_default() } else { format!("{} {:.3} to {:.3}", x.label(), x0 / xscale, x1 / xscale) };
            info = format!("{head}: N = {}   median = {:.4}   Q1 = {:.4}   Q3 = {:.4}   min = {:.4}   max = {:.4}", g.len(), med / yscale, q1 / yscale, q3 / yscale, g[0] / yscale, g[g.len() - 1] / yscale);
        }
        if hover.map_or(false, |h| h.x >= f.to_screen(x0, 0.0).x && h.x <= f.to_screen(x1, 0.0).x && f.plot.contains(h)) {
            out.hover = Some(info);
        }
    }
    ref_lines(&pa, &f, th, &xm, true);
    ref_lines(&pa, &f, th, &ym, false);
    if view.is_zoomed() {
        ui.painter_at(rect).text(Pos2::new(rect.max.x - 8.0, rect.max.y - 4.0), Align2::RIGHT_BOTTOM, zoom_view_badge(view), FontId::proportional(11.0), th.faint());
    }
    if data.is_empty() {
        pa.text(f.plot.center(), Align2::CENTER_CENTER, "No specimens to show", FontId::proportional(13.0), th.faint());
    }
    out
}

/// Zoom and pan of the stereonet (Ctrl + scroll zooms about the pointer, middle-drag or scroll pans, Esc resets).
#[derive(Clone, Copy, PartialEq)]
pub struct NetView {
    pub zoom: f32,
    /// Shift of the net centre from the middle of the plot, in points.
    pub off: Vec2,
}

impl Default for NetView {
    fn default() -> Self {
        NetView { zoom: 1.0, off: Vec2::ZERO }
    }
}

impl NetView {
    pub const MAX_ZOOM: f32 = 60.0;

    pub fn is_zoomed(&self) -> bool {
        self.zoom > 1.0001 || self.off.length_sq() > 0.25
    }

    pub fn reset(&mut self) {
        *self = NetView::default();
    }

    /// Zooms by `factor`, keeping the point `p` (in screen coordinates) where it is.
    fn zoom_about(&mut self, rect: Rect, p: Pos2, factor: f32) {
        let new = (self.zoom * factor).clamp(1.0, Self::MAX_ZOOM);
        if factor < 1.0 && new <= 1.0001 {
            self.reset();
            return;
        }
        let k = new / self.zoom;
        let centre = rect.center();
        let c_old = centre + self.off;
        let c_new = p - (p - c_old) * k;
        self.zoom = new;
        self.off = c_new - centre;
        self.clamp(rect);
    }

    /// Keeps the net from being pushed completely out of the plot.
    fn clamp(&mut self, rect: Rect) {
        let r = base_radius(rect) * self.zoom;
        self.off.x = self.off.x.clamp_safe(-r, r);
        self.off.y = self.off.y.clamp_safe(-r, r);
    }
}

fn base_radius(rect: Rect) -> f32 {
    (rect.width().min(rect.height()) / 2.0 - 26.0).max(20.0)
}

/// Centre and radius of the net drawn by [`stereonet`] inside `rect` for a zoom / pan state.
pub fn net_geometry(rect: Rect, view: &NetView) -> (Pos2, f32) {
    (rect.center() + view.off, base_radius(rect) * view.zoom)
}

#[cfg(test)]
mod polar_tests {
    use super::*;

    #[test]
    fn the_rings_cover_the_largest_value() {
        let (ticks, rmax) = polar_scale(1.79, false);
        assert!(ticks.len() >= 4 && ticks.len() <= 9, "{ticks:?}");
        assert!((rmax - (ticks.last().unwrap() - 1.0)).abs() < 1e-9 && rmax >= 0.79);
        // a nearly isotropic specimen still gets a few rings
        let (t, r) = polar_scale(1.04, false);
        assert!(t.len() >= 2 && r >= 0.04, "{t:?} {r}");
        // logarithmic: rings at round Pj values, the outer one at or beyond the maximum
        let (t, r) = polar_scale(3.06, true);
        assert!(t.contains(&2.0) && t.contains(&3.0) && (r - 5f64.log10()).abs() < 1e-9, "{t:?} {r}");
        // a wide range does not crowd the corner: rings keep their distance
        let (t, r) = polar_scale(1500.0, true);
        assert!(t.windows(2).all(|w| (w[1].log10() - w[0].log10()) / r >= 0.079) && *t.last().unwrap() == 10000.0, "{t:?}");
        // nothing defined: no panic, one ring
        let (t, r) = polar_scale(f64::NAN, false);
        assert!(!t.is_empty() && r > 0.0);
    }
}

#[cfg(test)]
mod plane_tests {
    use super::*;

    #[test]
    fn a_vertical_north_south_plane_is_the_ns_diameter() {
        // dip direction 90, dip 90: strike 0 (north), the great circle is the vertical diameter
        let c = plane_circle(90.0, 90.0);
        assert!(c.iter().all(|(x, _)| x.abs() < 1e-9));
        assert!((c[0].1.abs() - 1.0).abs() < 1e-9 && (c[180].1.abs() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn a_flat_plane_is_the_rim_and_the_steepest_point_is_at_the_dip_direction() {
        assert!(plane_circle(0.0, 0.0).iter().all(|(x, y)| ((x * x + y * y).sqrt() - 1.0).abs() < 1e-9));
        let c = plane_circle(135.0, 40.0);
        let (x, y) = project(135.0, 40.0);
        assert!((c[90].0 - x).abs() < 1e-9 && (c[90].1 - y).abs() < 1e-9);
        // every point of the circle lies in the lower hemisphere net
        assert!(c.iter().all(|(x, y)| (x * x + y * y).sqrt() <= 1.0 + 1e-9));
    }

    #[test]
    fn the_label_sits_at_the_northern_rim_end_or_the_eastern_for_an_east_west_plane() {
        // dip direction 90, dip 60: strike north-south, ends at N and S: the label goes north
        let (x, y) = plane_label_end(90.0, 60.0);
        assert!(y > 0.99 && x.abs() < 1e-6);
        // dip direction 0, dip 40: strikes east-west, ends at E and W: east
        let (x, y) = plane_label_end(0.0, 40.0);
        assert!(x > 0.99 && y.abs() < 1e-6);
        // the point is on the rim
        let (x, y) = plane_label_end(200.0, 35.0);
        assert!(((x * x + y * y).sqrt() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_nearest_point_on_a_line_is_found() {
        let l = [Pos2::new(0.0, 0.0), Pos2::new(10.0, 0.0), Pos2::new(10.0, 10.0)];
        let (d, q) = nearest_on_line(&l, Pos2::new(4.0, 3.0)).unwrap();
        assert!((d - 3.0).abs() < 1e-5 && (q.x - 4.0).abs() < 1e-5);
        let (d, _) = nearest_on_line(&l, Pos2::new(13.0, 5.0)).unwrap();
        assert!((d - 3.0).abs() < 1e-5);
    }

    #[test]
    fn ctrl_scroll_zooms_the_polar_plot_and_the_markers_move_with_it() {
        let ctx = egui::Context::default();
        let th = Theme { dark: true, k_colors: [Color32::RED, Color32::GREEN, Color32::BLUE], accent: Color32::LIGHT_BLUE };
        let mut vals = [f64::NAN; N_PARAMS];
        vals[5] = 0.4; // T
        vals[4] = 1.3; // Pj
        vals[3] = 1.3;
        let pts = vec![Pt { idx: 0, name: "A1".into(), di: [(0.0, 0.0); 3], vals, sds: [0.0; 3], selected: false, color: None }];
        let rect = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(400.0, 300.0));
        let mut view = ZoomView::default();
        let run = |events: Vec<egui::Event>, view: &mut ZoomView| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(500.0, 400.0))), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                polar(ui, rect, &pts, 4, false, 6.0, &th, "polar-test", view, None);
            });
            out.textures_delta.clear();
        };
        // the pointer over the plot, then a zoom event (Ctrl + scroll or a pinch)
        run(vec![egui::Event::PointerMoved(Pos2::new(120.0, 160.0))], &mut view);
        assert!(!view.is_zoomed());
        run(vec![egui::Event::PointerMoved(Pos2::new(120.0, 160.0)), egui::Event::Zoom(2.0)], &mut view);
        assert!(view.is_zoomed(), "{view:?}");
        assert!(view.x.1 - view.x.0 < 0.9);
        view.reset();
        assert!(!view.is_zoomed());
    }

    /// A rubber band over the whole net with the keys 1 / 2 / 3 held takes only the K1 markers of those classes.
    #[test]
    fn keys_1_2_3_limit_a_rubber_band_to_one_k1_class() {
        let th = Theme { dark: false, k_colors: [Color32::RED, Color32::GREEN, Color32::BLUE], accent: Color32::LIGHT_BLUE };
        let pt = |idx: usize, k1: (f64, f64)| Pt { idx, name: format!("A{idx}"), di: [k1, (90.0, 0.0), (0.0, 90.0)], vals: [f64::NAN; N_PARAMS], sds: [0.0; 3], selected: false, color: None };
        let pts = vec![pt(0, (0.0, 5.0)), pt(1, (60.0, 5.0)), pt(2, (0.0, 60.0)), pt(3, (200.0, 20.0))];
        let classes = vec![K1Class::Cluster, K1Class::InPlane, K1Class::OffPlane, K1Class::Unresolved];
        let rect = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(400.0, 400.0));
        let band_with = |keys: &[Key]| -> Option<Vec<usize>> {
            let ctx = egui::Context::default();
            let mut view = NetView::default();
            let opts = StereoOpts { show: [true; 3], size: 5.0, data: true, caption: false, legend: false, connect: false, foliation: false, planes: vec![], k1_class: Some(classes.clone()), swir5: None };
            let (a, b) = (Pos2::new(56.0, 14.0), Pos2::new(382.0, 352.0));
            let key_ev = |k: Key, pressed: bool| egui::Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
            let mut frames: Vec<Vec<egui::Event>> = vec![keys.iter().map(|&k| key_ev(k, true)).chain([egui::Event::PointerMoved(a)]).collect()];
            frames.push(vec![egui::Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
            for t in 1..=6 {
                frames.push(vec![egui::Event::PointerMoved(a + (b - a) * (t as f32 / 6.0))]);
            }
            frames.push(vec![egui::Event::PointerButton { pos: b, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
            let mut band = None;
            for (k, ev) in frames.into_iter().enumerate() {
                let input = egui::RawInput { screen_rect: Some(rect), events: ev, time: Some(k as f64 * 0.05), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    let o = stereonet(ui, rect, &pts, &opts, &th, "GEO", &mut view);
                    if o.band.is_some() {
                        band = o.band;
                    }
                });
                out.textures_delta.clear();
            }
            band.map(|mut v| {
                v.sort();
                v
            })
        };
        assert_eq!(band_with(&[]), Some(vec![0, 1, 2, 3]));
        assert_eq!(band_with(&[Key::Num2]), Some(vec![1]));
        assert_eq!(band_with(&[Key::Num1, Key::Num3]), Some(vec![0, 2]));
        // the class of an unresolved K1 is never taken
        assert_eq!(band_with(&[Key::Num1, Key::Num2, Key::Num3]), Some(vec![0, 1, 2]));
        // off-foliation outline stays distinct from the yellow/orange selection highlight in both themes
        for dark in [false, true] {
            let (_, out, _) = k1_class_style(K1Class::OffPlane, Color32::RED, dark).unwrap();
            assert!(out.b() > out.r(), "expected cool cyan outline, got {out:?}");
        }
    }

    /// Key 4 held: a rubber band takes only the cubes that fail F12 (a recorded F12 below the critical value).
    #[test]
    fn key_4_limits_a_rubber_band_to_the_f12_failures() {
        let th = Theme { dark: false, k_colors: [Color32::RED, Color32::GREEN, Color32::BLUE], accent: Color32::LIGHT_BLUE };
        let pt = |idx: usize, f12: f64| {
            let mut vals = [f64::NAN; N_PARAMS];
            vals[FTEST_F12] = f12;
            Pt { idx, name: format!("A{idx}"), di: [((idx * 70) as f64, 10.0), (90.0, 0.0), (0.0, 90.0)], vals, sds: [0.0; 3], selected: false, color: None }
        };
        // 1 and 3 fail; 0 passes; 2 has no F-test recorded
        let pts = vec![pt(0, 12.0), pt(1, 1.5), pt(2, 0.0), pt(3, 3.0)];
        let rect = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(400.0, 400.0));
        let band_with = |keys: &[Key]| -> Option<Vec<usize>> {
            let ctx = egui::Context::default();
            let mut view = NetView::default();
            let opts = StereoOpts { show: [true; 3], size: 5.0, data: true, caption: false, legend: false, connect: false, foliation: false, planes: vec![], k1_class: None, swir5: None };
            let (a, b) = (Pos2::new(56.0, 14.0), Pos2::new(382.0, 352.0));
            let key_ev = |k: Key, pressed: bool| egui::Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
            let mut frames: Vec<Vec<egui::Event>> = vec![keys.iter().map(|&k| key_ev(k, true)).chain([egui::Event::PointerMoved(a)]).collect()];
            frames.push(vec![egui::Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
            for t in 1..=6 {
                frames.push(vec![egui::Event::PointerMoved(a + (b - a) * (t as f32 / 6.0))]);
            }
            frames.push(vec![egui::Event::PointerButton { pos: b, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
            let mut band = None;
            for (k, ev) in frames.into_iter().enumerate() {
                let input = egui::RawInput { screen_rect: Some(rect), events: ev, time: Some(k as f64 * 0.05), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    let o = stereonet(ui, rect, &pts, &opts, &th, "GEO", &mut view);
                    if o.band.is_some() {
                        band = o.band;
                    }
                });
                out.textures_delta.clear();
            }
            band.map(|mut v| {
                v.sort();
                v
            })
        };
        assert_eq!(band_with(&[]), Some(vec![0, 1, 2, 3]));
        assert_eq!(band_with(&[Key::Num4]), Some(vec![1, 3]));
    }

    #[test]
    fn the_net_note_counts_the_blank_shapes_by_cause_and_the_f12_failures() {
        let pt = |km: f64, t: f64, f12: f64| {
            let mut vals = [f64::NAN; N_PARAMS];
            vals[0] = km;
            vals[5] = t;
            vals[FTEST_F12] = f12;
            Pt { idx: 0, name: "A1".into(), di: [(0.0, 0.0); 3], vals, sds: [0.0; 3], selected: false, color: None }
        };
        let pts = vec![pt(1e-3, 0.2, 10.0), pt(1e-6, f64::NAN, 1.0), pt(-1e-6, f64::NAN, 2.0), pt(2e-6, f64::NAN, 9.0)];
        let s = net_note(&pts);
        assert!(s.contains("Not shown in the other plots (n=3)") && s.contains("(n=2): one principal") && s.contains("Km \u{2264} 0 (n=1)"), "{s}");
        assert!(s.contains("F12 fails (n=2)"), "{s}");
        assert!(net_note(&pts[..1]).starts_with("Every cube shown (n=1)"));
    }

    fn kp_pt(idx: usize, kp: f64) -> Pt {
        let mut vals = [f64::NAN; N_PARAMS];
        vals[KPRIME] = kp;
        vals[0] = 1e-3;
        Pt { idx, name: format!("A{idx}"), di: [(0.0, 0.0); 3], vals, sds: [0.0; 3], selected: false, color: None }
    }

    #[test]
    fn the_k_prime_axis_names_the_minerals_near_the_data_and_is_scaled_in_si() {
        let pts = vec![kp_pt(0, 1.2e-5), kp_pt(1, 3.5e-5)];
        let lin = AxisCfg::new(KPRIME);
        // a magnetite-bearing rock: the two nearest minerals below the data, none above it
        let m = mineral_marks(&lin, &pts, 1e5);
        assert_eq!(m.iter().map(|m| m.0).collect::<Vec<_>>(), vec!["Biotite", "Pyroxene"]);
        assert!((m[0].2 - 4.96e-8 * 1e5).abs() < 1e-12, "linear position is in the printed unit");
        let mut log = AxisCfg::new(KPRIME);
        log.log = true;
        assert!((mineral_marks(&log, &pts, 1.0)[1].2 - 1.21e-7f64.log10()).abs() < 1e-12);
        // only the K' axis gets them
        assert!(mineral_marks(&AxisCfg::new(4), &pts, 1.0).is_empty() && mineral_marks(&AxisCfg::new(0), &pts, 1.0).is_empty());
        assert_eq!(scale_exp(KPRIME, pts.iter().map(|p| p.vals[KPRIME])), -5);
        assert_eq!(axis_label(&lin, -5), "K' [E-05 SI]");
        assert_eq!(axis_label(&log, 0), "K' [SI]");
    }

    #[test]
    fn plots_with_k_prime_on_an_axis_draw_without_trouble() {
        let ctx = egui::Context::default();
        let th = Theme { dark: true, k_colors: [Color32::RED, Color32::GREEN, Color32::BLUE], accent: Color32::LIGHT_BLUE };
        let pts = vec![kp_pt(0, 1.2e-5), kp_pt(1, 3.5e-5), kp_pt(2, 8e-6)];
        let rect = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(400.0, 300.0));
        for log in [false, true] {
            let (mut k, mut km) = (AxisCfg::new(KPRIME), AxisCfg::new(0));
            k.log = log;
            km.log = log;
            let mut view = ZoomView::default();
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(500.0, 400.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let spec = ScatterSpec { x: &km, y: &k, zero_line: false, diagonal: false, conf: false, connect: false, sort_x: false, fit: false, gmm: false, gmm_k: 2, swir5: None, salt: "kp-s" };
                scatter(ui, rect, &pts, &spec, 6.0, &th, &mut view);
                let spec = ScatterSpec { x: &k, y: &km, zero_line: false, diagonal: false, conf: false, connect: false, sort_x: false, fit: false, gmm: false, gmm_k: 2, swir5: None, salt: "kp-s2" };
                scatter(ui, rect, &pts, &spec, 6.0, &th, &mut view);
                histogram(ui, rect, &pts, 10, &k, &th, "kp-h");
                binned_plot(ui, rect, &pts, XyKind::Bar, &km, &k, 5, GroupBy::Classes, &th, &mut view, "kp-b");
                binned_plot(ui, rect, &pts, XyKind::Bar, &k, &km, 5, GroupBy::Classes, &th, &mut view, "kp-b2");
            });
            out.textures_delta.clear();
        }
    }

    #[test]
    fn the_fit_option_draws_the_curve_and_is_kept_between_frames() {
        let ctx = egui::Context::default();
        let th = Theme { dark: true, k_colors: [Color32::RED, Color32::GREEN, Color32::BLUE], accent: Color32::LIGHT_BLUE };
        // F against Km: about Km^2.5 up to 3e-4, then flat
        let mut seed = 5u64;
        let mut pts = vec![];
        for i in 0..120 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let lx = -5.0 + 3.5 * ((seed >> 11) as f64 / (1u64 << 53) as f64);
            let ly = (5.2 + 2.5 * (lx + 3.5)).min(5.2);
            let mut vals = [f64::NAN; N_PARAMS];
            vals[0] = 10f64.powf(lx);
            vals[18] = 10f64.powf(ly);
            pts.push(Pt { idx: i, name: format!("A{i}"), di: [(0.0, 0.0); 3], vals, sds: [0.0; 3], selected: false, color: None });
        }
        let rect = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(500.0, 360.0));
        let (x, y) = (AxisCfg::new(0), AxisCfg::new(18));
        let mut ylog = AxisCfg::new(18);
        ylog.log = true;
        for (yc, fit) in [(&y, true), (&ylog, true), (&y, false)] {
            let mut view = ZoomView::default();
            for _ in 0..2 {
                let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 450.0))), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    let spec = ScatterSpec { x: &x, y: yc, zero_line: false, diagonal: false, conf: false, connect: false, sort_x: false, fit, gmm: fit, gmm_k: 2, swir5: None, salt: "fit-s" };
                    scatter(ui, rect, &pts, &spec, 6.0, &th, &mut view);
                });
                out.textures_delta.clear();
            }
        }
        // the fit itself, from the same values
        let (xv, yv): (Vec<f64>, Vec<f64>) = pts.iter().map(|p| (p.vals[0], p.vals[18])).unzip();
        let f = ams_core::curvefit::bent_power_law(&xv, &yv).unwrap();
        assert!(f.bent() && (f.s1 - 2.5).abs() < 0.2 && f.s2.abs() < 0.2, "{f:?}");
    }

    #[test]
    fn swir5_legend_and_info_draw_on_scatter_polar_and_stereonet() {
        let ctx = egui::Context::default();
        let th = Theme { dark: true, k_colors: [Color32::RED, Color32::GREEN, Color32::BLUE], accent: Color32::LIGHT_BLUE };
        let pts = vec![kp_pt(0, 1.2e-5), kp_pt(1, 3.5e-5)];
        let sw = SwirLegend {
            items: ams_core::alteration::SwirZone::ALL.into_iter().map(|z| (z, 1)).collect(),
            zones: vec![],
            note: "SWIR 5-zone criteria".into(),
        };
        let rect = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(500.0, 360.0));
        let (x, y) = (AxisCfg::new(0), AxisCfg::new(4));
        let mut view = ZoomView::default();
        let mut net_view = NetView::default();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 450.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            swir_legend_bar(ui, Rect::from_min_size(Pos2::new(10.0, 380.0), Vec2::new(500.0, 26.0)), &sw.items, &th);
            let spec = ScatterSpec { x: &x, y: &y, zero_line: false, diagonal: false, conf: false, connect: false, sort_x: false, fit: false, gmm: false, gmm_k: 2, swir5: Some(&sw), salt: "sw-s" };
            scatter(ui, rect, &pts, &spec, 6.0, &th, &mut view);
            polar(ui, rect, &pts, 4, false, 6.0, &th, "sw-p", &mut view, Some(&sw));
            let opts = StereoOpts { show: [true; 3], size: 5.0, data: true, caption: false, legend: true, connect: false, foliation: false, planes: vec![], k1_class: None, swir5: Some(sw.clone()) };
            stereonet(ui, rect, &pts, &opts, &th, "GEO", &mut net_view);
        });
        out.textures_delta.clear();
    }

    #[test]
    fn swir5_number_keys_limit_selection_by_legend_order_across_panes() {
        use ams_core::alteration::SwirZone;
        let th = Theme { dark: false, k_colors: [Color32::RED, Color32::GREEN, Color32::BLUE], accent: Color32::LIGHT_BLUE };
        let zones = vec![
            Some(SwirZone::Unaltered),
            Some(SwirZone::LeastAltered),
            Some(SwirZone::WeakPhyllic),
            Some(SwirZone::IlliteRich),
            Some(SwirZone::MuscoviteRich),
            Some(SwirZone::PyriteQuartzCore),
            None,
        ];
        let pts: Vec<Pt> = (0..7)
            .map(|idx| {
                let mut vals = [f64::NAN; N_PARAMS];
                vals[0] = 1e-4 * (idx + 1) as f64;
                vals[4] = 1.05 + 0.05 * idx as f64;
                vals[5] = -0.5 + 0.2 * idx as f64;
                vals[FTEST_F12] = 10.0; // passes F12 so Key::Num4 tests SWIR zone 4, not F12
                Pt { idx, name: format!("A{idx}"), di: [((idx * 45) as f64, 15.0), (90.0, 0.0), (0.0, 90.0)], vals, sds: [0.0; 3], selected: false, color: None }
            })
            .collect();
        let rect = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(400.0, 400.0));
        let (x, y) = (AxisCfg::new(0), AxisCfg::new(4));

        // 1. Default order: 1 = Unaltered (idx 0), 3 = WeakPhyllic (idx 2), 4 = IlliteRich (idx 3), 5 = MuscoviteRich (idx 4), 6 = PyriteQuartzCore (idx 5)
        let sw_default = SwirLegend {
            items: SwirZone::ALL.into_iter().map(|z| (z, 1)).collect(),
            zones: zones.clone(),
            note: String::new(),
        };
        // 2. Reversed order: 1 = PyriteQuartzCore (idx 5), 6 = Unaltered (idx 0)
        let mut rev_items = sw_default.items.clone();
        rev_items.reverse();
        let sw_rev = SwirLegend { items: rev_items, zones: zones.clone(), note: String::new() };

        let band_with = |kind: u8, sw: &SwirLegend, keys: &[Key]| -> Option<Vec<usize>> {
            let ctx = egui::Context::default();
            let mut sview = NetView::default();
            let mut zview = ZoomView::default();
            let opts = StereoOpts { show: [true; 3], size: 5.0, data: true, caption: false, legend: false, connect: false, foliation: false, planes: vec![], k1_class: None, swir5: Some(sw.clone()) };
            let (a, b) = (Pos2::new(56.0, 14.0), Pos2::new(382.0, 352.0));
            let key_ev = |k: Key, pressed: bool| egui::Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
            let mut frames: Vec<Vec<egui::Event>> = vec![keys.iter().map(|&k| key_ev(k, true)).chain([egui::Event::PointerMoved(a)]).collect()];
            frames.push(vec![egui::Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
            for t in 1..=6 {
                frames.push(vec![egui::Event::PointerMoved(a + (b - a) * (t as f32 / 6.0))]);
            }
            frames.push(vec![egui::Event::PointerButton { pos: b, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
            let mut band = None;
            for (k, ev) in frames.into_iter().enumerate() {
                let input = egui::RawInput { screen_rect: Some(rect), events: ev, time: Some(k as f64 * 0.05), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    let o = match kind {
                        0 => stereonet(ui, rect, &pts, &opts, &th, "GEO", &mut sview),
                        1 => {
                            let spec = ScatterSpec { x: &x, y: &y, zero_line: false, diagonal: false, conf: false, connect: false, sort_x: false, fit: false, gmm: false, gmm_k: 2, swir5: Some(sw), salt: "swk-s" };
                            scatter(ui, rect, &pts, &spec, 6.0, &th, &mut zview)
                        }
                        _ => polar(ui, rect, &pts, 4, false, 6.0, &th, "swk-p", &mut zview, Some(sw)),
                    };
                    if o.band.is_some() {
                        band = o.band;
                    }
                });
                out.textures_delta.clear();
            }
            band.map(|mut v| {
                v.sort();
                v
            })
        };

        for kind in [0u8, 1, 2] {
            assert_eq!(band_with(kind, &sw_default, &[]), Some(vec![0, 1, 2, 3, 4, 5, 6]), "kind={kind}");
            assert_eq!(band_with(kind, &sw_default, &[Key::Num1]), Some(vec![0]), "kind={kind}");
            assert_eq!(band_with(kind, &sw_default, &[Key::Num3]), Some(vec![2]), "kind={kind} key 3");
            assert_eq!(band_with(kind, &sw_default, &[Key::Num6]), Some(vec![5]), "kind={kind} key 6");
            assert_eq!(band_with(kind, &sw_default, &[Key::Num2, Key::Num4]), Some(vec![1, 3]), "kind={kind} union");
            assert_eq!(band_with(kind, &sw_rev, &[Key::Num1]), Some(vec![5]), "reversed key 1 kind={kind}");
            assert_eq!(band_with(kind, &sw_rev, &[Key::Num6]), Some(vec![0]), "reversed key 6 kind={kind}");
        }
    }

    #[test]
    fn f_and_sub_f_failures_give_dashed_outlines_and_extra_alt_tooltip_line() {
        let mk = |f: f64, f12: f64, f23: f64| {
            let mut vals = [f64::NAN; N_PARAMS];
            vals[0] = 1e-3;
            vals[4] = 1.25;
            vals[5] = 0.2;
            vals[FTEST_F] = f;
            vals[FTEST_F12] = f12;
            vals[FTEST_F23] = f23;
            Pt { idx: 0, name: "A1".into(), di: [(0.0, 90.0), (0.0, 0.0), (90.0, 0.0)], vals, sds: [0.0; 3], selected: false, color: None }
        };

        // 0 = unrecorded F-tests: never treated as a failure
        let unrecorded = mk(0.0, 0.0, 0.0);
        assert!(!fails_f_or_sub_f(&unrecorded, None));
        assert_eq!(ftest_failure_reason(&unrecorded, None), None);
        assert_eq!(alt_label("A1  K1".into(), &unrecorded, Some(0)), "A1  K1");

        // All passing
        let ok = mk(12.0, 6.0, 7.0);
        assert!(!fails_f_or_sub_f(&ok, None));
        assert!(!fails_f_or_sub_f(&ok, Some(0)));
        assert!(!fails_f_or_sub_f(&ok, Some(1)));
        assert!(!fails_f_or_sub_f(&ok, Some(2)));

        // Oblate: F12 fails, F and F23 pass -> K1 and K2 fail, K3 passes; specimen-level (None) fails
        let f12_fail = mk(12.0, 1.5, 7.0);
        assert!(fails_f_or_sub_f(&f12_fail, Some(0)));
        assert!(fails_f_or_sub_f(&f12_fail, Some(1)));
        assert!(!fails_f_or_sub_f(&f12_fail, Some(2)));
        assert!(fails_f_or_sub_f(&f12_fail, None));
        let lbl = alt_label("A1  K1".into(), &f12_fail, Some(0));
        let lines: Vec<&str> = lbl.lines().collect();
        assert_eq!(lines.len(), 2, "{lbl:?}");
        assert_eq!(lines[0], "A1  K1");
        assert!(lines[1].contains("F12") && lines[1].contains("3.8853"), "{lines:?}");

        // Prolate: F23 fails -> K2 and K3 fail, K1 passes
        let f23_fail = mk(12.0, 6.0, 2.2);
        assert!(!fails_f_or_sub_f(&f23_fail, Some(0)));
        assert!(fails_f_or_sub_f(&f23_fail, Some(1)));
        assert!(fails_f_or_sub_f(&f23_fail, Some(2)));

        // Overall F fails -> all axes and specimen fail, showing both F and any failing sub-F
        let f_fail = mk(2.1, 1.5, 8.0);
        assert!(fails_f_or_sub_f(&f_fail, Some(0)));
        assert!(fails_f_or_sub_f(&f_fail, Some(1)));
        assert!(fails_f_or_sub_f(&f_fail, Some(2)));
        let r = ftest_failure_reason(&f_fail, None).unwrap();
        assert!(r.contains("F: 2.10 < 3.4817") && r.contains("F12: 1.50 < 3.8853") && !r.contains("F23"), "{r}");

        // Render stereonet, scatter, and polar with Alt + hover on a failing marker, verifying dashed segments + 2-line tooltip
        let th = Theme { dark: true, k_colors: [Color32::RED, Color32::GREEN, Color32::BLUE], accent: Color32::LIGHT_BLUE };
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 400.0));
        let pts = vec![f_fail];
        let mut sview = NetView::default();
        let (c, _) = net_geometry(rect, &sview); // K1 at (0, 90) projects to net centre c
        let opts = StereoOpts { show: [true; 3], size: 5.0, data: true, caption: false, legend: false, connect: false, foliation: false, planes: vec![], k1_class: None, swir5: None };
        let ctx = egui::Context::default();
        let alt_ev = egui::Event::ModifiersChanged(Modifiers::ALT);
        let ev = vec![alt_ev.clone(), egui::Event::PointerMoved(c)];
        // two frames so egui registers pointer hover cleanly
        let mut out1 = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), events: ev.clone(), ..Default::default() }, |ui| {
            stereonet(ui, rect, &pts, &opts, &th, "GEO", &mut sview);
        });
        out1.textures_delta.clear();
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), events: ev, ..Default::default() }, |ui| {
            stereonet(ui, rect, &pts, &opts, &th, "GEO", &mut sview);
        });
        fn collect_shapes<'a>(s: &'a egui::epaint::Shape, out: &mut Vec<&'a egui::epaint::Shape>) {
            out.push(s);
            if let egui::epaint::Shape::Vec(v) = s {
                for x in v {
                    collect_shapes(x, out);
                }
            }
        }
        let mut flat = vec![];
        for cs in &out.shapes {
            collect_shapes(&cs.shape, &mut flat);
        }
        out.textures_delta.clear();
        let texts: Vec<String> = flat
            .iter()
            .filter_map(|s| match s {
                egui::epaint::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect();
        let has_text = texts.iter().any(|s| s.starts_with("A1  K1\n") && s.contains("F: 2.10 < 3.4817"));
        assert!(has_text, "expected two-line Alt+hover tooltip on stereonet, got texts={texts:?}");
        let dashed_segments = flat.iter().filter(|s| matches!(s, egui::epaint::Shape::LineSegment { .. })).count();
        assert!(dashed_segments >= 8, "expected dashed outline segments for failing markers, got {dashed_segments}");

        // Scatter & polar: verify dashed circles and two-line Alt+hover tooltip
        let (x, y) = (AxisCfg::new(0), AxisCfg::new(4));
        let mut zview = ZoomView::default();
        let spec = ScatterSpec { x: &x, y: &y, zero_line: false, diagonal: false, conf: false, connect: false, sort_x: false, fit: false, gmm: false, gmm_k: 2, swir5: None, salt: "ft-s" };
        let mut s_out1 = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), events: vec![alt_ev.clone()], ..Default::default() }, |ui| {
            scatter(ui, rect, &pts, &spec, 6.0, &th, &mut zview);
        });
        let mut s_flat = vec![];
        for cs in &s_out1.shapes {
            collect_shapes(&cs.shape, &mut s_flat);
        }
        s_out1.textures_delta.clear();
        let scatter_center = s_flat.iter().find_map(|s| match s {
            egui::epaint::Shape::Circle(c) if c.fill != th.canvas() && c.radius > 3.0 => Some(c.center),
            _ => None,
        }).expect("scatter marker circle");
        let mut s_out2 = ctx.run_ui(
            egui::RawInput { screen_rect: Some(rect), events: vec![alt_ev.clone(), egui::Event::PointerMoved(scatter_center)], ..Default::default() },
            |ui| {
                scatter(ui, rect, &pts, &spec, 6.0, &th, &mut zview);
            },
        );
        let mut s_flat2 = vec![];
        for cs in &s_out2.shapes {
            collect_shapes(&cs.shape, &mut s_flat2);
        }
        s_out2.textures_delta.clear();
        let s_texts: Vec<String> = s_flat2.iter().filter_map(|s| match s { egui::epaint::Shape::Text(t) => Some(t.galley.text().to_string()), _ => None }).collect();
        assert!(s_texts.iter().any(|t| t.starts_with("A1\n") && t.contains("F: 2.10 < 3.4817")), "scatter texts={s_texts:?}");

        let mut pview = ZoomView::default();
        let mut p_out1 = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), events: vec![alt_ev.clone()], ..Default::default() }, |ui| {
            polar(ui, rect, &pts, 4, false, 6.0, &th, "ft-p", &mut pview, None);
        });
        let mut p_flat = vec![];
        for cs in &p_out1.shapes {
            collect_shapes(&cs.shape, &mut p_flat);
        }
        p_out1.textures_delta.clear();
        let polar_center = p_flat.iter().find_map(|s| match s {
            egui::epaint::Shape::Circle(c) if c.fill != th.canvas() && c.radius > 3.0 => Some(c.center),
            _ => None,
        }).expect("polar marker circle");
        let mut p_out2 = ctx.run_ui(
            egui::RawInput { screen_rect: Some(rect), events: vec![alt_ev, egui::Event::PointerMoved(polar_center)], ..Default::default() },
            |ui| {
                polar(ui, rect, &pts, 4, false, 6.0, &th, "ft-p", &mut pview, None);
            },
        );
        let mut p_flat2 = vec![];
        for cs in &p_out2.shapes {
            collect_shapes(&cs.shape, &mut p_flat2);
        }
        p_out2.textures_delta.clear();
        let p_texts: Vec<String> = p_flat2.iter().filter_map(|s| match s { egui::epaint::Shape::Text(t) => Some(t.galley.text().to_string()), _ => None }).collect();
        assert!(p_texts.iter().any(|t| t.starts_with("A1\n") && t.contains("F: 2.10 < 3.4817")), "polar texts={p_texts:?}");
    }

    /// Holding F selects F-test passing cubes across stereonet, scatter, and polar; holding F + Shift selects F-test failing cubes
    /// (without Shift accidentally restricting the stereonet to K3-only).
    #[test]
    fn f_key_and_f_shift_filter_rubber_band_across_all_plots() {
        let th = Theme { dark: false, k_colors: [Color32::RED, Color32::GREEN, Color32::BLUE], accent: Color32::LIGHT_BLUE };
        let mk = |idx: usize, f: f64, k1_dec: f64| {
            let mut vals = [f64::NAN; N_PARAMS];
            vals[0] = 1e-4 * (idx + 1) as f64;
            vals[4] = 1.1 + 0.05 * idx as f64;
            vals[5] = -0.3 + 0.2 * idx as f64;
            vals[FTEST_F] = f;
            // K1 near horizontal (inside band), K3 vertical at center vs rim, to ensure F+Shift doesn't act as K3-only
            Pt { idx, name: format!("A{idx}"), di: [(k1_dec, 10.0), (k1_dec + 90.0, 0.0), (0.0, 85.0)], vals, sds: [0.0; 3], selected: false, color: None }
        };
        // 0: pass, 1: fail, 2: pass, 3: fail, 4: unrecorded (F=0)
        let pts = vec![mk(0, 12.0, 0.0), mk(1, 2.0, 45.0), mk(2, 5.0, 90.0), mk(3, 1.2, 135.0), mk(4, 0.0, 180.0)];
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 400.0));
        let (x, y) = (AxisCfg::new(0), AxisCfg::new(4));

        let band_with = |kind: u8, hold_f: bool, shift: bool, a: Pos2, b: Pos2| -> Option<Vec<usize>> {
            let ctx = egui::Context::default();
            let mut sview = NetView::default();
            let mut zview = ZoomView::default();
            let opts = StereoOpts { show: [true; 3], size: 5.0, data: true, caption: false, legend: false, connect: false, foliation: false, planes: vec![], k1_class: None, swir5: None };
            let mods = if shift { Modifiers::SHIFT } else { Modifiers::NONE };
            let f_ev = |pressed: bool| egui::Event::Key { key: Key::F, physical_key: None, pressed, repeat: false, modifiers: mods };
            let mut first = vec![egui::Event::ModifiersChanged(mods), egui::Event::PointerMoved(a)];
            if hold_f {
                first.push(f_ev(true));
            }
            let mut frames: Vec<Vec<egui::Event>> = vec![first];
            frames.push(vec![egui::Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: true, modifiers: mods }]);
            for t in 1..=6 {
                frames.push(vec![egui::Event::PointerMoved(a + (b - a) * (t as f32 / 6.0))]);
            }
            frames.push(vec![egui::Event::PointerButton { pos: b, button: egui::PointerButton::Primary, pressed: false, modifiers: mods }]);
            let mut band = None;
            for (k, ev) in frames.into_iter().enumerate() {
                let input = egui::RawInput { screen_rect: Some(rect), events: ev, time: Some(k as f64 * 0.05), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    let o = match kind {
                        0 => stereonet(ui, rect, &pts, &opts, &th, "GEO", &mut sview),
                        1 => {
                            let spec = ScatterSpec { x: &x, y: &y, zero_line: false, diagonal: false, conf: false, connect: false, sort_x: false, fit: false, gmm: false, gmm_k: 2, swir5: None, salt: "fk-s" };
                            scatter(ui, rect, &pts, &spec, 6.0, &th, &mut zview)
                        }
                        _ => polar(ui, rect, &pts, 4, false, 6.0, &th, "fk-p", &mut zview, None),
                    };
                    if o.band.is_some() {
                        band = o.band;
                    }
                });
                out.textures_delta.clear();
            }
            band.map(|mut v| {
                v.sort();
                v
            })
        };

        let (a_all, b_all) = (Pos2::new(56.0, 14.0), Pos2::new(382.0, 352.0));
        for kind in [0u8, 1, 2] {
            assert_eq!(band_with(kind, false, false, a_all, b_all), Some(vec![0, 1, 2, 3, 4]), "all kind={kind}");
            assert_eq!(band_with(kind, true, false, a_all, b_all), Some(vec![0, 2]), "F pass kind={kind}");
            assert_eq!(band_with(kind, true, true, a_all, b_all), Some(vec![1, 3]), "F+Shift fail kind={kind}");
        }
        // On the stereonet, dragging only over K1 in the NE quadrant (excluding K3 near center) with F+Shift must still select failing cube 1
        assert_eq!(band_with(0, true, true, Pos2::new(205.0, 10.0), Pos2::new(390.0, 185.0)), Some(vec![1]));
    }

    #[test]
    fn phase_angle_axis_draws_hrouda_2022_threshold_line_across_all_2d_plots() {
        use ams_core::params::PHASE_ANGLE;
        fn collect_shapes<'a>(s: &'a egui::epaint::Shape, out: &mut Vec<&'a egui::epaint::Shape>) {
            out.push(s);
            if let egui::epaint::Shape::Vec(v) = s {
                for x in v {
                    collect_shapes(x, out);
                }
            }
        }
        let mk = |idx: usize, pa: f64| {
            let mut vals = [f64::NAN; N_PARAMS];
            vals[0] = 1e-4 * (idx + 1) as f64;
            vals[PHASE_ANGLE] = pa;
            Pt { idx, name: format!("A{idx}"), di: [(0.0, 0.0); 3], vals, sds: [0.0; 3], selected: false, color: None }
        };
        let rect = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(420.0, 320.0));
        let p_rect = plot_rect(rect, false);
        let pa_ax = AxisCfg::new(PHASE_ANGLE);
        let km_ax = AxisCfg::new(0);

        let render = |draw: &mut dyn FnMut(&mut Ui)| -> (Vec<(Pos2, Rect, String)>, Vec<(Pos2, Pos2, Color32)>) {
            let ctx = egui::Context::default();
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(500.0, 400.0))), ..Default::default() }, draw);
            let mut flat = vec![];
            for cs in &out.shapes {
                collect_shapes(&cs.shape, &mut flat);
            }
            out.textures_delta.clear();
            let texts = flat
                .iter()
                .filter_map(|s| match s {
                    egui::epaint::Shape::Text(t) => Some((t.pos, Rect::from_min_size(t.pos, t.galley.size()), t.galley.text().to_string())),
                    _ => None,
                })
                .collect();
            let segs = flat
                .iter()
                .filter_map(|s| match s {
                    egui::epaint::Shape::LineSegment { points, stroke } => Some((points[0], points[1], stroke.color)),
                    _ => None,
                })
                .collect();
            (texts, segs)
        };

        let check_threshold = |name: &str, texts: &[(Pos2, Rect, String)], segs: &[(Pos2, Pos2, Color32)], th: &Theme, vertical: bool| {
            let (_, box_r, _) = texts
                .iter()
                .find(|(_, _, t)| t == "1° (Hrouda 2022)")
                .unwrap_or_else(|| panic!("{name}: missing 1° (Hrouda 2022) label in {:?}", texts.iter().map(|x| &x.2).collect::<Vec<_>>()));
            assert!(
                box_r.min.x >= p_rect.min.x && box_r.max.x <= p_rect.max.x && box_r.min.y >= p_rect.min.y && box_r.max.y <= p_rect.max.y,
                "{name}: label {box_r:?} outside plot {p_rect:?}"
            );
            let n_dashed = segs
                .iter()
                .filter(|(a, b, c)| {
                    *c == th.line()
                        && p_rect.expand(1.0).contains(*a)
                        && p_rect.expand(1.0).contains(*b)
                        && if vertical { (a.x - b.x).abs() < 0.1 && (a.y - b.y).abs() > 1.0 } else { (a.y - b.y).abs() < 0.1 && (a.x - b.x).abs() > 1.0 }
                })
                .count();
            assert!(n_dashed >= 5, "{name}: expected dashed threshold segments, got {n_dashed}");
        };

        // Test strictly below 1, straddling 1, and strictly above 1 across both themes
        for (tag, vals) in [("below", [0.2, 0.5, 0.7]), ("across", [0.3, 1.4, 4.8]), ("above", [1.8, 3.1, 5.5])] {
            let pts = vec![mk(0, vals[0]), mk(1, vals[1]), mk(2, vals[2])];
            for dark in [false, true] {
                let th = Theme { dark, k_colors: [Color32::RED, Color32::GREEN, Color32::BLUE], accent: Color32::LIGHT_BLUE };

                let (t, s) = render(&mut |ui| {
                    histogram(ui, rect, &pts, 8, &pa_ax, &th, "pa-h");
                });
                check_threshold(&format!("histogram {tag} dark={dark}"), &t, &s, &th, true);

                let mut v1 = ZoomView::default();
                let (t, s) = render(&mut |ui| {
                    let spec = ScatterSpec { x: &km_ax, y: &pa_ax, zero_line: false, diagonal: false, conf: false, connect: false, sort_x: false, fit: false, gmm: false, gmm_k: 2, swir5: None, salt: "pa-sy" };
                    scatter(ui, rect, &pts, &spec, 6.0, &th, &mut v1);
                });
                check_threshold(&format!("scatter Y {tag} dark={dark}"), &t, &s, &th, false);

                let mut v2 = ZoomView::default();
                let (t, s) = render(&mut |ui| {
                    let spec = ScatterSpec { x: &pa_ax, y: &km_ax, zero_line: false, diagonal: false, conf: false, connect: true, sort_x: true, fit: false, gmm: false, gmm_k: 2, swir5: None, salt: "pa-lx" };
                    scatter(ui, rect, &pts, &spec, 6.0, &th, &mut v2);
                });
                check_threshold(&format!("line X {tag} dark={dark}"), &t, &s, &th, true);

                let mut v3 = ZoomView::default();
                let (t, s) = render(&mut |ui| {
                    binned_plot(ui, rect, &pts, XyKind::Bar, &km_ax, &pa_ax, 3, GroupBy::Sample, &th, &mut v3, "pa-by");
                });
                check_threshold(&format!("bar Y {tag} dark={dark}"), &t, &s, &th, false);

                let mut v4 = ZoomView::default();
                let (t, s) = render(&mut |ui| {
                    binned_plot(ui, rect, &pts, XyKind::Box, &pa_ax, &km_ax, 3, GroupBy::Classes, &th, &mut v4, "pa-bx");
                });
                check_threshold(&format!("box X {tag} dark={dark}"), &t, &s, &th, true);

                // When grouped by sample, X is specimen names rather than Phase_Angle*, so no threshold line is drawn for X
                let mut v5 = ZoomView::default();
                let (t, _) = render(&mut |ui| {
                    binned_plot(ui, rect, &pts, XyKind::Bar, &pa_ax, &km_ax, 3, GroupBy::Sample, &th, &mut v5, "pa-bsx");
                });
                assert!(!t.iter().any(|(_, _, txt)| txt == "1° (Hrouda 2022)"), "bar Sample X {tag} dark={dark}");
            }
        }
    }

    #[test]
    fn selected_markers_preserve_fill_and_draw_ring() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(420.0, 420.0));
        let solid_yellow = Color32::from_rgb(255, 235, 0);
        let k_colors = [Color32::from_rgb(215, 45, 45), Color32::from_rgb(35, 165, 65), Color32::from_rgb(40, 105, 220)];
        let mut vals = [f64::NAN; N_PARAMS];
        vals[0] = 1.0;
        vals[4] = 1.2;
        vals[5] = 0.2;
        let pts = vec![Pt {
            idx: 0,
            name: "S1".into(),
            di: [(0.0, 45.0), (90.0, 30.0), (180.0, 20.0)],
            vals,
            sds: [0.0; 3],
            selected: true,
            color: None,
        }];

        fn collect(s: &Shape, out: &mut Vec<Shape>) {
            match s {
                Shape::Vec(v) => v.iter().for_each(|c| collect(c, out)),
                other => out.push(other.clone()),
            }
        }

        let check = |name: &str, shapes: &[egui::epaint::ClippedShape], dark: bool, expected_rings: usize, expect_k_fills: bool| {
            let mut flat = Vec::new();
            for cs in shapes {
                collect(&cs.shape, &mut flat);
            }
            let ring_col = if dark { SEL_RING_DARK } else { SEL_RING_LIGHT };
            let rings = flat
                .iter()
                .filter(|s| matches!(s, Shape::Circle(c) if c.stroke.color == ring_col && c.radius > 5.0))
                .count();
            assert!(rings >= expected_rings, "{name} dark={dark}: expected >= {expected_rings} ring(s), got {rings}");
            let has_solid_yellow = flat.iter().any(|s| match s {
                Shape::Circle(c) => c.fill == solid_yellow,
                Shape::Rect(r) => r.fill == solid_yellow,
                Shape::Path(p) => p.fill == solid_yellow,
                _ => false,
            });
            assert!(!has_solid_yellow, "{name} dark={dark}: selected marker must not be filled solid yellow");
            if expect_k_fills {
                let has_k1 = flat.iter().any(|s| matches!(s, Shape::Rect(r) if r.fill == k_colors[0]));
                let has_k2 = flat.iter().any(|s| matches!(s, Shape::Path(p) if p.fill == k_colors[1]));
                let has_k3 = flat.iter().any(|s| matches!(s, Shape::Circle(c) if c.fill == k_colors[2]));
                assert!(has_k1 && has_k2 && has_k3, "{name} dark={dark}: K1/K2/K3 fills must be preserved");
            }
        };

        for dark in [false, true] {
            let th = Theme { dark, k_colors, accent: Color32::LIGHT_BLUE };
            let opts = StereoOpts {
                show: [true; 3],
                size: 5.0,
                data: true,
                caption: false,
                legend: false,
                connect: false,
                foliation: false,
                planes: vec![],
                k1_class: None,
                swir5: None,
            };
            let mut sv = NetView::default();
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ui| {
                stereonet(ui, rect, &pts, &opts, &th, "GEO", &mut sv);
            });
            out.textures_delta.clear();
            check("stereonet", &out.shapes, dark, 3, true);

            let mut zv = ZoomView::default();
            let x_ax = AxisCfg::new(0);
            let y_ax = AxisCfg::new(4);
            let spec = ScatterSpec { x: &x_ax, y: &y_ax, zero_line: false, diagonal: false, conf: false, connect: false, sort_x: false, fit: false, gmm: false, gmm_k: 2, swir5: None, salt: "ring-sc" };
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ui| {
                scatter(ui, rect, &pts, &spec, 5.0, &th, &mut zv);
            });
            out.textures_delta.clear();
            check("scatter", &out.shapes, dark, 1, false);

            let mut pv = ZoomView::default();
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ui| {
                polar(ui, rect, &pts, 4, false, 5.0, &th, "ring-pl", &mut pv, None);
            });
            out.textures_delta.clear();
            check("polar", &out.shapes, dark, 1, false);
        }
    }
}
