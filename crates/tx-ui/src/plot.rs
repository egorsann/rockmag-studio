// crates/tx-ui/src/plot.rs
use egui::{self, Color32, Pos2, Rect, Stroke};
use image::RgbaImage;
use std::collections::HashSet;
use std::path::Path;

use crate::state::{CompMode, TxState, ViewMode};
use crate::theme;
use tx_core::{parser, physics};

// ── constants ────────────────────────────────────────────────────────────────

const AXIS_ONLY: f32 = 12.0;
const MARGIN_L: f32 = 76.0;
const MARGIN_T: f32 = 36.0;
const MARGIN_B: f32 = 72.0;
const MARGIN_R: f32 = 64.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DashStyle {
    Solid,
    Dashed,
    Dotted,
    DashDot,
}

// ── PlotAction ───────────────────────────────────────────────────────────────

pub enum PlotAction {
    None,
    Zoomed,
    ZoomToTemp(f64),
    SelectPoints(f64, f64),
    AltClickedPoint {
        run_id: String,
        comp: CompMode,
        idx: usize,
        temp: f64,
        screen_pos: Pos2,
    },
    LinkPlaced {
        run_id: String,
        idx: usize,
        temp: f64,
    },
    MarkMoved {
        run_id: String,
        mark_id: String,
        ax: i32,
        ay: i32,
    },
    DismissHop(String),
}

// ── DragMode ─────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq)]
pub enum DragMode {
    Pan,
    BoxZoom,
}

// ── PlotState ────────────────────────────────────────────────────────────────

pub struct PlotState {
    pub x_range: Option<[f64; 2]>,
    pub y_range: Option<[f64; 2]>,
    pub drag_start: Option<Pos2>,
    pub drag_end: Option<Pos2>,
    pub drag_mode: Option<DragMode>,
    pub hovered_temp: Option<f64>,
    pub hovered_value: Option<f64>,
    pub hover_ref: Option<f64>,
    pub link_pick_run: Option<String>,
    pub annotation_trigger: Option<(String, CompMode, usize, f64)>,
    pub dismissed_hops: HashSet<String>,
    pub show_markers: bool,
    pub alt_held: bool,
}

impl Default for PlotState {
    fn default() -> Self {
        Self {
            x_range: None,
            y_range: None,
            drag_start: None,
            drag_end: None,
            drag_mode: None,
            hovered_temp: None,
            hovered_value: None,
            hover_ref: None,
            link_pick_run: None,
            annotation_trigger: None,
            dismissed_hops: HashSet::new(),
            show_markers: true,
            alt_held: false,
        }
    }
}

impl PlotState {
    pub fn reset_zoom(&mut self) {
        self.x_range = None;
        self.y_range = None;
    }

    fn data_x_range<'a>(&self, series: &[Series]) -> Option<[f64; 2]> {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for s in series {
            for p in &s.pts {
                lo = lo.min(p.0);
                hi = hi.max(p.0);
            }
        }
        if lo.is_finite() && hi.is_finite() { Some([lo, hi]) } else { None }
    }

    fn data_y_range<'a>(&self, series: &[Series], primary: bool) -> Option<[f64; 2]> {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for s in series {
            if s.on_y2 == primary { continue; }
            for p in &s.pts {
                lo = lo.min(p.1);
                hi = hi.max(p.1);
            }
        }
        if lo.is_finite() && hi.is_finite() { Some([lo, hi]) } else { None }
    }

    pub fn resolved_x(&self, series: &[Series]) -> [f64; 2] {
        self.x_range
            .unwrap_or_else(|| self.data_x_range(series).unwrap_or([0.0, 700.0]))
    }

    pub fn resolved_y_primary<'a>(&self, series: &'a [Series]) -> [f64; 2] {
        self.y_range.unwrap_or_else(|| {
            let raw = self.data_y_range(series, true).unwrap_or([0.0, 1.0]);
            pad_range(raw)
        })
    }

    pub fn resolved_y_secondary<'a>(&self, series: &'a [Series]) -> [f64; 2] {
        let raw = self.data_y_range(series, false).unwrap_or([0.0, 1.0]);
        pad_range(raw)
    }
}

// ── helpers ──────────────────────────────────────────────────────────────────

fn pad_range(r: [f64; 2]) -> [f64; 2] {
    let span = r[1] - r[0];
    let p = if span.abs() > f64::EPSILON { span * 0.08 } else { (r[0].abs() * 0.1).max(1.0) };
    [r[0] - p, r[1] + p]
}

fn t2p_x(v: f64, rng: &[f64; 2], plot: &Rect) -> f32 {
    let span = rng[1] - rng[0];
    if span.abs() < f64::EPSILON { return plot.center().x; }
    // Do the math in f64 and round once at the pixel boundary to keep
    // maximum precision for the inverse mapping.
    let px = plot.left() as f64 + (v - rng[0]) / span * plot.width() as f64;
    px as f32
}

fn t2p_y(v: f64, rng: &[f64; 2], plot: &Rect) -> f32 {
    let span = rng[1] - rng[0];
    if span.abs() < f64::EPSILON { return plot.center().y; }
    let py = plot.bottom() as f64 - (v - rng[0]) / span * plot.height() as f64;
    py as f32
}

fn p2t_x(px: f32, rng: &[f64; 2], plot: &Rect) -> f64 {
    let width = plot.width().max(1.0) as f64;
    let frac = (px as f64 - plot.left() as f64) / width;
    rng[0] + frac * (rng[1] - rng[0])
}

fn p2t_y(py: f32, rng: &[f64; 2], plot: &Rect) -> f64 {
    let height = plot.height().max(1.0) as f64;
    let frac = (plot.bottom() as f64 - py as f64) / height;
    rng[0] + frac * (rng[1] - rng[0])
}

fn align_zeros_y(r1: [f64; 2], r2: [f64; 2]) -> ([f64; 2], [f64; 2]) {
    let frac = |r: &[f64; 2]| -> f64 {
        if r[0] >= 0.0 { 0.0 } else if r[1] <= 0.0 { 1.0 } else { -r[0] / (r[1] - r[0]) }
    };
    let target = frac(&r1).max(frac(&r2));
    let fit = |r: &[f64; 2]| -> [f64; 2] {
        if target <= 0.0 { [r[0].min(0.0), r[1]] }
        else if target >= 1.0 { [r[0], r[1].max(0.0)] }
        else {
            let top = (r[1]).max(-r[0] * (1.0 - target) / target);
            [-target * top / (1.0 - target), top]
        }
    };
    (fit(&r1), fit(&r2))
}

fn nice_tick_lo(rng: [f64; 2], count: usize) -> Vec<f64> {
    let span = rng[1] - rng[0];
    if span.abs() < f64::EPSILON || !span.is_finite() { return vec![rng[0]]; }
    let rough = span / count as f64;
    let mag = 10f64.powf(rough.abs().log10().floor());
    let norm = rough / mag;
    let step = if norm < 2.0 { 1.0 } else if norm < 5.0 { 2.0 } else { 10.0 };
    let s = step * mag;
    let start = (rng[0] / s).floor() * s;
    let mut ticks = Vec::new();
    let mut cur = start;
    while cur <= rng[1] + s * 0.01 {
        if cur >= rng[0] - s * 0.01 { ticks.push(cur); }
        cur += s;
    }
    ticks
}

fn dashed_segments(pts: &[Pos2], dash_len: f32, gap_len: f32) -> Vec<(Pos2, Pos2)> {
    let mut segs = Vec::new();
    if pts.len() < 2 { return segs; }
    let mut cum = 0.0f32;
    for i in 0..pts.len() - 1 {
        let a = pts[i];
        let b = pts[i + 1];
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let seg = (dx * dx + dy * dy).sqrt();
        if seg < f32::EPSILON { continue; }
        let ux = dx / seg;
        let uy = dy / seg;
        let mut t = 0.0f32;
        while t < seg {
            let phase = (cum + t) % (dash_len + gap_len);
            if phase < dash_len {
                let next_t = if phase + dash_len <= seg {
                    dash_len - phase
                } else {
                    seg - t
                };
                segs.push((Pos2::new(a.x + ux * t, a.y + uy * t), Pos2::new(a.x + ux * (t + next_t), a.y + uy * (t + next_t))));
            }
            let phase_end = if phase < dash_len { dash_len - phase } else { dash_len + gap_len - phase };
            t += phase_end;
        }
        cum += seg;
    }
    segs
}

fn draw_dashed(
    painter: &egui::Painter,
    pts: &[Pos2],
    stroke: Stroke,
    dash_px: f32,
    gap_px: f32,
) {
    let segs = dashed_segments(pts, dash_px, gap_px);
    for (a, b) in &segs {
        painter.line_segment([*a, *b], stroke);
    }
}

fn draw_dotted(
    painter: &egui::Painter,
    pts: &[Pos2],
    color: Color32,
    radius: f32,
) {
    for i in 0..pts.len() - 1 {
        let a = pts[i];
        let b = pts[i + 1];
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let seg = (dx * dx + dy * dy).sqrt();
        if seg < f32::EPSILON { continue; }
        let spacing = radius * 4.0;
        let n_dots = ((seg / spacing) as usize) + 1;
        for d in 0..=n_dots {
            let t = (d as f32 * spacing / seg).min(1.0);
            let px = a.x + dx * t;
            let py = a.y + dy * t;
            painter.circle_filled(Pos2::new(px, py), radius, color);
        }
    }
}

fn view_label(vm: ViewMode) -> &'static str {
    match vm {
        ViewMode::Corrected => "χ  (10⁻⁶ SI)",
        ViewMode::Raw => "χ, uncorrected  (10⁻⁶ SI)",
        ViewMode::Norm => "χ / χmax",
        ViewMode::Inverse => "1/χ  (10⁶ SI⁻¹)",
    }
}

fn y_decimals(vm: ViewMode) -> usize {
    match vm {
        ViewMode::Norm => 3,
        ViewMode::Inverse => 4,
        _ => 2,
    }
}

fn marker_scale(zoom: f64) -> f32 {
    let z = zoom.max(1.0);
    (0.5 + 0.25 * z.log2()).clamp(0.5, 1.0) as f32
}

fn linear_interp(pts: &[(f64, f64)], times: &[f64], target: f64) -> Option<(f64, Option<f64>)> {
    if pts.is_empty() {
        return None;
    }
    let mut best_val: Option<(f64, Option<f64>)> = None;
    for i in 0..pts.len().saturating_sub(1) {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[i + 1];
        if (x0 - target).signum() * (x1 - target).signum() <= 0.0 && (x1 - x0).abs() > 1e-9 {
            let f = (target - x0) / (x1 - x0);
            let y = y0 + f * (y1 - y0);
            let t = times
                .get(i)
                .and_then(|t0| times.get(i + 1).map(|t1| t0 + f * (t1 - t0)));
            best_val = Some((y, t));
            break;
        }
    }
    if best_val.is_some() {
        return best_val;
    }
    let (idx, _) = pts
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (a.0 - target).abs().total_cmp(&(b.0 - target).abs()))?;
    Some((pts[idx].1, times.get(idx).copied()))
}

