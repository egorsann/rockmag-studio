#![allow(dead_code)]
//! Drawing of the diagrams: spherical projection (Wulff / Lambert), Zijderveld diagram, module and
//! susceptibility plots, the XYZ projections. Immediate mode with the egui painter.

use arm_core::dir::*;
use crate::util::SafeClamp;
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Proj {
    Wulff,
    Lambert,
}

impl Proj {
    pub fn label(self) -> &'static str {
        match self {
            Proj::Wulff => "(Wulff)",
            Proj::Lambert => "(Schmidt)",
        }
    }
}

/// Colours of a plot, following the theme.
#[derive(Clone, Copy)]
pub struct Pal {
    pub dark: bool,
    pub bg: Color32,
    pub fg: Color32,
    pub weak: Color32,
    pub grid: Color32,
    pub data: Color32,
    pub horiz: Color32,
    pub vert: Color32,
    pub sel: Color32,
    pub fit: Color32,
    pub saved: Color32,
    pub mx: Color32,
    pub my: Color32,
    pub mz: Color32,
}

impl Pal {
    pub fn new(dark: bool) -> Pal {
        if dark {
            Pal {
                dark,
                bg: Color32::from_rgb(0x11, 0x13, 0x17),
                fg: Color32::from_rgb(0xd9, 0xdc, 0xe1),
                weak: Color32::from_rgb(0x8a, 0x90, 0x9c),
                grid: Color32::from_rgb(0x3a, 0x3f, 0x4a),
                data: Color32::from_rgb(0xe6, 0xe8, 0xec),
                horiz: Color32::from_rgb(0x6a, 0x9c, 0xff),
                vert: Color32::from_rgb(0x4c, 0xc8, 0x6a),
                sel: Color32::from_rgb(0xff, 0x55, 0x55),
                fit: Color32::from_rgb(0xff, 0x9a, 0x2e),
                saved: Color32::from_rgb(0xe0, 0x5c, 0xe0),
                mx: Color32::from_rgb(0xe0, 0x5c, 0xe0),
                my: Color32::from_rgb(0x4c, 0xc8, 0x6a),
                mz: Color32::from_rgb(0x6a, 0x9c, 0xff),
            }
        } else {
            Pal {
                dark,
                bg: Color32::WHITE,
                fg: Color32::from_rgb(0x20, 0x22, 0x26),
                weak: Color32::from_gray(120),
                grid: Color32::from_gray(200),
                data: Color32::BLACK,
                horiz: Color32::from_rgb(0x1f, 0x3c, 0xa8),
                vert: Color32::from_rgb(0x2e, 0xa8, 0x3c),
                sel: Color32::from_rgb(0xe0, 0x10, 0x10),
                fit: Color32::from_rgb(0xff, 0x80, 0x00),
                saved: Color32::from_rgb(0xc0, 0x20, 0xc0),
                mx: Color32::from_rgb(0xc0, 0x40, 0xc0),
                my: Color32::from_rgb(0x2e, 0xa8, 0x3c),
                mz: Color32::from_rgb(0x1f, 0x3c, 0xa8),
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Marker {
    Circle,
    Square,
    Triangle,
    Diamond,
}

/// A marker; `filled = false` draws it open (upper hemisphere in a spherical projection).
/// The rubber-band rectangle of a drag select (AMS Studio basic), drawn over whatever is inside `r`.
pub fn band_rect(p: &Painter, r: Rect, col: Color32) {
    p.rect_stroke(r, 0.0, Stroke::new(1.0, col), egui::StrokeKind::Middle);
}

/// A small label box next to a marker (Alt + hover), kept inside `bounds` (ported from AMS Studio).
pub fn label_box(p: &Painter, bounds: Rect, at: Pos2, text: String, pal: &Pal) {
    let galley = p.layout_no_wrap(text, egui::FontId::proportional(12.5), pal.fg);
    let size = galley.size() + Vec2::new(12.0, 6.0);
    let mut pos = at + Vec2::new(11.0, -size.y - 6.0);
    pos.x = pos.x.min(bounds.max.x - size.x - 2.0).max(bounds.min.x + 2.0);
    pos.y = pos.y.max(bounds.min.y + 2.0).min(bounds.max.y - size.y - 2.0);
    let r = Rect::from_min_size(pos, size);
    p.rect(r, 4.0, pal.bg.gamma_multiply(0.92), Stroke::new(1.0, pal.weak), egui::StrokeKind::Inside);
    p.galley(pos + Vec2::new(6.0, 3.0), galley, pal.fg);
    p.circle_stroke(at, 7.5, Stroke::new(1.6, pal.sel));
}

pub fn marker(p: &Painter, c: Pos2, r: f32, m: Marker, col: Color32, filled: bool, bg: Color32, sel: bool) {
    marker_with_outline(p, c, r, m, col, filled, bg, sel, if sel { Color32::from_rgb(255, 140, 0) } else { col }, if sel { 2.6 } else { 1.3 });
}

pub fn marker_with_outline(p: &Painter, c: Pos2, r: f32, m: Marker, col: Color32, filled: bool, bg: Color32, sel: bool, outline: Color32, outline_width: f32) {
    // a selected marker is filled bright yellow with a wider orange border (the AMS Studio scheme)
    let (r, fill) = if sel {
        (r * 1.35, Color32::from_rgb(255, 235, 0))
    } else {
        (r, if filled { col } else { bg })
    };
    let st = Stroke::new(outline_width, outline);
    match m {
        Marker::Circle => {
            p.circle(c, r, fill, st);
        }
        Marker::Square => {
            let rr = Rect::from_center_size(c, Vec2::splat(r * 1.8));
            p.rect(rr, 0.0, fill, st, egui::StrokeKind::Middle);
        }
        Marker::Triangle => {
            let pts = vec![Pos2::new(c.x, c.y - r * 1.15), Pos2::new(c.x + r * 1.05, c.y + r * 0.75), Pos2::new(c.x - r * 1.05, c.y + r * 0.75)];
            p.add(Shape::convex_polygon(pts, fill, st));
        }
        Marker::Diamond => {
            let pts = vec![Pos2::new(c.x, c.y - r * 1.3), Pos2::new(c.x + r * 1.1, c.y), Pos2::new(c.x, c.y + r * 1.3), Pos2::new(c.x - r * 1.1, c.y)];
            p.add(Shape::convex_polygon(pts, fill, st));
        }
    }
}

pub fn cross(p: &Painter, c: Pos2, r: f32, col: Color32) {
    let st = Stroke::new(1.4, col);
    p.line_segment([Pos2::new(c.x - r, c.y), Pos2::new(c.x + r, c.y)], st);
    p.line_segment([Pos2::new(c.x, c.y - r), Pos2::new(c.x, c.y + r)], st);
}

pub fn dashed(p: &Painter, pts: &[Pos2], st: Stroke) {
    if pts.len() < 2 {
        return;
    }
    p.extend(Shape::dashed_line(pts, st, 6.0, 4.0));
}

pub fn text(p: &Painter, pos: Pos2, anchor: egui::Align2, s: impl ToString, size: f32, col: Color32) -> Rect {
    p.text(pos, anchor, s.to_string(), egui::FontId::proportional(size), col)
}

pub fn text_bold(p: &Painter, pos: Pos2, anchor: egui::Align2, s: impl ToString, size: f32, col: Color32) {
    // a faint double stroke reads as bold without loading a bold font
    p.text(pos, anchor, s.to_string(), egui::FontId::proportional(size), col);
    p.text(pos + Vec2::new(0.6, 0.0), anchor, s.to_string(), egui::FontId::proportional(size), col);
}

// ------------------------------------------------------------------ spherical projection

/// Geometry of a spherical projection drawn in `rect`.
#[derive(Clone, Copy)]
pub struct Net {
    pub c: Pos2,
    pub r: f32,
    pub proj: Proj,
}

/// Zoom and pan of the stereonet (Ctrl + scroll zooms about the pointer, plain scroll and middle-drag pan, Esc resets),
/// the AMS Studio NetView scheme: `net_in_rect` folds it into a [`Net`] so every projection follows.
#[derive(Clone, Copy, PartialEq, Debug)]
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
        self.zoom > 1.0001
    }

    pub fn reset(&mut self) {
        *self = NetView::default();
    }

    /// Zooms by `factor`, keeping the point `p` (in screen coordinates) where it is.
    pub fn zoom_about(&mut self, rect: Rect, p: Pos2, factor: f32) {
        let new = (self.zoom * factor).clamp(1.0, Self::MAX_ZOOM);
        let k = new / self.zoom;
        let centre = rect.center();
        let c_old = centre + self.off;
        let c_new = p - (p - c_old) * k;
        self.zoom = new;
        self.off = c_new - centre;
        self.clamp(rect);
    }

    /// Keeps the net from being pushed completely out of the plot.
    pub fn clamp(&mut self, rect: Rect) {
        if !self.is_zoomed() {
            self.reset();
            return;
        }
        let r = base_radius(rect) * self.zoom;
        self.off.x = self.off.x.clamp_safe(-r, r);
        self.off.y = self.off.y.clamp_safe(-r, r);
    }
}

fn base_radius(rect: Rect) -> f32 {
    (rect.width().min(rect.height()) * 0.5 - 22.0).max(10.0)
}

/// The net of `rect` as [`Net::in_rect`] builds it, then shifted and scaled by `view`.
pub fn net_in_rect(rect: Rect, proj: Proj, view: &NetView) -> Net {
    let mut n = Net::in_rect(rect, proj);
    n.c += view.off;
    n.r *= view.zoom;
    n
}

impl Net {
    pub fn in_rect(rect: Rect, proj: Proj) -> Net {
        let r = (rect.width().min(rect.height()) * 0.5 - 22.0).max(10.0);
        Net { c: rect.center(), r, proj }
    }
    /// Screen position of a direction (projected through its own hemisphere) and whether it points down.
    pub fn pos(&self, v: V3) -> (Pos2, bool) {
        let u = unit(v);
        let down = u[2] >= 0.0;
        let (d, i) = to_di(u);
        let ia = i.abs().to_radians();
        let colat = std::f64::consts::FRAC_PI_2 - ia;
        let rr = match self.proj {
            Proj::Wulff => (colat / 2.0).tan(),
            Proj::Lambert => std::f64::consts::SQRT_2 * (colat / 2.0).sin(),
        } as f32;
        let dr = d.to_radians() as f32;
        (Pos2::new(self.c.x + self.r * rr * dr.sin(), self.c.y - self.r * rr * dr.cos()), down)
    }
    /// Direction under a screen point (lower hemisphere), if it lies inside the net.
    pub fn dir_at(&self, p: Pos2) -> Option<V3> {
        let dx = ((p.x - self.c.x) / self.r) as f64;
        let dy = (-(p.y - self.c.y) / self.r) as f64;
        let rr = (dx * dx + dy * dy).sqrt();
        if rr > 1.0 {
            return None;
        }
        let colat = match self.proj {
            Proj::Wulff => 2.0 * rr.atan(),
            Proj::Lambert => 2.0 * (rr / std::f64::consts::SQRT_2).asin(),
        };
        let inc = 90.0 - colat.to_degrees();
        let dec = dx.atan2(dy).to_degrees();
        Some(from_di(dec, inc))
    }

    pub fn frame(&self, p: &Painter, pal: &Pal, labels: [&str; 4]) {
        p.circle_stroke(self.c, self.r, Stroke::new(1.0, pal.weak));
        let t = 4.0;
        // ticks along the two diameters every 10 degrees of inclination
        for k in 1..9 {
            let inc = k as f64 * 10.0;
            for dec in [0.0, 90.0, 180.0, 270.0] {
                let (q, _) = self.pos(from_di(dec, inc));
                let horiz = dec == 90.0 || dec == 270.0;
                if horiz {
                    p.line_segment([Pos2::new(q.x, q.y - t), Pos2::new(q.x, q.y + t)], Stroke::new(1.0, pal.grid));
                } else {
                    p.line_segment([Pos2::new(q.x - t, q.y), Pos2::new(q.x + t, q.y)], Stroke::new(1.0, pal.grid));
                }
            }
        }
        cross(p, self.c, 4.0, pal.grid);
        let f = 12.0;
        text(p, Pos2::new(self.c.x, self.c.y - self.r - 2.0), egui::Align2::CENTER_BOTTOM, labels[0], f, pal.weak);
        text(p, Pos2::new(self.c.x + self.r + 4.0, self.c.y), egui::Align2::LEFT_CENTER, labels[1], f, pal.weak);
        text(p, Pos2::new(self.c.x, self.c.y + self.r + 2.0), egui::Align2::CENTER_TOP, labels[2], f, pal.weak);
        text(p, Pos2::new(self.c.x - self.r - 4.0, self.c.y), egui::Align2::RIGHT_CENTER, labels[3], f, pal.weak);
    }

    /// A curve of directions: solid where it is in the lower hemisphere, dashed in the upper one.
    pub fn curve(&self, p: &Painter, pts: &[V3], col: Color32, width: f32) {
        let st = Stroke::new(width, col);
        let mut run: Vec<Pos2> = vec![];
        let mut run_down = true;
        let flush = |run: &mut Vec<Pos2>, down: bool| {
            if run.len() >= 2 {
                if down {
                    p.add(Shape::line(run.clone(), st));
                } else {
                    dashed(p, run, st);
                }
            }
            run.clear();
        };
        for v in pts {
            let (q, down) = self.pos(*v);
            if !run.is_empty() && down != run_down {
                flush(&mut run, run_down);
            }
            run_down = down;
            run.push(q);
        }
        flush(&mut run, run_down);
    }

    pub fn great_circle(&self, p: &Painter, pole: V3, col: Color32, width: f32) {
        self.curve(p, &arm_core::fit::great_circle_points(pole, 180), col, width);
    }

    pub fn small_circle(&self, p: &Painter, c: V3, r: f64, col: Color32, width: f32) {
        if !r.is_finite() || r <= 0.0 {
            return;
        }
        self.curve(p, &arm_core::fit::small_circle_points(c, r.min(179.0), 120), col, width);
    }

    /// Straight connecting lines between consecutive points, as Remasoft draws them.
    pub fn path(&self, p: &Painter, pts: &[V3], col: Color32) {
        for w in pts.windows(2) {
            let (a, _) = self.pos(w[0]);
            let (b, _) = self.pos(w[1]);
            p.line_segment([a, b], Stroke::new(1.0, col));
        }
    }
}

/// The hemisphere legend in the lower left corner.
pub fn hemisphere_legend(p: &Painter, rect: Rect, pal: &Pal) {
    let x = rect.left() + 10.0;
    let y = rect.bottom() - 30.0;
    marker(p, Pos2::new(x + 4.0, y), 3.5, Marker::Circle, pal.data, true, pal.bg, false);
    text(p, Pos2::new(x + 12.0, y), egui::Align2::LEFT_CENTER, "Down", 11.5, pal.fg);
    marker(p, Pos2::new(x + 4.0, y + 14.0), 3.5, Marker::Circle, pal.data, false, pal.bg, false);
    text(p, Pos2::new(x + 12.0, y + 14.0), egui::Align2::LEFT_CENTER, "Up", 11.5, pal.fg);
}

// ------------------------------------------------------------------ axes and ticks

/// "Nice" tick step for a range.
pub fn nice_step(range: f64, target: usize) -> f64 {
    if !(range > 0.0) || !range.is_finite() {
        return 1.0;
    }
    let raw = range / target.max(1) as f64;
    let e = raw.log10().floor();
    let b = 10f64.powf(e);
    let m = raw / b;
    let n = if m < 1.5 {
        1.0
    } else if m < 3.0 {
        2.0
    } else if m < 7.0 {
        5.0
    } else {
        10.0
    };
    n * b
}

pub fn fmt_tick(v: f64, step: f64) -> String {
    let dec = if step >= 1.0 { 0 } else { (-step.log10().floor()) as usize };
    let s = format!("{v:.dec$}");
    if s.starts_with('-') && s[1..].chars().all(|c| c == '0' || c == '.') {
        s[1..].to_string()
    } else {
        s
    }
}

/// Linear mapping between data and screen.
#[derive(Clone, Copy, Debug)]
pub struct Map {
    pub x0: f64,
    pub x1: f64,
    pub y0: f64,
    pub y1: f64,
    pub rect: Rect,
}

impl Map {
    pub fn px(&self, x: f64) -> f32 {
        self.rect.left() + ((x - self.x0) / (self.x1 - self.x0)) as f32 * self.rect.width()
    }
    pub fn py(&self, y: f64) -> f32 {
        self.rect.bottom() - ((y - self.y0) / (self.y1 - self.y0)) as f32 * self.rect.height()
    }
    pub fn p(&self, x: f64, y: f64) -> Pos2 {
        Pos2::new(self.px(x), self.py(y))
    }
    pub fn inv(&self, q: Pos2) -> (f64, f64) {
        let x = self.x0 + ((q.x - self.rect.left()) / self.rect.width()) as f64 * (self.x1 - self.x0);
        let y = self.y0 + ((self.rect.bottom() - q.y) / self.rect.height()) as f64 * (self.y1 - self.y0);
        (x, y)
    }
}

// ------------------------------------------------------------------ Zijderveld

/// Which plane each projection of the Zijderveld diagram shows (Settings window).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ZijdConf {
    /// true: vertical plane W-E; false: N-S.
    pub vertical_we: bool,
    /// true: north on top in the horizontal projection; false: east on top.
    pub north_top: bool,
}

impl Default for ZijdConf {
    fn default() -> Self {
        ZijdConf { vertical_we: true, north_top: true }
    }
}

impl ZijdConf {
    /// Screen axes (right, up) of the horizontal projection for a north-east-down vector.
    pub fn horiz(&self, v: V3) -> (f64, f64) {
        if self.north_top {
            (v[1], v[0])
        } else {
            (-v[0], v[1])
        }
    }
    /// Screen axes (right, up) of the vertical projection.
    pub fn vert(&self, v: V3) -> (f64, f64) {
        if self.vertical_we {
            (v[1], -v[2])
        } else if self.north_top {
            (v[0], -v[2])
        } else {
            (-v[0], -v[2])
        }
    }
    /// Axis labels: (right, left) and (top, bottom) for the horizontal projection, and the same for the vertical one.
    pub fn labels(&self, geo: bool) -> ([&'static str; 4], [&'static str; 4]) {
        // [right, left, top, bottom]
        let h = if geo {
            if self.north_top {
                ["E", "W", "N", "S"]
            } else {
                ["S", "N", "E", "W"]
            }
        } else if self.north_top {
            ["+Y", "-Y", "+X", "-X"]
        } else {
            ["-X", "+X", "+Y", "-Y"]
        };
        let v = if geo {
            if self.vertical_we {
                ["E", "W", "Up", "Down"]
            } else if self.north_top {
                ["N", "S", "Up", "Down"]
            } else {
                ["S", "N", "Up", "Down"]
            }
        } else if self.vertical_we {
            ["+Y", "-Y", "-Z", "+Z"]
        } else if self.north_top {
            ["+X", "-X", "-Z", "+Z"]
        } else {
            ["-X", "+X", "-Z", "+Z"]
        };
        (h, v)
    }
}

pub struct ZijdData<'a> {
    pub vecs: &'a [V3],
    pub selected: &'a [bool],
    /// A fitted line to draw: (point on it, direction, half length range along it).
    pub line: Option<(V3, V3, f64, f64)>,
    pub unit: &'a str,
    pub geo: bool,
}