fn draw_dash_dot(painter: &egui::Painter, pts: &[Pos2], stroke: Stroke) {
    if pts.len() < 2 {
        return;
    }
    let pattern = [10.0_f32, 4.0, 2.5, 4.0];
    let mut pat_i = 0usize;
    let mut on = true;
    let mut budget = pattern[0];
    for i in 1..pts.len() {
        let a = pts[i - 1];
        let b = pts[i];
        let seg = (b - a).length();
        if seg < 0.5 {
            continue;
        }
        let dir = (b - a) / seg;
        let mut pos = 0.0f32;
        while pos < seg {
            let take = budget.min(seg - pos);
            if on && take > 0.2 {
                painter.line_segment([a + dir * pos, a + dir * (pos + take)], stroke);
            }
            pos += take;
            budget -= take;
            if budget <= 0.01 {
                pat_i = (pat_i + 1) % pattern.len();
                on = pat_i % 2 == 0;
                budget = pattern[pat_i];
            }
        }
    }
}

fn draw_pill(
    painter: &egui::Painter,
    center: Pos2,
    text: &str,
    fg: Color32,
    bg: Color32,
    border: Color32,
) -> Rect {
    let galley = painter.layout_no_wrap(text.to_string(), egui::FontId::proportional(10.0), fg);
    let r = Rect::from_center_size(
        center,
        egui::vec2(galley.rect.width() + 10.0, galley.rect.height() + 5.0),
    );
    painter.rect(r, egui::CornerRadius::same(3), bg, Stroke::new(1.0, border), egui::StrokeKind::Inside);
    painter.galley(
        Pos2::new(r.center().x - galley.rect.width() * 0.5, r.center().y - galley.rect.height() * 0.5),
        galley,
        fg,
    );
    r
}

// ── Series & Overlays ────────────────────────────────────────────────────────

pub struct Series {
    pub name: String,
    pub pts: Vec<(f64, f64)>,
    pub times: Vec<f64>,
    pub orig_rows: Vec<usize>,
    pub color: Color32,
    pub dash_style: DashStyle,
    pub dashed: bool,
    pub dotted: bool,
    pub thick: bool,
    pub width: f32,
    pub alpha: f32,
    pub on_y2: bool,
    pub is_data: bool,
    pub is_para: bool,
    pub is_model: bool,
    pub markers_only: bool,
    pub comp: CompMode,
    pub run_id: Option<String>,
}

#[allow(dead_code)]
struct ParaBandOverlay {
    run_id: String,
    lo: f64,
    hi: f64,
    pct_label: Option<String>,
    dep_t: Option<f64>,
    dep_y: Option<f64>,
    dep_dir: Option<i32>,
}

#[allow(dead_code)]
struct HopAnnotation {
    key: String,
    run_id: String,
    t: f64,
    chi: f64,
    on_y2: bool,
    label: String,
    tooltip: String,
    color: Color32,
}

#[allow(dead_code)]
#[derive(Clone)]
struct JumpTarget {
    t: f64,
    label: String,
    kind: u8,
}

#[derive(Default)]
struct PlotOverlays {
    para_bands: Vec<ParaBandOverlay>,
    hop_peaks: Vec<HopAnnotation>,
    jump_targets: Vec<JumpTarget>,
    beyond_holder: Vec<[f64; 2]>,
    model_label: Option<String>,
}

// ── build_series ─────────────────────────────────────────────────────────────

fn series_color(
    seg: &parser::Segment,
    kind: &physics::CurveKind,
    pal: &theme::ThemePalette,
) -> Color32 {
    match (seg, kind) {
        (parser::Segment::Heating, physics::CurveKind::Ht) => pal.heat_red,
        (parser::Segment::Heating, physics::CurveKind::Lt) => pal.warm_blue,
        (parser::Segment::Cooling, _) => pal.cool_color,
    }
}

fn resolved_dark(state: &TxState, egui_dark: bool) -> bool {
    match state.settings.theme {
        crate::state::ThemeMode::Dark => true,
        crate::state::ThemeMode::Light => false,
        crate::state::ThemeMode::System => egui_dark,
    }
}

fn transform_y_val(v: f64, vm: ViewMode, smax: f64) -> f64 {
    match vm {
        ViewMode::Corrected | ViewMode::Raw => v,
        ViewMode::Norm => {
            if smax.abs() > 1e-9 { v / smax } else { 0.0 }
        }
        ViewMode::Inverse => {
            if v.abs() < 1e-3 { f64::NAN } else { 1.0 / v }
        }
    }
}

fn push_curve_series_rich(
    out: &mut Vec<Series>,
    base_name: &str,
    temps: &[f64],
    chis: &[f64],
    times: &[f64],
    segs: &[parser::Segment],
    show_heat: bool,
    show_cool: bool,
    is_lt: bool,
    is_out: bool,
    on_y2: bool,
    width: f32,
    alpha: f32,
    markers_only: bool,
    pal: &theme::ThemePalette,
    run_id: Option<&str>,
) {
    let kind = if is_lt { physics::CurveKind::Lt } else { physics::CurveKind::Ht };
    let mut h_pts = Vec::new();
    let mut h_times = Vec::new();
    let mut h_rows = Vec::new();
    let mut c_pts = Vec::new();
    let mut c_times = Vec::new();
    let mut c_rows = Vec::new();

    for (i, &t) in temps.iter().enumerate() {
        if i >= chis.len() || i >= segs.len() {
            continue;
        }
        let y = chis[i];
        if !y.is_finite() {
            continue;
        }
        let tm = times.get(i).copied().unwrap_or(0.0);
        match segs[i] {
            parser::Segment::Heating if show_heat => {
                h_pts.push((t, y));
                h_times.push(tm);
                h_rows.push(i);
            }
            parser::Segment::Cooling if show_cool => {
                c_pts.push((t, y));
                c_times.push(tm);
                c_rows.push(i);
            }
            _ => {}
        }
    }

    let comp = if is_out { CompMode::Out } else { CompMode::In };
    if !h_pts.is_empty() {
        let color = if is_out {
            if is_lt { pal.warm_blue } else { pal.out_phase_color }
        } else {
            series_color(&parser::Segment::Heating, &kind, pal)
        };
        let dash_style = if is_out { DashStyle::Dotted } else { DashStyle::Solid };
        let branch_lbl = if is_lt { "warming" } else { "heating" };
        let name = if is_out {
            format!("{} {} χ″", base_name, branch_lbl)
        } else {
            format!("{} {}", base_name, branch_lbl)
        };
        out.push(Series {
            name,
            pts: h_pts,
            times: h_times,
            orig_rows: h_rows,
            color: color.gamma_multiply(alpha),
            dash_style,
            dashed: false,
            dotted: dash_style == DashStyle::Dotted,
            thick: width >= 1.8,
            width,
            alpha,
            on_y2,
            is_data: !markers_only,
            is_para: false,
            is_model: false,
            markers_only,
            comp,
            run_id: run_id.map(str::to_string),
        });
    }
    if !c_pts.is_empty() {
        let color = if is_out {
            pal.out_inphase_cool
        } else {
            series_color(&parser::Segment::Cooling, &kind, pal)
        };
        let dash_style = if is_out { DashStyle::DashDot } else { DashStyle::Dashed };
        let name = if is_out {
            format!("{} cooling χ″", base_name)
        } else {
            format!("{} cooling", base_name)
        };
        out.push(Series {
            name,
            pts: c_pts,
            times: c_times,
            orig_rows: c_rows,
            color: color.gamma_multiply(alpha),
            dash_style,
            dashed: dash_style != DashStyle::Solid,
            dotted: false,
            thick: width >= 1.8,
            width,
            alpha,
            on_y2,
            is_data: !markers_only,
            is_para: false,
            is_model: false,
            markers_only,
            comp,
            run_id: run_id.map(str::to_string),
        });
    }
}

fn build_series_with_extras(
    state: &mut TxState,
    run_ids: &[String],
    comp_mode: CompMode,
    view_mode: ViewMode,
    show_stored: bool,
    ps: &PlotState,
    dark: bool,
) -> (Vec<Series>, PlotOverlays) {
    let pal = theme::palette(dark);
    let mut out = Vec::new();
    let mut overlays = PlotOverlays::default();

    for rid in run_ids {
        let _ = state.correction(rid);
        let para_overlay = if state.settings.para_enabled {
            para_state_for(state, rid)
        } else {
            None
        };
        let paired_dry_curve = state.pair_dry(rid).map(|(d, _)| d.curve.clone());
        let mix_entries: Option<Vec<physics::MixEntry>> = if state.settings.model_enabled {
            let resolved = state.mineral_mix();
            Some(
                resolved
                    .into_iter()
                    .filter_map(|m| {
                        let pct = state.settings.model_mix.get(m.id).copied().unwrap_or(0.0);
                        if pct > 0.0 {
                            Some(physics::MixEntry { k: m.k, theta: m.theta, pct })
                        } else {
                            None
                        }
                    })
                    .collect(),
            )
        } else {
            None
        };
        let para_theta = state.settings.para_theta;
        let model_shift = state.settings.model_shifts.get(rid).copied().unwrap_or(0.0);
        let show_heat = state.settings.show_heating;
        let show_cool = state.settings.show_cooling;
        let smooth_mode = state.smooth_for(rid);

        let Some(run) = state.runs.get(rid) else { continue };
        let is_lt = run.kind_label == "LT";
        let kind = if is_lt { physics::CurveKind::Lt } else { physics::CurveKind::Ht };
        let base_name = if !run.label.piece.is_empty() {
            format!("{}-{} {}", run.label.spec, run.label.piece, run.label.run)
        } else {
            run.stem.clone()
        };

        if run.is_dry_run {
            let comps: Vec<CompMode> = match comp_mode {
                CompMode::Both => vec![CompMode::In, CompMode::Out],
                _ => vec![comp_mode],
            };
            for cm in &comps {
                let is_out = *cm == CompMode::Out;
                let cv = if is_out {
                    match &run.curve_im { Some(c) => c, None => continue }
                } else {
                    &run.curve
                };
                let temps: Vec<f64> = cv.rows.iter().map(|r| r.temp as f64).collect();
                let raw_vals: Vec<f64> = cv.rows.iter().map(|r| r.tsusc as f64).collect();
                let times: Vec<f64> = cv.rows.iter().map(|r| r.time as f64).collect();
                let tf32: Vec<f32> = cv.rows.iter().map(|r| r.temp).collect();
                let segs = tx_core::holder::segments(&tf32);
                let on_y2 = comp_mode == CompMode::Both && is_out;
                push_curve_series_rich(
                    &mut out, &base_name, &temps, &raw_vals, &times, &segs,
                    show_heat, show_cool, is_lt, is_out, on_y2, 1.0, 0.55, true, &pal, Some(rid),
                );
                let smoothed: Vec<f64> = tx_core::holder::holder_values(&cv.rows, smooth_mode.clone())
                    .into_iter().map(|v| v as f64).collect();
                push_curve_series_rich(
                    &mut out, &format!("{} (smoothed)", base_name), &temps, &smoothed, &times, &segs,
                    show_heat, show_cool, is_lt, is_out, on_y2, 2.2, 0.95, false, &pal, Some(rid),
                );
            }
            continue;
        }

        let comps: Vec<CompMode> = match comp_mode {
            CompMode::Both => vec![CompMode::In, CompMode::Out],
            _ => vec![comp_mode],
        };

        let corr = state.cached_correction(rid);
        let hop_acks = state.ack_of(rid, "hop").unwrap_or_default();

        for cm in &comps {
            let is_out = *cm == CompMode::Out;
            let on_y2 = comp_mode == CompMode::Both && is_out;
            let width = if on_y2 { 1.3 } else { 2.0 };
            let alpha = if on_y2 { 0.75 } else { 1.0 };

            let active_corr = corr.as_ref().and_then(|c| {
                if view_mode == ViewMode::Raw { None }
                else if is_out { c.cout.as_ref() }
                else { Some(&c.cin) }
            });

            if let Some(ac) = active_corr {
                let temps: Vec<f64> = ac.temp.iter().map(|v| *v as f64).collect();
                let times: Vec<f64> = ac.time.iter().map(|v| *v as f64).collect();
                let smax = ac.csusc.iter().fold(0f32, |a, v| a.max(*v)) as f64;
                let ys: Vec<f64> = ac.csusc.iter().map(|v| transform_y_val(*v as f64, view_mode, smax)).collect();
                push_curve_series_rich(
                    &mut out, &base_name, &temps, &ys, &times, &ac.segment,
                    show_heat, show_cool, is_lt, is_out, on_y2, width, alpha, false, &pal, Some(rid),
                );

                if !is_out && run_ids.len() == 1 && !ac.temp.is_empty() {
                    let tmin = ac.temp.iter().cloned().fold(f32::MAX, f32::min) as f64;
                    let tmax = ac.temp.iter().cloned().fold(f32::MIN, f32::max) as f64;
                    if tmin < ac.holder_tmin as f64 - 0.1 {
                        overlays.beyond_holder.push([tmin, ac.holder_tmin as f64]);
                    }
                    if tmax > ac.holder_tmax as f64 + 0.1 {
                        overlays.beyond_holder.push([ac.holder_tmax as f64, tmax]);
                    }
                }

                if !is_out {
                    let cs: Vec<f64> = ac.csusc.iter().map(|v| *v as f64).collect();
                    for sc in physics::steep_changes(&temps, &cs, &ac.segment) {
                        let lbl = if sc.dir < 0 { "χ drop" } else { "χ rise" };
                        overlays.jump_targets.push(JumpTarget { t: sc.t, label: lbl.to_string(), kind: 1 });
                    }
                }

                if show_stored && !is_out {
                    let ts: Vec<f64> = run.curve.rows.iter().map(|r| r.temp as f64).collect();
                    let cs: Vec<f64> = run.curve.rows.iter().map(|r| transform_y_val(r.csusc as f64, view_mode, smax)).collect();
                    let tm: Vec<f64> = run.curve.rows.iter().map(|r| r.time as f64).collect();
                    if !ts.is_empty() {
                        out.push(Series {
                            name: format!("{} stored", base_name),
                            pts: ts.into_iter().zip(cs).filter(|(_, y)| y.is_finite()).collect(),
                            times: tm,
                            orig_rows: (0..run.curve.rows.len()).collect(),
                            color: pal.text_muted,
                            dash_style: DashStyle::Dashed,
                            dashed: true,
                            dotted: false,
                            thick: false,
                            width: 1.4,
                            alpha: 0.8,
                            on_y2: false,
                            is_data: false,
                            is_para: false,
                            is_model: false,
                            markers_only: false,
                            comp: CompMode::In,
                            run_id: None,
                        });
                    }
                }

                if state.settings.para_enabled && !is_out && matches!(view_mode, ViewMode::Corrected) {
                    if let Some(crate::state::ParaState::Ready { ref candidates, active }) = para_overlay {
                        if let Some(cand) = candidates.get(active) {
                            let fit = physics::HyperbolaFit {
                                chi0: cand.chi0, c: cand.c_const, theta: para_theta,
                                n: cand.n_points, rms: 0.0, r2: cand.r2, se_c: cand.se.unwrap_or(0.0),
                            };
                            let d_lo = temps.iter().cloned().fold(f64::INFINITY, f64::min);
                            let d_hi = temps.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
                            let full_pts: Vec<(f64, f64)> = (0..=90)
                                .map(|i| {
                                    let t = d_lo + (d_hi - d_lo) * i as f64 / 90.0;
                                    (t, physics::hyperbola_at(&fit, t))
                                })
                                .filter(|(_, y)| y.is_finite() && (y - cand.chi0).abs() < 1e5)
                                .collect();
                            if !full_pts.is_empty() {
                                out.push(Series {
                                    name: "paramagnetic extrapolation".into(),
                                    pts: full_pts,
                                    times: Vec::new(),
                                    orig_rows: Vec::new(),
                                    color: pal.para_purple.gamma_multiply(0.75),
                                    dash_style: DashStyle::Dashed,
                                    dashed: true,
                                    dotted: false,
                                    thick: false,
                                    width: 1.6,
                                    alpha: 0.75,
                                    on_y2: false,
                                    is_data: false,
                                    is_para: true,
                                    is_model: false,
                                    markers_only: false,
                                    comp: CompMode::In,
                                    run_id: None,
                                });
                            }
                            let fit_pts: Vec<(f64, f64)> = (0..=80)
                                .map(|i| {
                                    let t = cand.lo + (cand.hi - cand.lo) * i as f64 / 80.0;
                                    (t, physics::hyperbola_at(&fit, t))
                                })
                                .filter(|(_, y)| y.is_finite())
                                .collect();
                            let pct_lbl = cand.fraction.map(|f| format!("para {:.0} %", f * 100.0));
                            let dep_y = cand.departure_t.map(|dt| physics::hyperbola_at(&fit, dt));
                            if let Some(dt) = cand.departure_t {
                                overlays.jump_targets.push(JumpTarget { t: dt, label: "leaves hyperbola".into(), kind: 1 });
                            }
                            overlays.para_bands.push(ParaBandOverlay {
                                run_id: rid.clone(),
                                lo: cand.lo,
                                hi: cand.hi,
                                pct_label: pct_lbl,
                                dep_t: cand.departure_t,
                                dep_y,
                                dep_dir: cand.departure_dir,
                            });
                            if !fit_pts.is_empty() {
                                let eq = if para_theta.abs() > 0.5 {
                                    format!("paramagnetic fit χ₀ + C/(T − {:.0} K)", para_theta)
                                } else {
                                    "paramagnetic fit χ₀ + C/T".into()
                                };
                                out.push(Series {
                                    name: eq,
                                    pts: fit_pts,
                                    times: Vec::new(),
                                    orig_rows: Vec::new(),
                                    color: pal.para_purple.gamma_multiply(0.85),
                                    dash_style: DashStyle::Solid,
                                    dashed: false,
                                    dotted: false,
                                    thick: true,
                                    width: 3.0,
                                    alpha: 0.85,
                                    on_y2: false,
                                    is_data: false,
                                    is_para: true,
                                    is_model: false,
                                    markers_only: false,
                                    comp: CompMode::In,
                                    run_id: None,
                                });
                            }
                        }
                    }
                }

                if !is_out && matches!(view_mode, ViewMode::Corrected) && run_ids.len() == 1 {
                    if let Some(ref mix) = mix_entries {
                        let model_pts: Vec<(f64, f64)> = temps
                            .iter()
                            .map(|&t| (t, physics::mix_chi(mix, t, physics::T_REF_C) + model_shift))
                            .filter(|(_, v)| v.is_finite())
                            .collect();
                        if model_pts.len() > 2 {
                            let shift_s = if model_shift.abs() > 0.01 {
                                format!(" (shifted {:+.2})", model_shift)
                            } else {
                                String::new()
                            };
                            overlays.model_label = Some(format!("Monzogranite paramagnetic model{}", shift_s));
                            out.push(Series {
                                name: format!("mineral model{}", shift_s),
                                pts: model_pts,
                                times: Vec::new(),
                                orig_rows: Vec::new(),
                                color: pal.model_olive,
                                dash_style: DashStyle::Dotted,
                                dashed: false,
                                dotted: true,
                                thick: false,
                                width: 2.0,
                                alpha: 0.9,
                                on_y2: false,
                                is_data: false,
                                is_para: false,
                                is_model: true,
                                markers_only: false,
                                comp: CompMode::In,
                                run_id: None,
                            });
                        }
                    }
                }

                if kind == physics::CurveKind::Ht && !is_out {
                    let temps_h: Vec<f64> = ac.temp.iter().map(|v| *v as f64).collect();
                    let chis_h: Vec<f64> = ac.csusc.iter().map(|v| *v as f64).collect();
                    let peaks = physics::hopkinson_peaks(&temps_h, &chis_h, &ac.segment);
                    let heat_temps: Vec<f64> = peaks.iter()
                        .filter(|p| matches!(p.branch, parser::Segment::Heating))
                        .map(|p| p.t).collect();
                    for pk in &peaks {
                        let br = if matches!(pk.branch, parser::Segment::Heating) { "H" } else { "C" };
                        if br == "C" && heat_temps.iter().any(|ht| (ht - pk.t).abs() < 25.0) {
                            continue;
                        }
                        let key = format!("{}:{}:{}", rid, br, pk.mineral);
                        if ps.dismissed_hops.contains(&key) || hop_acks.contains(pk.mineral) {
                            continue;
                        }
                        overlays.hop_peaks.push(HopAnnotation {
                            key,
                            run_id: rid.clone(),
                            t: pk.t,
                            chi: transform_y_val(pk.chi, view_mode, smax),
                            on_y2: false,
                            label: format!("Hopkinson · {}", pk.mineral),
                            tooltip: format!("Hopkinson peak below {} Curie point (~{:.0} °C)", pk.mineral, pk.t),
                            color: if br == "C" { pal.cool_color } else { pal.heat_red },
                        });
                    }
                    if comp_mode == CompMode::In {
                        if let Some(cout) = corr.as_ref().and_then(|c| c.cout.as_ref()) {
                            let ot: Vec<f64> = cout.temp.iter().map(|v| *v as f64).collect();
                            let oc: Vec<f64> = cout.csusc.iter().map(|v| *v as f64).collect();
                            for pk in physics::hopkinson_peaks(&ot, &oc, &cout.segment) {
                                if heat_temps.iter().any(|ht| (ht - pk.t).abs() < 25.0) {
                                    continue;
                                }
                                let key = format!("{}:IM:{}", rid, pk.mineral);
                                if ps.dismissed_hops.contains(&key) || hop_acks.contains(&key) {
                                    continue;
                                }
                                overlays.hop_peaks.push(HopAnnotation {
                                    key,
                                    run_id: rid.clone(),
                                    t: pk.t,
                                    chi: transform_y_val(pk.chi, view_mode, smax),
                                    on_y2: false,
                                    label: format!("χ″ Hopkinson · {}", pk.mineral),
                                    tooltip: format!("Out-of-phase Hopkinson peak ({} ~{:.0} °C)", pk.mineral, pk.t),
                                    color: pal.out_phase_color,
                                });
                            }
                        }
                    }
                }
            } else {
                let raw_cv = if is_out { run.curve_im.as_ref() } else { Some(&run.curve) };
                if let Some(cv) = raw_cv {
                    let temps: Vec<f64> = cv.rows.iter().map(|r| r.temp as f64).collect();
                    let times: Vec<f64> = cv.rows.iter().map(|r| r.time as f64).collect();
                    let raw_vals: Vec<f64> = cv.rows.iter().map(|r| r.tsusc as f64).collect();
                    let smax = raw_vals.iter().fold(0.0f64, |a, v| a.max(*v));
                    let ys: Vec<f64> = raw_vals.iter().map(|v| transform_y_val(*v, view_mode, smax)).collect();
                    let tf32: Vec<f32> = cv.rows.iter().map(|r| r.temp).collect();
                    let segs = tx_core::holder::segments(&tf32);
                    push_curve_series_rich(
                        &mut out, &base_name, &temps, &ys, &times, &segs,
                        show_heat, show_cool, is_lt, is_out, on_y2, width, alpha, false, &pal, Some(rid),
                    );
                }
                if view_mode == ViewMode::Raw && !is_out {
                    if let Some(ref hcurve) = paired_dry_curve {
                        let ht: Vec<f64> = hcurve.rows.iter().map(|r| r.temp as f64).collect();
                        let hc: Vec<f64> = hcurve.rows.iter().map(|r| r.tsusc as f64).collect();
                        if !ht.is_empty() {
                            out.push(Series {
                                name: "empty holder".into(),
                                pts: ht.into_iter().zip(hc).collect(),
                                times: Vec::new(),
                                orig_rows: Vec::new(),
                                color: pal.holder_color,
                                dash_style: DashStyle::Dotted,
                                dashed: false,
                                dotted: true,
                                thick: false,
                                width: 1.6,
                                alpha: 0.85,
                                on_y2: false,
                                is_data: false,
                                is_para: false,
                                is_model: false,
                                markers_only: false,
                                comp: CompMode::In,
                                run_id: None,
                            });
                        }
                    }
                }
            }
        }
    }

    (out, overlays)
}