/// Draws the two-plane Zijderveld diagram; `view` = data window (zoom), else everything is fitted. Returns the map
/// used (for zoom rectangles).
pub fn zijderveld(p: &Painter, rect: Rect, pal: &Pal, conf: ZijdConf, d: &ZijdData, view: Option<[f64; 4]>) -> Map {
    p.rect_filled(rect, 0.0, pal.bg);
    let inner = rect.shrink2(Vec2::new(34.0, 28.0));
    let (mut x0, mut x1, mut y0, mut y1) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for v in d.vecs {
        for (a, b) in [conf.horiz(*v), conf.vert(*v)] {
            x0 = x0.min(a);
            x1 = x1.max(a);
            y0 = y0.min(b);
            y1 = y1.max(b);
        }
    }
    if let Some(vw) = view {
        x0 = vw[0];
        x1 = vw[1];
        y0 = vw[2];
        y1 = vw[3];
    }
    if x1 - x0 <= 0.0 {
        x0 -= 1.0;
        x1 += 1.0;
    }
    if y1 - y0 <= 0.0 {
        y0 -= 1.0;
        y1 += 1.0;
    }
    // equal scale on both axes
    let sx = (x1 - x0) / inner.width() as f64;
    let sy = (y1 - y0) / inner.height() as f64;
    let s = sx.max(sy) * 1.06;
    let cx = (x0 + x1) / 2.0;
    let cy = (y0 + y1) / 2.0;
    let hw = s * inner.width() as f64 / 2.0;
    let hh = s * inner.height() as f64 / 2.0;
    let m = Map { x0: cx - hw, x1: cx + hw, y0: cy - hh, y1: cy + hh, rect: inner };
    let clip = p.with_clip_rect(rect);
    // axes through the origin
    let ox = m.px(0.0).clamp_safe(inner.left(), inner.right());
    let oy = m.py(0.0).clamp_safe(inner.top(), inner.bottom());
    let axis = Stroke::new(1.0, pal.weak);
    clip.line_segment([Pos2::new(inner.left(), oy), Pos2::new(inner.right(), oy)], axis);
    clip.line_segment([Pos2::new(ox, inner.top()), Pos2::new(ox, inner.bottom())], axis);
    let step = nice_step(hw.max(hh) * 2.0, 10);
    let mut t = (m.x0 / step).ceil() * step;
    while t <= m.x1 {
        let x = m.px(t);
        clip.line_segment([Pos2::new(x, oy - 3.0), Pos2::new(x, oy + 3.0)], axis);
        t += step;
    }
    let mut t = (m.y0 / step).ceil() * step;
    while t <= m.y1 {
        let y = m.py(t);
        clip.line_segment([Pos2::new(ox - 3.0, y), Pos2::new(ox + 3.0, y)], axis);
        t += step;
    }
    let (lh, lv) = conf.labels(d.geo);
    let f = 12.0;
    // labels: horizontal projection in its colour above/left, vertical one below/right of it
    text(p, Pos2::new(inner.right() + 3.0, oy - 2.0), egui::Align2::LEFT_BOTTOM, lh[0], f, pal.horiz);
    text(p, Pos2::new(inner.right() + 3.0, oy + 2.0), egui::Align2::LEFT_TOP, lv[0], f, pal.vert);
    text(p, Pos2::new(inner.left() - 3.0, oy - 2.0), egui::Align2::RIGHT_BOTTOM, lh[1], f, pal.horiz);
    text(p, Pos2::new(inner.left() - 3.0, oy + 2.0), egui::Align2::RIGHT_TOP, lv[1], f, pal.vert);
    text(p, Pos2::new(ox - 2.0, inner.top() - 2.0), egui::Align2::RIGHT_BOTTOM, lh[2], f, pal.horiz);
    text(p, Pos2::new(ox + 2.0, inner.top() - 2.0), egui::Align2::LEFT_BOTTOM, lv[2], f, pal.vert);
    text(p, Pos2::new(ox - 2.0, inner.bottom() + 2.0), egui::Align2::RIGHT_TOP, lh[3], f, pal.horiz);
    text(p, Pos2::new(ox + 2.0, inner.bottom() + 2.0), egui::Align2::LEFT_TOP, lv[3], f, pal.vert);
    // data
    let hp: Vec<Pos2> = d.vecs.iter().map(|v| {
        let (a, b) = conf.horiz(*v);
        m.p(a, b)
    }).collect();
    let vp: Vec<Pos2> = d.vecs.iter().map(|v| {
        let (a, b) = conf.vert(*v);
        m.p(a, b)
    }).collect();
    clip.add(Shape::line(hp.clone(), Stroke::new(1.0, pal.horiz.gamma_multiply(0.7))));
    clip.add(Shape::line(vp.clone(), Stroke::new(1.0, pal.vert.gamma_multiply(0.7))));
    if let Some((c, dir, lo, hi)) = d.line {
        let a = add(c, scale(dir, lo));
        let b = add(c, scale(dir, hi));
        let st = Stroke::new(2.2, pal.fit);
        let (h1, h2) = (conf.horiz(a), conf.horiz(b));
        clip.line_segment([m.p(h1.0, h1.1), m.p(h2.0, h2.1)], st);
        let (v1, v2) = (conf.vert(a), conf.vert(b));
        clip.line_segment([m.p(v1.0, v1.1), m.p(v2.0, v2.1)], st);
    }
    for (i, (h, v)) in hp.iter().zip(vp.iter()).enumerate() {
        let sel = d.selected.get(i).copied().unwrap_or(false);
        let (ch, cv) = if sel { (Color32::from_rgb(255, 140, 0), Color32::from_rgb(255, 140, 0)) } else { (pal.horiz, pal.vert) };
        marker(&clip, *h, 3.3, Marker::Circle, if sel { pal.horiz } else { ch }, true, pal.bg, sel);
        marker(&clip, *v, 3.3, Marker::Circle, if sel { pal.vert } else { cv }, true, pal.bg, sel);
        if i == 0 {
            cross(&clip, *h, 8.0, ch);
            cross(&clip, *v, 8.0, cv);
        }
    }
    // legend and unit
    let ly = rect.bottom() - 10.0;
    let lx = rect.left() + 10.0;
    clip.line_segment([Pos2::new(lx, ly), Pos2::new(lx + 20.0, ly)], Stroke::new(1.0, pal.horiz));
    marker(&clip, Pos2::new(lx + 10.0, ly), 3.0, Marker::Circle, pal.horiz, true, pal.bg, false);
    text(&clip, Pos2::new(lx + 24.0, ly), egui::Align2::LEFT_CENTER, "Horizontal", 11.5, pal.fg);
    let lx2 = lx + 100.0;
    clip.line_segment([Pos2::new(lx2, ly), Pos2::new(lx2 + 20.0, ly)], Stroke::new(1.0, pal.vert));
    marker(&clip, Pos2::new(lx2 + 10.0, ly), 3.0, Marker::Circle, pal.vert, true, pal.bg, false);
    text(&clip, Pos2::new(lx2 + 24.0, ly), egui::Align2::LEFT_CENTER, "Vertical", 11.5, pal.fg);
    text_bold(&clip, Pos2::new(rect.right() - 8.0, ly), egui::Align2::RIGHT_CENTER, format!("Unit= {} {}", arm_core::vbfmt::sci2(step), d.unit), 11.5, pal.fg);
    m
}

// ------------------------------------------------------------------ x-y plots (module, susceptibility)

/// Tick label of a power-of-ten tick on a logarithmic axis.
pub fn fmt_pow(t: f64) -> String {
    let t = t.round();
    if (-6.0..=6.0).contains(&t) {
        format!("{}", 10f64.powf(t))
    } else {
        format!("1e{}", t as i64)
    }
}

/// The decade range of a set of positive values: (floor log10 min, ceil log10 max), never narrower than one decade.
pub fn log_decades(vals: &[f64]) -> (f64, f64) {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for &v in vals {
        if v.is_finite() && v > 0.0 {
            lo = lo.min(v.log10().floor());
            hi = hi.max(v.log10().ceil());
        }
    }
    if !lo.is_finite() || !hi.is_finite() {
        return (-3.0, 1.0);
    }
    if hi - lo < 1.0 {
        let c = (lo + hi) / 2.0;
        return (c - 1.0, c + 1.0);
    }
    (lo, hi)
}

/// The rounded card frame of a plot pane, the look of the AMS Studio panes: fill plus a soft stroke.
pub fn card_painter(p: &Painter, rect: Rect, pal: &Pal) {
    let fill = if pal.dark {
        Color32::from_rgb(0x11, 0x13, 0x17)
    } else {
        Color32::WHITE
    };
    let border = if pal.dark {
        Color32::from_rgb(0x26, 0x2a, 0x31)
    } else {
        pal.grid
    };
    p.rect(rect, 8.0, fill, Stroke::new(1.0, border), egui::StrokeKind::Inside);
}