fn build_series(
    state: &mut TxState,
    run_ids: &[String],
    comp_mode: CompMode,
    view_mode: ViewMode,
    show_stored: bool,
    ps: &PlotState,
    dark: bool,
) -> Vec<Series> {
    build_series_with_extras(state, run_ids, comp_mode, view_mode, show_stored, ps, dark).0
}

fn para_state_for(state: &mut TxState, run_id: &str) -> Option<crate::state::ParaState> {
    Some(state.para_state(run_id))
}

// ── main drawing function ────────────────────────────────────────────────────

pub fn draw_plot(
    ui: &mut egui::Ui,
    state: &mut TxState,
    ps: &mut PlotState,
    selected_ids: &[String],
) -> PlotAction {
    let dark = resolved_dark(state, ui.style().visuals.dark_mode);
    let pal = theme::palette(dark);
    let avail = ui.available_rect_before_wrap();

    // Update Alt key state cleanly each frame
    ps.alt_held = ui.input(|i| i.modifiers.alt);
    if !ps.alt_held {
        ps.hovered_temp = None;
        ps.hovered_value = None;
    }

    // Consume pending programmatic jump requests from inspector/tree
    if let Some(jr) = state.jump_to_range.take() {
        ps.x_range = Some(jr);
        ps.y_range = None;
    }
    if let Some(jt) = state.jump_to_temp.take() {
        let cur_span = ps.x_range.map_or(700.0, |r| (r[1] - r[0]).abs());
        let half = (cur_span * 0.12).max(15.0);
        ps.x_range = Some([jt - half, jt + half]);
        ps.y_range = None;
    }

    // Allocate the full plot rect
    let plot_response = ui.allocate_rect(avail, egui::Sense::click_and_drag());
    let plot_rect = plot_response.rect;
    if plot_rect.width() < 10.0 || plot_rect.height() < 10.0 {
        return PlotAction::None;
    }

    let has_y2 = state.settings.comp_mode == CompMode::Both;
    let inner = Rect::from_min_max(
        plot_rect.min + egui::vec2(MARGIN_L, MARGIN_T),
        plot_rect.max - egui::vec2(if has_y2 { MARGIN_R } else { 18.0 }, MARGIN_B),
    );

    let comp_mode = state.settings.comp_mode.clone();
    let view_mode = state.settings.view_mode.clone();
    let show_stored = state.settings.use_stored_smoothing;

    let (series, overlays) =
        build_series_with_extras(state, selected_ids, comp_mode, view_mode, show_stored, ps, dark);
    if series.is_empty() {
        ui.painter().text(
            plot_rect.center(),
            egui::Align2::CENTER_CENTER,
            "Select a run from the sidebar",
            egui::FontId::proportional(16.0),
            pal.text_muted,
        );
        return PlotAction::None;
    }

    let full_x = ps.data_x_range(&series).unwrap_or([0.0, 700.0]);
    let x_rng = ps.resolved_x(&series);
    let y_pri_raw = ps.data_y_range(&series, true).unwrap_or([0.0, 1.0]);
    let y_sec_raw = ps.data_y_range(&series, false);
    let (y_pri, y_sec) = if has_y2 {
        let p = pad_range(y_pri_raw);
        let s = pad_range(y_sec_raw.unwrap_or([0.0, 1.0]));
        align_zeros_y(p, s)
    } else {
        (pad_range(y_pri_raw), [0.0, 1.0])
    };
    let y_rng = ps.y_range.unwrap_or(y_pri);
    let zoom_ratio = ((full_x[1] - full_x[0]).abs() / (x_rng[1] - x_rng[0]).abs().max(1e-6)).max(1.0);
    let m_scale = marker_scale(zoom_ratio);

    let mut action = PlotAction::None;
    let painter = ui.painter_at(plot_rect);
    painter.rect_filled(plot_rect, egui::CornerRadius::same(6), pal.panel);

    let x_ticks = nice_tick_lo(x_rng, 8);
    let y_ticks = nice_tick_lo(y_rng, 6);

    for &tx in &x_ticks {
        let px = t2p_x(tx, &x_rng, &inner);
        if px >= inner.left() && px <= inner.right() {
            painter.line_segment(
                [Pos2::new(px, inner.top()), Pos2::new(px, inner.bottom())],
                Stroke::new(1.0, pal.border),
            );
        }
    }
    for &ty in &y_ticks {
        let py = t2p_y(ty, &y_rng, &inner);
        if py >= inner.top() && py <= inner.bottom() {
            painter.line_segment(
                [Pos2::new(inner.left(), py), Pos2::new(inner.right(), py)],
                Stroke::new(1.0, pal.border),
            );
        }
    }

    // Beyond empty holder warning bands
    {
        let curve_p = painter.with_clip_rect(inner);
        for &[blo, bhi] in &overlays.beyond_holder {
            let px0 = t2p_x(blo, &x_rng, &inner).max(inner.left());
            let px1 = t2p_x(bhi, &x_rng, &inner).min(inner.right());
            if px1 > px0 + 2.0 {
                let r = Rect::from_min_max(Pos2::new(px0, inner.top()), Pos2::new(px1, inner.bottom()));
                curve_p.rect_filled(r, 0.0, pal.warn_bg.gamma_multiply(0.55));
                if px1 - px0 > 80.0 {
                    draw_pill(
                        &curve_p,
                        Pos2::new((px0 + px1) * 0.5, inner.bottom() - 12.0),
                        "beyond empty holder",
                        pal.warn_fg,
                        pal.warn_bg,
                        pal.warn_fg.gamma_multiply(0.5),
                    );
                }
            }
        }

        // Paramagnetic shaded fit bands + hover preview band
        for pb in &overlays.para_bands {
            let px0 = t2p_x(pb.lo, &x_rng, &inner).max(inner.left());
            let px1 = t2p_x(pb.hi, &x_rng, &inner).min(inner.right());
            if px1 > px0 + 1.0 {
                let br = Rect::from_min_max(Pos2::new(px0, inner.top()), Pos2::new(px1, inner.bottom()));
                curve_p.rect_filled(br, 0.0, pal.para_purple.gamma_multiply(0.12));
                if let Some(ref pct) = pb.pct_label {
                    if overlays.para_bands.len() == 1 {
                        draw_pill(
                            &curve_p,
                            Pos2::new(((px0 + px1) * 0.5).clamp(inner.left() + 45.0, inner.right() - 45.0), inner.top() + 14.0),
                            pct,
                            pal.para_purple,
                            pal.panel,
                            pal.para_purple.gamma_multiply(0.7),
                        );
                    }
                }
            }
        }
        if let Some((hlo, hhi)) = state.hover_band {
            let px0 = t2p_x(hlo, &x_rng, &inner).max(inner.left());
            let px1 = t2p_x(hhi, &x_rng, &inner).min(inner.right());
            if px1 > px0 + 1.0 {
                let br = Rect::from_min_max(Pos2::new(px0, inner.top()), Pos2::new(px1, inner.bottom()));
                curve_p.rect_filled(br, 0.0, pal.para_purple.gamma_multiply(0.18));
            }
        }
    }

    // Zero susceptibility line
    let zero_y = t2p_y(0.0, &y_rng, &inner);
    if zero_y >= inner.top() && zero_y <= inner.bottom() {
        draw_dotted(
            &painter,
            &[Pos2::new(inner.left(), zero_y), Pos2::new(inner.right(), zero_y)],
            Color32::from_rgba_premultiplied(pal.zero_line[0], pal.zero_line[1], pal.zero_line[2], 100),
            1.5,
        );
    }

    // Reference transition lines + clickable pills
    let is_ht = selected_ids.iter().any(|id| {
        state.runs.get(id).map_or(false, |r| r.kind_label == "HT")
    });
    let refs = if is_ht { physics::REF_LINES_HT } else { physics::REF_LINES_LT };
    let mut new_hover_ref: Option<f64> = None;
    for rl in refs {
        let temp = rl.temperature;
        if temp >= x_rng[0] && temp <= x_rng[1] {
            let px = t2p_x(temp, &x_rng, &inner);
            draw_dotted(
                &painter,
                &[Pos2::new(px, inner.top()), Pos2::new(px, inner.bottom())],
                pal.ref_line.gamma_multiply(0.65),
                1.1,
            );
            let center = Pos2::new(px, inner.top() - 10.0);
            let pill_r = draw_pill(&painter, center, rl.label, pal.text_muted, pal.panel_alt, pal.border);
            let resp = ui.allocate_rect(pill_r, egui::Sense::click())
                .on_hover_text(format!("{} ({:.0} °C) — click to zoom", rl.label, temp));
            if resp.hovered() {
                new_hover_ref = Some(temp);
            }
            if resp.clicked() {
                let half = ((full_x[1] - full_x[0]).abs() * 0.12).max(15.0);
                ps.x_range = Some([temp - half, temp + half]);
                ps.y_range = None;
                state.marked_temp = Some(temp);
                state.flash_temp = Some((temp, std::time::Instant::now()));
                action = PlotAction::ZoomToTemp(temp);
            }
        }
    }
    ps.hover_ref = new_hover_ref;

    // Preview bar on hovered ref temperature (either plot pill or inspector badge)
    if let Some(pt) = state.hover_ref_temp.or(ps.hover_ref) {
        if pt >= x_rng[0] && pt <= x_rng[1] {
            let px = t2p_x(pt, &x_rng, &inner);
            painter.line_segment(
                [Pos2::new(px, inner.top()), Pos2::new(px, inner.bottom())],
                Stroke::new(3.0, Color32::from_rgba_unmultiplied(250, 204, 21, 95)),
            );
        }
    }

    // Off-scale LT markers (clickable Besnus arrow)
    if !is_ht {
        for line in physics::OFF_SCALE_LT {
            let mid = (line.from + line.to) / 2.0;
            if mid < x_rng[0] {
                let pill_r = draw_pill(
                    &painter,
                    Pos2::new(inner.left() + 58.0, inner.top() + 14.0),
                    &format!("‹ {} ({}–{} K)", line.label, line.from as i32, line.to as i32),
                    pal.text_muted,
                    pal.panel_alt,
                    pal.border,
                );
                let resp = ui.allocate_rect(pill_r, egui::Sense::click())
                    .on_hover_text(line.label);
                if resp.clicked() {
                    let lo = full_x[0];
                    ps.x_range = Some([lo, lo + 40.0]);
                    ps.y_range = None;
                    action = PlotAction::ZoomToTemp(lo);
                }
            }
        }
    }

    // Draw series curves + markers
    let curve_painter = painter.with_clip_rect(inner);
    let show_pts = state.settings.show_markers || ps.alt_held;
    for s in &series {
        let y_rng_for = if s.on_y2 { y_sec } else { y_rng };
        let mut pos_pts: Vec<Pos2> = Vec::with_capacity(s.pts.len());
        for &(x, y) in &s.pts {
            if !x.is_finite() || !y.is_finite() {
                continue;
            }
            let px = t2p_x(x, &x_rng, &inner);
            let py = t2p_y(y, &y_rng_for, &inner);
            pos_pts.push(Pos2::new(px, py));
        }

        if pos_pts.len() < 2 {
            if let Some(&pt) = pos_pts.first() {
                curve_painter.circle_filled(pt, 4.0, s.color);
            }
            continue;
        }

        let stroke = Stroke::new(s.width, s.color);
        if !s.markers_only {
            match s.dash_style {
                DashStyle::Solid => {
                    curve_painter.line(pos_pts.clone(), stroke);
                }
                DashStyle::Dashed => {
                    draw_dashed(&curve_painter, &pos_pts, stroke, 8.0, 4.0);
                }
                DashStyle::Dotted => {
                    draw_dotted(&curve_painter, &pos_pts, s.color, (s.width * 0.85).max(1.2));
                }
                DashStyle::DashDot => {
                    draw_dash_dot(&curve_painter, &pos_pts, stroke);
                }
            }
        }

        if (show_pts || s.markers_only) && (s.is_data || s.markers_only) && pos_pts.len() < 800 {
            let base = if s.markers_only { 3.2 } else { 4.5 };
            let sq = base * m_scale;
            let half = egui::vec2(sq * 0.5, sq * 0.5);
            for &pt in &pos_pts {
                curve_painter.rect_filled(Rect::from_min_max(pt - half, pt + half), 0.0, s.color);
            }
        }
    }

    // Paramagnetic departure rings
    for pb in &overlays.para_bands {
        if let (Some(dt), Some(dy)) = (pb.dep_t, pb.dep_y) {
            if dt >= x_rng[0] && dt <= x_rng[1] && dy.is_finite() {
                let p = Pos2::new(t2p_x(dt, &x_rng, &inner), t2p_y(dy, &y_rng, &inner));
                if inner.contains(p) {
                    curve_painter.circle_stroke(p, 6.5, Stroke::new(2.2, pal.para_purple));
                }
            }
        }
    }

    // Mineral model label pill
    if let Some(ref mlbl) = overlays.model_label {
        draw_pill(
            &curve_painter,
            Pos2::new(inner.right() - 95.0, inner.top() + 14.0),
            mlbl,
            pal.model_olive,
            pal.panel,
            pal.model_olive.gamma_multiply(0.7),
        );
    }

    // Hopkinson peaks + Alt× dismiss
    for hk in &overlays.hop_peaks {
        if hk.t < x_rng[0] || hk.t > x_rng[1] {
            continue;
        }
        let px = t2p_x(hk.t, &x_rng, &inner);
        let py = t2p_y(hk.chi, &y_rng, &inner);
        let anchor = Pos2::new(px, py.clamp(inner.top() + 26.0, inner.bottom() - 12.0));
        let lbl_center = Pos2::new(
            (px + 28.0).clamp(inner.left() + 60.0, inner.right() - 60.0),
            (anchor.y - 24.0).max(inner.top() + 16.0),
        );
        curve_painter.line_segment([anchor, lbl_center], Stroke::new(1.0, hk.color.gamma_multiply(0.7)));
        let pill_r = draw_pill(&painter, lbl_center, &hk.label, hk.color, pal.panel, hk.color.gamma_multiply(0.65));
        let _ = ui.allocate_rect(pill_r, egui::Sense::hover()).on_hover_text(&hk.tooltip);
        if ps.alt_held {
            let x_center = Pos2::new(pill_r.right() + 9.0, pill_r.center().y);
            let x_rect = Rect::from_center_size(x_center, egui::vec2(14.0, 14.0));
            let x_resp = ui.allocate_rect(x_rect, egui::Sense::click()).on_hover_text("Dismiss Hopkinson label");
            painter.circle_filled(x_center, 7.0, if x_resp.hovered() { pal.heat_red } else { pal.panel_alt });
            painter.circle_stroke(x_center, 7.0, Stroke::new(1.0, pal.border_strong));
            painter.text(x_center, egui::Align2::CENTER_CENTER, "×", egui::FontId::proportional(10.0), pal.text);
            if x_resp.clicked() {
                ps.dismissed_hops.insert(hk.key.clone());
                action = PlotAction::DismissHop(hk.key.clone());
            }
        }
    }

    // Off-screen jump pills (steep changes / departure outside visible range)
    {
        let mut left_shown = 0usize;
        let mut right_shown = 0usize;
        for jt in &overlays.jump_targets {
            if jt.t < x_rng[0] - 2.0 && left_shown < 2 {
                let y = inner.top() + 36.0 + left_shown as f32 * 22.0;
                let pr = draw_pill(
                    &painter,
                    Pos2::new(inner.left() + 54.0, y),
                    &format!("‹ {} {:.0}°C", jt.label, jt.t),
                    pal.text,
                    pal.panel_alt,
                    pal.border,
                );
                if ui.allocate_rect(pr, egui::Sense::click()).clicked() {
                    let half = ((full_x[1] - full_x[0]).abs() * 0.12).max(15.0);
                    ps.x_range = Some([jt.t - half, jt.t + half]);
                    ps.y_range = None;
                    state.marked_temp = Some(jt.t);
                    state.flash_temp = Some((jt.t, std::time::Instant::now()));
                    action = PlotAction::ZoomToTemp(jt.t);
                }
                left_shown += 1;
            } else if jt.t > x_rng[1] + 2.0 && right_shown < 2 {
                let y = inner.top() + 36.0 + right_shown as f32 * 22.0;
                let pr = draw_pill(
                    &painter,
                    Pos2::new(inner.right() - 54.0, y),
                    &format!("{} {:.0}°C ›", jt.label, jt.t),
                    pal.text,
                    pal.panel_alt,
                    pal.border,
                );
                if ui.allocate_rect(pr, egui::Sense::click()).clicked() {
                    let half = ((full_x[1] - full_x[0]).abs() * 0.12).max(15.0);
                    ps.x_range = Some([jt.t - half, jt.t + half]);
                    ps.y_range = None;
                    state.marked_temp = Some(jt.t);
                    state.flash_temp = Some((jt.t, std::time::Instant::now()));
                    action = PlotAction::ZoomToTemp(jt.t);
                }
                right_shown += 1;
            }
        }
    }

    // Multi-run overlay tags (greedy collision avoidance + leader line)
    if selected_ids.len() > 1 {
        let tag_items: Vec<physics::TagItem> = selected_ids.iter().enumerate().map(|(i, id)| {
            let run = state.runs.get(id);
            physics::TagItem {
                id: i,
                spec: run.map_or("?".into(), |r| r.label.spec.clone()),
                piece: run.map_or(String::new(), |r| r.label.piece.clone()),
                run: run.map_or(String::new(), |r| r.label.run.clone()),
                kind: if run.map_or(false, |r| r.kind_label == "LT") { physics::CurveKind::Lt } else { physics::CurveKind::Ht },
            }
        }).collect();

        let tags = physics::overlay_tags(&tag_items);
        let mut placed: Vec<Rect> = Vec::new();
        let fracs = [0.50f64, 0.35, 0.65, 0.25, 0.75, 0.42, 0.58, 0.18, 0.82];
        for (idx, tag_text) in &tags {
            let Some(rid) = selected_ids.get(*idx) else { continue };
            let Some(s) = series.iter().find(|s| s.run_id.as_deref() == Some(rid.as_str()) && s.is_data && !s.pts.is_empty()) else { continue };
            let y_rng_for = if s.on_y2 { y_sec } else { y_rng };
            let mut best_rect: Option<(Pos2, Rect)> = None;
            let mut best_score = f32::NEG_INFINITY;
            let box_w = tag_text.len() as f32 * 6.5 + 12.0;
            let box_h = 16.0;

            for &fr in &fracs {
                let pt_i = ((s.pts.len() as f64 - 1.0) * fr).round() as usize;
                let (dx, dy) = s.pts[pt_i.min(s.pts.len() - 1)];
                let ax = t2p_x(dx, &x_rng, &inner);
                let ay = t2p_y(dy, &y_rng_for, &inner);
                if ax < inner.left() + 8.0 || ax > inner.right() - 8.0 { continue; }
                for &dy_off in &[-22.0f32, 22.0, -40.0, 40.0] {
                    let cx = ax.clamp(inner.left() + box_w * 0.5 + 4.0, inner.right() - box_w * 0.5 - 4.0);
                    let cy = (ay + dy_off).clamp(inner.top() + box_h * 0.5 + 4.0, inner.bottom() - box_h * 0.5 - 4.0);
                    let cand_r = Rect::from_center_size(Pos2::new(cx, cy), egui::vec2(box_w, box_h));
                    let overlap_pen: f32 = placed.iter().map(|pr| {
                        let inter = cand_r.intersect(*pr);
                        if inter.is_positive() { inter.area() * 10.0 } else { 0.0 }
                    }).sum();
                    let min_dist = placed.iter().map(|pr| (pr.center() - cand_r.center()).length()).fold(120.0f32, f32::min);
                    let score = min_dist - overlap_pen - dy_off.abs() * 0.25;
                    if score > best_score {
                        best_score = score;
                        best_rect = Some((Pos2::new(ax, ay), cand_r));
                    }
                }
            }
            if let Some((anchor, tr)) = best_rect {
                placed.push(tr);
                painter.line_segment([anchor, tr.center()], Stroke::new(1.0, s.color));
                painter.rect(tr, egui::CornerRadius::same(3), pal.panel, Stroke::new(1.0, s.color), egui::StrokeKind::Inside);
                painter.text(tr.center(), egui::Align2::CENTER_CENTER, tag_text.as_str(), egui::FontId::proportional(9.5), s.color);
            }
        }
    }

    // Annotation marks (positioned at stored point + ax/ay offset, draggable!)
    for rid in selected_ids {
        if let Some(nf) = state.notes_file_entry(rid).cloned() {
            let run_opt = state.runs.get(rid.as_str());
            for (_stem, marks) in &nf.bundle.marks {
                for (mi, m) in marks.iter().enumerate() {
                    let temp = m.t.unwrap_or_else(|| {
                        run_opt.and_then(|r| r.curve.rows.get(m.i.max(0) as usize).map(|p| p.temp as f64)).unwrap_or((x_rng[0] + x_rng[1]) * 0.5)
                    });
                    if temp < x_rng[0] || temp > x_rng[1] { continue; }
                    let anchor_y = series.iter()
                        .find(|s| s.run_id.as_deref() == Some(rid.as_str()) && s.is_data)
                        .and_then(|s| linear_interp(&s.pts, &s.times, temp).map(|(y, _)| y))
                        .unwrap_or((y_rng[0] + y_rng[1]) * 0.5);
                    let anchor = Pos2::new(t2p_x(temp, &x_rng, &inner), t2p_y(anchor_y, &y_rng, &inner));
                    let ax = m.ax.unwrap_or(28.0) as f32;
                    let ay = m.ay.unwrap_or(-28.0 - mi as f64 * 18.0) as f32;
                    let center = Pos2::new(
                        (anchor.x + ax).clamp(inner.left() + 45.0, inner.right() - 45.0),
                        (anchor.y + ay).clamp(inner.top() + 14.0, inner.bottom() - 14.0),
                    );
                    let mark_col = Color32::from_rgb(217, 119, 6);
                    painter.line_segment([anchor, center], Stroke::new(1.2, mark_col));
                    let pr = draw_pill(&painter, center, &m.text, pal.text, pal.panel, mark_col);
                    let mr = ui.allocate_rect(pr, egui::Sense::click_and_drag());
                    if mr.dragged() {
                        let d = mr.drag_delta();
                        action = PlotAction::MarkMoved {
                            run_id: rid.clone(),
                            mark_id: m.id.clone(),
                            ax: (ax + d.x).round() as i32,
                            ay: (ay + d.y).round() as i32,
                        };
                    } else if ps.alt_held && mr.clicked() {
                        action = PlotAction::AltClickedPoint {
                            run_id: rid.clone(),
                            comp: if m.comp.as_deref() == Some("out") { CompMode::Out } else { CompMode::In },
                            idx: m.i.max(0) as usize,
                            temp,
                            screen_pos: center,
                        };
                    }
                }
            }
        }
    }

    // Flash bar & persistent yellow marked temperature pill
    if let Some((ft, instant)) = state.flash_temp {
        if instant.elapsed().as_millis() < 260 && ft >= x_rng[0] && ft <= x_rng[1] {
            let px = t2p_x(ft, &x_rng, &inner);
            painter.line_segment(
                [Pos2::new(px, inner.top()), Pos2::new(px, inner.bottom())],
                Stroke::new(3.5, Color32::from_rgb(250, 204, 21)),
            );
            ui.ctx().request_repaint();
        }
    }
    if let Some(mt) = state.marked_temp {
        if mt >= x_rng[0] && mt <= x_rng[1] {
            let px = t2p_x(mt, &x_rng, &inner);
            draw_pill(
                &painter,
                Pos2::new(px, inner.bottom() + 18.0),
                &format!("{:.1} °C", mt),
                Color32::from_rgb(20, 20, 20),
                Color32::from_rgb(250, 204, 21),
                Color32::from_rgb(202, 138, 4),
            );
        }
    }

    // ── Axis labels & ticks ──────────────────────────────────────────────
    let mut y_title = view_label(view_mode).to_string();
    match comp_mode {
        CompMode::Both => y_title = y_title.replace('χ', "χ′"),
        CompMode::Out => y_title = y_title.replace('χ', "χ″"),
        CompMode::In => {}
    }

    // Rotated -90 deg Y axis title
    {
        let g = painter.layout_no_wrap(y_title, egui::FontId::proportional(11.0), pal.text_muted);
        let title_pos = Pos2::new(plot_rect.min.x + 12.0, inner.center().y + g.rect.width() * 0.5);
        painter.add(egui::epaint::TextShape::new(title_pos, g, pal.text_muted).with_angle(-std::f32::consts::FRAC_PI_2));
    }

    // X axis label
    painter.text(
        Pos2::new(inner.center().x, inner.bottom() + 26.0),
        egui::Align2::CENTER_TOP,
        "Temperature (°C)",
        egui::FontId::proportional(10.5),
        pal.text_muted,
    );

    // X tick labels
    for &tx in &x_ticks {
        let px = t2p_x(tx, &x_rng, &inner);
        if px >= inner.left() && px <= inner.right() {
            painter.text(
                Pos2::new(px, inner.bottom() + 6.0),
                egui::Align2::CENTER_TOP,
                format!("{:.0}", tx),
                egui::FontId::proportional(9.5),
                pal.text_muted,
            );
        }
    }

    // Y tick labels (primary)
    let ydec = y_decimals(view_mode);
    for &ty in &y_ticks {
        let py = t2p_y(ty, &y_rng, &inner);
        if py >= inner.top() && py <= inner.bottom() {
            painter.text(
                Pos2::new(inner.left() - 6.0, py),
                egui::Align2::RIGHT_CENTER,
                format!("{:.*}", ydec, ty),
                egui::FontId::proportional(9.5),
                pal.text_muted,
            );
        }
    }

    // Y tick labels & title (secondary axis, right side)
    if has_y2 {
        let y_sec_ticks = nice_tick_lo(y_sec, 4);
        for &ty in &y_sec_ticks {
            let py = t2p_y(ty, &y_sec, &inner);
            if py >= inner.top() && py <= inner.bottom() {
                painter.text(
                    Pos2::new(inner.right() + 6.0, py),
                    egui::Align2::LEFT_CENTER,
                    format!("{:.*}", ydec, ty),
                    egui::FontId::proportional(9.5),
                    pal.out_phase_color,
                );
            }
        }
        painter.text(
            Pos2::new(plot_rect.max.x - 8.0, plot_rect.min.y + 4.0),
            egui::Align2::RIGHT_TOP,
            "χ″ · right axis",
            egui::FontId::proportional(9.5),
            pal.out_phase_color,
        );
    }

    // Horizontal bottom legend bar
    {
        let mut lx = inner.left() + 4.0;
        let ly = plot_rect.max.y - 12.0;
        let mut seen = HashSet::new();
        for s in &series {
            if s.name.is_empty() || !seen.insert(s.name.clone()) {
                continue;
            }
            let sw = painter.layout_no_wrap(s.name.clone(), egui::FontId::proportional(10.0), pal.text_muted);
            if lx + 26.0 + sw.rect.width() > inner.right() {
                break;
            }
            let p1 = Pos2::new(lx, ly);
            let p2 = Pos2::new(lx + 16.0, ly);
            match s.dash_style {
                DashStyle::Solid => {
                    painter.line_segment([p1, p2], Stroke::new(2.0, s.color));
                }
                DashStyle::Dashed => {
                    draw_dashed(&painter, &[p1, p2], Stroke::new(2.0, s.color), 5.0, 3.0);
                }
                DashStyle::Dotted => {
                    draw_dotted(&painter, &[p1, p2], s.color, 1.5);
                }
                DashStyle::DashDot => {
                    draw_dash_dot(&painter, &[p1, p2], Stroke::new(2.0, s.color));
                }
            }
            painter.galley(Pos2::new(lx + 20.0, ly - sw.rect.height() * 0.5), sw.clone(), pal.text_muted);
            lx += 28.0 + sw.rect.width();
        }
    }

    // ── Alt-key vertical crosshair + cursor readout card ─────────────────
    if ps.alt_held {
        let cursor_opt = plot_response
            .hover_pos()
            .or_else(|| ui.input(|i| i.pointer.latest_pos()));
        if let Some(cursor_pos) = cursor_opt {
            if cursor_pos.x >= inner.left() && cursor_pos.x <= inner.right()
                && cursor_pos.y >= inner.top() && cursor_pos.y <= inner.bottom()
            {
                painter.line_segment(
                    [Pos2::new(cursor_pos.x, inner.top()), Pos2::new(cursor_pos.x, inner.bottom())],
                    Stroke::new(1.2, pal.text_muted.gamma_multiply(0.55)),
                );

                let temp_at_cursor = p2t_x(cursor_pos.x, &x_rng, &inner);
                ps.hovered_temp = Some(temp_at_cursor);

                let mut rows: Vec<(Option<Color32>, String)> = vec![(None, format!("T = {:.1} °C", temp_at_cursor))];
                for s in &series {
                    if !s.is_data {
                        continue;
                    }
                    if let Some((y_val, tm_opt)) = linear_interp(&s.pts, &s.times, temp_at_cursor) {
                        ps.hovered_value = Some(y_val);
                        let t_str = tm_opt.map_or(String::new(), |tm| format!("  t={:.0}m", tm));
                        rows.push((
                            Some(s.color),
                            format!("{}: {:.*} {}", s.name, ydec, y_val, t_str),
                        ));
                    }
                }

                let row_h = 15.0f32;
                let max_w = rows
                    .iter()
                    .map(|(_, txt)| painter.layout_no_wrap(txt.clone(), egui::FontId::proportional(10.5), pal.text).rect.width())
                    .fold(80.0f32, f32::max)
                    + 28.0;
                let box_h = rows.len() as f32 * row_h + 10.0;
                let bx = (cursor_pos.x - max_w * 0.5).clamp(inner.left() + 6.0, (inner.right() - max_w - 6.0).max(inner.left() + 6.0));
                let card_rect = Rect::from_min_size(Pos2::new(bx, inner.top() + 6.0), egui::vec2(max_w, box_h));
                painter.rect(card_rect, egui::CornerRadius::same(4), pal.panel_alt.gamma_multiply(0.95), Stroke::new(1.0, pal.border_strong), egui::StrokeKind::Inside);
                for (ri, (col_opt, txt)) in rows.iter().enumerate() {
                    let ry = card_rect.top() + 8.0 + ri as f32 * row_h;
                    if let Some(c) = col_opt {
                        painter.rect_filled(Rect::from_min_size(Pos2::new(card_rect.left() + 7.0, ry), egui::vec2(7.0, 7.0)), 1.0, *c);
                    }
                    let tx = card_rect.left() + if col_opt.is_some() { 18.0 } else { 8.0 };
                    painter.text(Pos2::new(tx, ry + 3.5), egui::Align2::LEFT_CENTER, txt, egui::FontId::proportional(10.5), pal.text);
                }
            }
        }
    }

    // Pending link banner
    if state.pending_link.is_some() {
        draw_pill(
            &painter,
            Pos2::new(inner.center().x, inner.top() + 14.0),
            "Click a data point on the curve to link note · Esc cancels",
            pal.warn_fg,
            pal.warn_bg,
            pal.warn_fg.gamma_multiply(0.6),
        );
    }

    // Border around plot area
    painter.rect_stroke(
        inner,
        egui::CornerRadius::ZERO,
        Stroke::new(1.0, pal.border_strong),
        egui::StrokeKind::Inside,
    );

    // ── Interaction handling ─────────────────────────────────────────────

    // Pan / box-zoom drag
    if plot_response.dragged() {
        let drag = plot_response.drag_delta();
        if drag.x.abs() > 0.5 || drag.y.abs() > 0.5 {
            if !ui.input(|i| i.pointer.secondary_down()) && !plot_response.dragged_by(egui::PointerButton::Secondary) {
                let dx = -(drag.x as f64) / (inner.width() as f64) * (x_rng[1] - x_rng[0]);
                let dy = (drag.y as f64) / (inner.height() as f64) * (y_rng[1] - y_rng[0]);
                ps.x_range = Some([x_rng[0] + dx, x_rng[1] + dx]);
                if !has_y2 {
                    ps.y_range = Some([y_rng[0] + dy, y_rng[1] + dy]);
                }
                state.marked_temp = None;
                action = PlotAction::Zoomed;
            }
        }
    }

    // Scroll wheel zoom around cursor
    let scroll_delta = ui.input(|i| i.smooth_scroll_delta.y);
    if scroll_delta.abs() > 0.5 {
        if let Some(cursor) = plot_response.hover_pos() {
            if cursor.x >= inner.left() && cursor.x <= inner.right() {
                let factor = if scroll_delta > 0.0 { 0.85 } else { 1.0 / 0.85 };
                let pivot_t = p2t_x(cursor.x, &x_rng, &inner);
                let new_span = (x_rng[1] - x_rng[0]) * factor;
                let ratio = (pivot_t - x_rng[0]) / (x_rng[1] - x_rng[0]).max(f64::EPSILON);
                ps.x_range = Some([pivot_t - ratio * new_span, pivot_t + (1.0 - ratio) * new_span]);
                state.marked_temp = None;
                action = PlotAction::Zoomed;
            }
        }
    }

    // Double-click reset zoom
    if plot_response.double_clicked() {
        ps.reset_zoom();
        state.marked_temp = None;
        action = PlotAction::Zoomed;
    }

    // Click with Alt OR pending_link: nearest curve point
    if plot_response.clicked() && !plot_response.secondary_clicked() {
        let has_link = state.pending_link.is_some();
        if ps.alt_held || has_link {
            if let Some(cursor) = plot_response.hover_pos() {
                if inner.contains(cursor) {
                    let temp = p2t_x(cursor.x, &x_rng, &inner);
                    let mut best_run: Option<String> = None;
                    let mut best_comp = CompMode::In;
                    let mut best_idx = 0usize;
                    let mut best_dist = f64::MAX;
                    for s in &series {
                        if !s.is_data || s.run_id.is_none() {
                            continue;
                        }
                        for (i, &(px, _)) in s.pts.iter().enumerate() {
                            let d = (px - temp).abs();
                            if d < best_dist {
                                best_dist = d;
                                best_run = s.run_id.clone();
                                best_comp = s.comp;
                                best_idx = s.orig_rows.get(i).copied().unwrap_or(i);
                            }
                        }
                    }
                    if best_dist < (x_rng[1] - x_rng[0]) * 0.04 {
                        if let Some(rid) = best_run {
                            if has_link {
                                action = PlotAction::LinkPlaced { run_id: rid, idx: best_idx, temp };
                            } else {
                                action = PlotAction::AltClickedPoint {
                                    run_id: rid,
                                    comp: best_comp,
                                    idx: best_idx,
                                    temp,
                                    screen_pos: cursor,
                                };
                            }
                        }
                    }
                }
            }
        }
    }

    // Right-drag box zoom (preview while down, commit on release; thin drag = single axis)
    if ui.input(|i| i.pointer.secondary_down()) {
        if ps.drag_start.is_none() {
            if let Some(pos) = plot_response.interact_pointer_pos() {
                ps.drag_start = Some(pos);
                ps.drag_mode = Some(DragMode::BoxZoom);
            }
        }
        if let (Some(start), Some(end)) = (ps.drag_start, ui.input(|i| i.pointer.latest_pos())) {
            ps.drag_end = Some(end);
            let x_lo = start.x.min(end.x).max(inner.left());
            let x_hi = start.x.max(end.x).min(inner.right());
            let y_lo = start.y.min(end.y).max(inner.top());
            let y_hi = start.y.max(end.y).min(inner.bottom());
            let x_span = x_hi - x_lo;
            let y_span = y_hi - y_lo;
            let preview_rect = if x_span >= AXIS_ONLY && y_span < AXIS_ONLY {
                Rect::from_min_max(Pos2::new(x_lo, inner.top()), Pos2::new(x_hi, inner.bottom()))
            } else if y_span >= AXIS_ONLY && x_span < AXIS_ONLY {
                Rect::from_min_max(Pos2::new(inner.left(), y_lo), Pos2::new(inner.right(), y_hi))
            } else {
                Rect::from_min_max(Pos2::new(x_lo, y_lo), Pos2::new(x_hi, y_hi))
            };
            painter.rect_filled(preview_rect, 2.0, pal.accent.gamma_multiply(0.14));
            painter.rect_stroke(preview_rect, egui::CornerRadius::same(2), Stroke::new(1.2, pal.accent), egui::StrokeKind::Inside);
        }
    } else if ps.drag_mode == Some(DragMode::BoxZoom) {
        if let (Some(start), Some(end)) = (ps.drag_start.take(), ps.drag_end.take()) {
            let x_lo = start.x.min(end.x).max(inner.left());
            let x_hi = start.x.max(end.x).min(inner.right());
            let y_lo = start.y.min(end.y).max(inner.top());
            let y_hi = start.y.max(end.y).min(inner.bottom());
            let x_span = x_hi - x_lo;
            let y_span = y_hi - y_lo;
            if x_span >= AXIS_ONLY || y_span >= AXIS_ONLY {
                if x_span >= AXIS_ONLY {
                    ps.x_range = Some([p2t_x(x_lo, &x_rng, &inner), p2t_x(x_hi, &x_rng, &inner)]);
                }
                if y_span >= AXIS_ONLY && !has_y2 {
                    ps.y_range = Some([p2t_y(y_hi, &y_rng, &inner), p2t_y(y_lo, &y_rng, &inner)]);
                }
                state.marked_temp = None;
                action = PlotAction::Zoomed;
            }
        }
        ps.drag_mode = None;
    }

    // Reset zoom pill when zoomed
    let is_zoomed = ps.x_range.is_some() || ps.y_range.is_some();
    if is_zoomed {
        let btn_rect = Rect::from_min_max(
            inner.max - egui::vec2(82.0, 22.0),
            inner.max - egui::vec2(6.0, 4.0),
        );
        let btn_resp = ui.allocate_rect(btn_rect, egui::Sense::click());
        if btn_resp.clicked() {
            ps.reset_zoom();
            state.marked_temp = None;
            action = PlotAction::Zoomed;
        }
        painter.rect(btn_rect, egui::CornerRadius::same(4), pal.panel_alt, Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
        painter.text(
            btn_rect.center(),
            egui::Align2::CENTER_CENTER,
            "Reset Zoom",
            egui::FontId::proportional(10.0),
            pal.accent_text,
        );
    }

    action
}

// ── PNG export ───────────────────────────────────────────────────────────────

pub fn export_plot_png(
    state: &mut TxState,
    plot: &PlotState,
    path: &Path,
    dark: bool,
) -> Result<(), String> {
    let pal = theme::palette(dark);
    let w: u32 = 1200;
    let h: u32 = 800;

    let mut img = RgbaImage::new(w, h);

    // Background fill
    let bg = pal.bg;
    for pixel in img.pixels_mut() {
        *pixel = image::Rgba([bg[0], bg[1], bg[2], bg[3]]);
    }

    let ml = 80.0f32;
    let mt = 40.0f32;
    let mb = 60.0f32;
    let mr = 60.0f32;

    let inner = Rect::from_min_max(
        Pos2::new(ml, mt),
        Pos2::new(w as f32 - mr, h as f32 - mb),
    );

    let selected_ids: Vec<String> = if state.selected_ids.is_empty() {
        state.runs.keys().cloned().take(1).collect()
    } else {
        state.selected_ids.clone()
    };
    if selected_ids.is_empty() {
        return Err("No runs available for export".to_string());
    }

    let comp_mode = state.settings.comp_mode.clone();
    let view_mode = state.settings.view_mode.clone();
    let show_stored = state.settings.use_stored_smoothing;

    let series = build_series(state, &selected_ids, comp_mode, view_mode, show_stored, plot, dark);
    if series.is_empty() {
        return Err("No series data for export".to_string());
    }

    let x_rng = plot.resolved_x(&series);
    let y_pri_raw = plot.data_y_range(&series, true).unwrap_or([0.0, 1.0]);
    let y_sec_raw = plot.data_y_range(&series, false);
    let has_y2 = comp_mode == CompMode::Both;

    let (y_rng, y_sec) = if has_y2 {
        let p = pad_range(y_pri_raw);
        let s = pad_range(y_sec_raw.unwrap_or([0.0, 1.0]));
        let (np, ns) = align_zeros_y(p, s);
        (np, ns)
    } else {
        (pad_range(y_pri_raw), [0.0; 2])
    };

    // Grid helper: map data coordinates to pixel coordinates for the image
    fn img_x(v: f64, rng: &[f64; 2], w_px: f32) -> i32 {
        let frac = (v - rng[0]) / (rng[1] - rng[0]).max(f64::EPSILON);
        (frac as f32 * w_px).round() as i32
    }
    fn img_y(v: f64, rng: &[f64; 2], h_px: f32) -> i32 {
        let frac = (v - rng[0]) / (rng[1] - rng[0]).max(f64::EPSILON);
        ((1.0 - frac) as f32 * h_px).round() as i32
    }

    // Draw grid lines into the image
    let x_ticks = nice_tick_lo(x_rng, 8);
    let y_ticks = nice_tick_lo(y_rng, 6);
    let inner_w = (inner.width()) as f32;
    let inner_h = (inner.height()) as f32;

    for &tx in &x_ticks {
        let px = img_x(tx, &x_rng, inner_w) + ml as i32;
        if px >= ml as i32 && px <= (w as i32 - mr as i32) {
            for py in mt as i32..(h as i32 - mb as i32) {
                put_pixel(&mut img, px, py, pal.border);
            }
        }
    }
    for &ty in &y_ticks {
        let py = img_y(ty, &y_rng, inner_h) + mt as i32;
        if py >= mt as i32 && py <= (h as i32 - mb as i32) {
            for px in ml as i32..(w as i32 - mr as i32) {
                put_pixel(&mut img, px, py, pal.border);
            }
        }
    }

    // Zero line
    let zero_py = img_y(0.0, &y_rng, inner_h) + mt as i32;
    if zero_py >= mt as i32 && zero_py <= (h as i32 - mb as i32) {
        for px in ml as i32..(w as i32 - mr as i32) {
            put_pixel(&mut img, px, zero_py, Color32::from_rgba_premultiplied(pal.zero_line[0], pal.zero_line[1], pal.zero_line[2], 80));
        }
    }

    // Reference lines (vertical dashed)
    let is_ht = selected_ids.iter().any(|id| {
        state.runs.get(id).map_or(false, |r| r.kind_label == "HT")
    });
    let ref_temps: &[f64] = if is_ht { &[320.0, 580.0, 675.0] } else { &[-153.0] };
    for &temp in ref_temps {
        if temp >= x_rng[0] && temp <= x_rng[1] {
            let px = img_x(temp, &x_rng, inner_w) + ml as i32;
            if px >= ml as i32 && px <= (w as i32 - mr as i32) {
                // Dashed vertical line
                let mut on = true;
                for py in mt as i32..(h as i32 - mb as i32) {
                    if on {
                        put_pixel(&mut img, px, py, pal.ref_line);
                        put_pixel(&mut img, px + 1, py, pal.ref_line);
                    }
                    on = !on;
                }
            }
        }
    }

    // Draw series polylines into the image
    for s in &series {
        let y_rng_for = if s.on_y2 { y_sec } else { y_rng };
        let color = s.color;
        let stroke_w = if s.thick { 2i32 } else { 1i32 };

        for i in 0..s.pts.len().saturating_sub(1) {
            let (x0, y0) = s.pts[i];
            let (x1, y1) = s.pts[i + 1];

            let px0 = img_x(x0, &x_rng, inner_w) + ml as i32;
            let py0 = img_y(y0, &y_rng_for, inner_h) + mt as i32;
            let px1 = img_x(x1, &x_rng, inner_w) + ml as i32;
            let py1 = img_y(y1, &y_rng_for, inner_h) + mt as i32;

            // Bresenham line drawing with thickness
            if s.dashed || s.dotted {
                // Skip every other segment for dashed effect
                if (i % 4) < 2 {
                    draw_line_to_img(&mut img, px0, py0, px1, py1, color, stroke_w);
                }
            } else {
                draw_line_to_img(&mut img, px0, py0, px1, py1, color, stroke_w);
            }
        }

        // Markers for data points
        if s.is_data && s.pts.len() < 300 {
            for &(x, y) in &s.pts {
                let y_rng_for = if s.on_y2 { y_sec } else { y_rng };
                let px = img_x(x, &x_rng, inner_w) + ml as i32;
                let py = img_y(y, &y_rng_for, inner_h) + mt as i32;
                for dy in -2i32..=2i32 {
                    for dx in -2i32..=2i32 {
                        if dx * dx + dy * dy <= 4 {
                            put_pixel(&mut img, px + dx, py + dy, color);
                        }
                    }
                }
            }
        }
    }

    // Axis borders
    for px in ml as i32..(w as i32 - mr as i32) {
        put_pixel(&mut img, px, mt as i32, pal.border_strong);
        put_pixel(&mut img, px, (h as i32 - mb as i32) - 1, pal.border_strong);
    }
    for py in mt as i32..(h as i32 - mb as i32) {
        put_pixel(&mut img, ml as i32, py, pal.border_strong);
        put_pixel(&mut img, (w as i32 - mr as i32) - 1, py, pal.border_strong);
    }

    // Save PNG
    if !crate::state::writable_path(path, &state.approved_paths) {
        return Err(format!("Path not approved for writing: {}", path.display()));
    }

    img.save_with_format(path, image::ImageFormat::Png)
        .map_err(|e| format!("Failed to save PNG: {}", e))?;

    Ok(())
}

fn put_pixel(img: &mut RgbaImage, x: i32, y: i32, color: Color32) {
    if x >= 0 && y >= 0 && (x as u32) < img.width() && (y as u32) < img.height() {
        img.put_pixel(x as u32, y as u32, image::Rgba([color[0], color[1], color[2], color[3]]));
    }
}

fn draw_line_to_img(img: &mut RgbaImage, x0: i32, y0: i32, x1: i32, y1: i32, color: Color32, w: i32) {
    let dx = (x1 - x0).abs();
    let dy = (y1 - y0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx - dy;
    let mut x = x0;
    let mut y = y0;
    loop {
        for ow in 0..w.max(1) {
            for oh in 0..w.max(1) {
                put_pixel(img, x + ow - w / 2, y + oh - w / 2, color);
            }
        }
        if x == x1 && y == y1 { break; }
        let e2 = 2 * err;
        if e2 > -dy { err -= dy; x += sx; }
        if e2 < dx { err += dx; y += sy; }
    }
}

// ── Unit tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_coordinate_mapping_roundtrip() {
        let plot = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(800.0, 600.0));
        let rng: [f64; 2] = [0.0, 700.0];

        // Forward map then inverse should recover original
        let temp = 350.0f64;
        let px = t2p_x(temp, &rng, &plot);
        let recovered = p2t_x(px, &rng, &plot);
        assert!((recovered - temp).abs() < 1e-6, "x roundtrip failed: {} != {}", recovered, temp);

        let chi = 42.5f64;
        let y_rng: [f64; 2] = [-10.0, 100.0];
        let py = t2p_y(chi, &y_rng, &plot);
        let recovered_y = p2t_y(py, &y_rng, &plot);
        // Pixels are f32: with a 600 px tall plot spanning 110 units, the
        // quantisation floor is ~2e-6, so allow a slightly looser tolerance.
        assert!((recovered_y - chi).abs() < 1e-5, "y roundtrip failed: {} != {}", recovered_y, chi);
    }

    #[test]
    fn test_auto_range_padding() {
        let r: [f64; 2] = [0.0, 100.0];
        let padded = pad_range(r);
        // Should be wider than original
        assert!(padded[0] < r[0], "lower bound should expand");
        assert!(padded[1] > r[1], "upper bound should expand");
        // Padding should be 8% of span
        let expected_pad = 100.0 * 0.08;
        assert!((padded[0] - (-expected_pad)).abs() < 1e-6);
        assert!((padded[1] - (100.0 + expected_pad)).abs() < 1e-6);

        // Edge case: zero-width range should still produce valid output
        let degenerate: [f64; 2] = [50.0, 50.0];
        let padded_degen = pad_range(degenerate);
        assert!(padded_degen[0] < padded_degen[1], "degenerate range should expand");
    }

    #[test]
    fn test_out_phase_and_marker_scale_polish() {
        assert!((marker_scale(1.0) - 0.5).abs() < 1e-4);
        assert!((marker_scale(4.0) - 1.0).abs() < 1e-4);
        assert_eq!(y_decimals(ViewMode::Norm), 3);
        assert_eq!(y_decimals(ViewMode::Inverse), 4);
        assert_eq!(y_decimals(ViewMode::Corrected), 2);
        assert!(view_label(ViewMode::Corrected).contains("10⁻⁶"));
        assert!(view_label(ViewMode::Inverse).contains("10⁶ SI⁻¹"));
    }
}