pub struct Series<'a> {
    pub pts: &'a [(f64, f64)],
    pub color: Color32,
    pub line: Color32,
    pub marker: Marker,
    pub filled: bool,
    pub selected: Option<&'a [bool]>,
}

pub struct XyConf<'a> {
    pub x_label: &'a str,
    pub y_label: &'a str,
    pub title: &'a str,
    pub y_range: Option<(f64, f64)>,
    pub x_range: Option<(f64, f64)>,
    /// Text for x positions when the steps have no numbers (index -> label).
    pub x_names: Option<&'a [String]>,
    pub dashed_grid: bool,
    /// logarithmic axes (decades): values of 0 and less are not drawn on that axis
    pub x_log: bool,
    pub y_log: bool,
}

pub fn xy_plot(p: &Painter, rect: Rect, pal: &Pal, conf: &XyConf, series: &[Series]) -> Map {
    p.rect_filled(rect, 0.0, pal.bg);
    let inner = Rect::from_min_max(Pos2::new(rect.left() + 46.0, rect.top() + 26.0), Pos2::new(rect.right() - 44.0, rect.bottom() - 30.0));
    let x_log = conf.x_log && conf.x_names.is_none();
    let y_log = conf.y_log;
    let tf = |v: f64, log: bool| if log { if v > 0.0 { v.log10() } else { f64::NAN } } else { v };
    let mut xs: Vec<f64> = vec![];
    let mut ys: Vec<f64> = vec![];
    for s in series {
        for &(x, y) in s.pts {
            if x.is_finite() && y.is_finite() {
                xs.push(x);
                ys.push(y);
            }
        }
    }
    let (mut x0, mut x1) = if x_log {
        let v: Vec<f64> = xs.iter().filter_map(|&x| { let t = tf(x, true); if t.is_nan() { None } else { Some(t) } }).collect();
        log_decades(&v)
    } else {
        conf.x_range.unwrap_or_else(|| {
            let a = xs.iter().cloned().fold(f64::INFINITY, f64::min);
            let b = xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
            (a.min(0.0), b)
        })
    };
    if !(x1 > x0) {
        x0 = x0.min(0.0);
        x1 = x0 + 1.0;
    }
    let (y0, y1) = if y_log {
        let v: Vec<f64> = ys.iter().filter_map(|&y| { let t = tf(y, true); if t.is_nan() { None } else { Some(t) } }).collect();
        log_decades(&v)
    } else {
        conf.y_range.unwrap_or_else(|| {
            let b = ys.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
            let a = ys.iter().cloned().fold(f64::INFINITY, f64::min);
            if b.is_finite() {
                (a.min(0.0), if b > a.min(0.0) { b } else { a.min(0.0) + 1.0 })
            } else {
                (0.0, 1.0)
            }
        })
    };
    let m = Map { x0, x1, y0, y1, rect: inner };
    p.rect_stroke(inner, 0.0, Stroke::new(1.0, pal.grid), egui::StrokeKind::Middle);
    // ticks: one per decade on a logarithmic axis, "nice" steps on a linear one
    if y_log {
        let mut t = y0.ceil();
        while t <= y1 + 1e-9 {
            let y = m.py(t);
            if conf.dashed_grid && t > y0 + 1e-9 && t < y1 - 1e-9 {
                dashed(p, &[Pos2::new(inner.left(), y), Pos2::new(inner.right(), y)], Stroke::new(0.8, pal.grid));
            }
            text(p, Pos2::new(inner.left() - 4.0, y), egui::Align2::RIGHT_CENTER, fmt_pow(t), 11.0, pal.weak);
            t += 1.0;
        }
    } else {
        let ystep = nice_step(y1 - y0, 10);
        let mut t = (y0 / ystep).ceil() * ystep;
        while t <= y1 + ystep * 1e-6 {
            let y = m.py(t);
            if conf.dashed_grid && t > y0 + 1e-12 && t < y1 - 1e-12 {
                dashed(p, &[Pos2::new(inner.left(), y), Pos2::new(inner.right(), y)], Stroke::new(0.8, pal.grid));
            }
            text(p, Pos2::new(inner.left() - 4.0, y), egui::Align2::RIGHT_CENTER, fmt_tick(t, ystep), 11.0, pal.weak);
            t += ystep;
        }
        if y0 < 0.0 && y1 > 0.0 {
            let y = m.py(0.0);
            p.line_segment([Pos2::new(inner.left(), y), Pos2::new(inner.right(), y)], Stroke::new(1.0, pal.weak));
        }
    }
    match conf.x_names {
        Some(names) => {
            for (i, n) in names.iter().enumerate() {
                let x = m.px(i as f64);
                if x >= inner.left() - 1.0 && x <= inner.right() + 1.0 {
                    text(p, Pos2::new(x, inner.bottom() + 4.0), egui::Align2::CENTER_TOP, n, 10.5, pal.weak);
                }
            }
        }
        None if x_log => {
            let mut t = x0.ceil();
            while t <= x1 + 1e-9 {
                let x = m.px(t);
                p.line_segment([Pos2::new(x, inner.bottom()), Pos2::new(x, inner.bottom() + 3.0)], Stroke::new(1.0, pal.weak));
                text(p, Pos2::new(x, inner.bottom() + 4.0), egui::Align2::CENTER_TOP, fmt_pow(t), 10.5, pal.weak);
                t += 1.0;
            }
        }
        None => {
            let xstep = nice_step(x1 - x0, 7);
            let mut t = (x0 / xstep).ceil() * xstep;
            while t <= x1 + xstep * 1e-6 {
                text(p, Pos2::new(m.px(t), inner.bottom() + 4.0), egui::Align2::CENTER_TOP, fmt_tick(t, xstep), 11.0, pal.weak);
                t += xstep;
            }
        }
    }
    text(p, Pos2::new(inner.right() + 14.0, inner.bottom() + 4.0), egui::Align2::LEFT_TOP, conf.x_label, 11.0, pal.weak);
    text(p, Pos2::new(rect.left() + 8.0, rect.top() + 6.0), egui::Align2::LEFT_TOP, conf.y_label, 11.0, pal.weak);
    if !conf.title.is_empty() {
        text_bold(p, Pos2::new(inner.right(), rect.top() + 6.0), egui::Align2::RIGHT_TOP, conf.title, 11.5, pal.fg);
    }
    let clip = p.with_clip_rect(inner.expand(8.0));
    for s in series {
        // on a logarithmic axis the points of 0 and less are not drawn; the line joins what is left
        let pts: Vec<Pos2> = s.pts.iter().filter(|(x, y)| x.is_finite() && y.is_finite() && (!x_log || *x > 0.0) && (!y_log || *y > 0.0)).map(|&(x, y)| m.p(tf(x, x_log), tf(y, y_log))).collect();
        clip.add(Shape::line(pts.clone(), Stroke::new(1.0, s.line)));
        for (i, q) in pts.iter().enumerate() {
            let sel = s.selected.and_then(|v| v.get(i).copied()).unwrap_or(false);
            marker(&clip, *q, 3.6, s.marker, s.color, s.filled, pal.bg, sel);
        }
    }
    m
}
