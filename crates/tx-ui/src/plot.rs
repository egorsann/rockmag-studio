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
const MARGIN_L: f32 = 72.0;
const MARGIN_T: f32 = 30.0;
const MARGIN_B: f32 = 50.0;
const MARGIN_R: f32 = 56.0;

// ── PlotAction ───────────────────────────────────────────────────────────────

pub enum PlotAction {
    None,
    Zoomed,
    SelectPoints(f64, f64),
    AltClickedPoint {
        run_id: String,
        comp: CompMode,
        idx: usize,
        temp: f64,
        screen_pos: Pos2,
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

// ── Series ───────────────────────────────────────────────────────────────────

pub struct Series {
    pub pts: Vec<(f64, f64)>,
    pub color: Color32,
    pub dashed: bool,
    pub dotted: bool,
    pub thick: bool,
    pub on_y2: bool,
    pub is_data: bool,
    pub run_id: Option<String>,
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

fn build_series(
    state: &mut TxState,
    run_ids: &[String],
    comp_mode: CompMode,
    view_mode: ViewMode,
    show_stored: bool,
    ps: &PlotState,
    dark: bool,
) -> Vec<Series> {
    let pal = theme::palette(dark);
    let mut out = Vec::new();

    for rid in run_ids {
        // Compute & cache holder subtraction + paramagnetic fit state before immutable borrows.
        let _ = state.correction(rid);
        let para_overlay = if state.settings.para_enabled {
            para_state_for(state, rid)
        } else {
            None
        };
        let paired_dry_curve = state.pair_dry(rid).map(|(d, _)| d.curve.clone());
        let mix_entries: Option<Vec<physics::MixEntry>> = if state.settings.model_enabled {
            let resolved = state.mineral_mix();
            Some(resolved.into_iter().filter_map(|m| {
                let pct = state.settings.model_mix.get(m.id).copied().unwrap_or(0.0);
                if pct > 0.0 {
                    Some(physics::MixEntry { k: m.k, theta: m.theta, pct })
                } else {
                    None
                }
            }).collect())
        } else {
            None
        };
        let para_theta = state.settings.para_theta;
        let model_shift = state.settings.model_shifts.get(rid).copied().unwrap_or(0.0);
        let show_heat = state.settings.show_heating;
        let show_cool = state.settings.show_cooling;

        let Some(run) = state.runs.get(rid) else { continue };
        let kind = if run.kind_label == "LT" { physics::CurveKind::Lt } else { physics::CurveKind::Ht };

        let comps: Vec<CompMode> = match comp_mode {
            CompMode::Both => vec![CompMode::In, CompMode::Out],
            _ => vec![comp_mode],
        };

        for cm in &comps {
            let is_out = *cm == CompMode::Out;
            let on_y2 = comp_mode == CompMode::Both && is_out;

            let corr = state.cached_correction(rid);
            match (&corr, view_mode) {
                (Some(_), ViewMode::Raw) if !is_out => {
                    let curve_data = &run.curve;
                    if let Some(rows) = segment_rows(curve_data.rows.as_slice(), kind == physics::CurveKind::Lt) {
                        let temps_h: Vec<f64> = if show_heat {
                            rows.temp.iter().zip(&rows.seg).filter(|(_, s)| **s == parser::Segment::Heating).map(|(&t, _)| t).collect()
                        } else { Vec::new() };
                        let raw_h: Vec<f64> = if show_heat {
                            rows.raw.iter().zip(&rows.seg).filter(|(_, s)| **s == parser::Segment::Heating).map(|(&v, _)| v).collect()
                        } else { Vec::new() };
                        if !temps_h.is_empty() {
                            out.push(Series { pts: temps_h.into_iter().zip(raw_h).collect(), color: series_color(&parser::Segment::Heating, &kind, &pal), dashed: false, dotted: false, thick: true, on_y2, is_data: true, run_id: Some(rid.clone()) });
                        }
                        if show_cool {
                            let temps_c: Vec<f64> = rows.temp.iter().zip(&rows.seg).filter(|(_, s)| **s == parser::Segment::Cooling).map(|(&t, _)| t).collect();
                            let raw_c: Vec<f64> = rows.raw.iter().zip(&rows.seg).filter(|(_, s)| **s == parser::Segment::Cooling).map(|(&v, _)| v).collect();
                            if !temps_c.is_empty() {
                                out.push(Series { pts: temps_c.into_iter().zip(raw_c).collect(), color: series_color(&parser::Segment::Cooling, &kind, &pal), dashed: true, dotted: false, thick: true, on_y2, is_data: true, run_id: Some(rid.clone()) });
                            }
                        }
                    }
                    if let Some(ref hcurve) = paired_dry_curve {
                        let htemp: Vec<f64> = hcurve.rows.iter().map(|r| r.temp as f64).collect();
                        let hchi: Vec<f64> = hcurve.rows.iter().map(|r| r.tsusc as f64).collect();
                        if !htemp.is_empty() {
                            out.push(Series { pts: htemp.into_iter().zip(hchi).collect(), color: pal.holder_color, dashed: false, dotted: true, thick: false, on_y2: false, is_data: false, run_id: None });
                        }
                    }
                }
                (Some(cref), _) => {
                    let active_curve = if is_out {
                        match cref.cout {
                            Some(c) => c,
                            None => continue,
                        }
                    } else {
                        cref.cin
                    };
                    let chi_col: &Vec<f32> = &active_curve.csusc;
                    let y_vals: Vec<f64> = match view_mode {
                        ViewMode::Norm => {
                            let mx = chi_col.iter().fold(0f32, |a, v| a.max(v.abs()));
                            if mx > 0.0 { chi_col.iter().map(|v| *v as f64 / mx as f64).collect() } else { vec![0.0; chi_col.len()] }
                        }
                        ViewMode::Inverse => {
                            chi_col.iter().map(|v| if v.abs() < 1e-3 { f64::NAN } else { 1.0 / *v as f64 }).collect()
                        }
                        _ => chi_col.iter().map(|v| *v as f64).collect(),
                    };
                    let temps: Vec<f64> = active_curve.temp.iter().map(|v| *v as f64).collect();
                    let segs: &[parser::Segment] = &active_curve.segment;

                    if show_heat {
                        let mut pts_heating = Vec::new();
                        for (i, &t) in temps.iter().enumerate() {
                            if i < segs.len() && matches!(segs[i], parser::Segment::Heating) && y_vals[i].is_finite() {
                                pts_heating.push((t, y_vals[i]));
                            }
                        }
                        if !pts_heating.is_empty() {
                            let c = if is_out { pal.out_phase_color } else { series_color(&parser::Segment::Heating, &kind, &pal) };
                            out.push(Series { pts: pts_heating, color: c, dashed: false, dotted: false, thick: true, on_y2, is_data: true, run_id: Some(rid.clone()) });
                        }
                    }
                    if show_cool {
                        let mut pts_cool = Vec::new();
                        for (i, &t) in temps.iter().enumerate() {
                            if i < segs.len() && matches!(segs[i], parser::Segment::Cooling) && y_vals[i].is_finite() {
                                pts_cool.push((t, y_vals[i]));
                            }
                        }
                        if !pts_cool.is_empty() {
                            let c = if is_out { pal.out_inphase_cool } else { series_color(&parser::Segment::Cooling, &kind, &pal) };
                            out.push(Series { pts: pts_cool, color: c, dashed: true, dotted: false, thick: true, on_y2, is_data: true, run_id: Some(rid.clone()) });
                        }
                    }

                    // stored correction
                    if show_stored && !is_out {
                        let temps_s: Vec<f64> = run.curve.rows.iter().map(|r| r.temp as f64).collect();
                        let csusc_s: Vec<f64> = run.curve.rows.iter().map(|r| r.csusc as f64).collect();
                        if !temps_s.is_empty() {
                            out.push(Series { pts: temps_s.into_iter().zip(csusc_s).collect(), color: pal.text_muted, dashed: true, dotted: false, thick: false, on_y2: false, is_data: false, run_id: None });
                        }
                    }

                    // paramagnetic hyperbola fit overlay
                    if state.settings.para_enabled && !is_out && matches!(view_mode, ViewMode::Corrected) {
                        if let Some(pstate) = &para_overlay {
                            if let crate::state::ParaState::Ready { ref candidates, active } = pstate {
                                if let Some(cand) = candidates.get(*active) {
                                    let fit = physics::HyperbolaFit {
                                        chi0: cand.chi0,
                                        c: cand.c_const,
                                        theta: para_theta,
                                        n: cand.n_points,
                                        rms: 0.0,
                                        r2: cand.r2,
                                        se_c: cand.se.unwrap_or(0.0),
                                    };
                                    let fit_temps: Vec<f64> = ((cand.lo.ceil() as i64)..=(cand.hi.floor() as i64))
                                        .step_by(4)
                                        .map(|t| t as f64)
                                        .collect();
                                    let fit_pts: Vec<(f64, f64)> = fit_temps
                                        .iter()
                                        .map(|&t| (t, physics::hyperbola_at(&fit, t)))
                                        .filter(|(_, y)| y.is_finite())
                                        .collect();
                                    if !fit_pts.is_empty() {
                                        out.push(Series { pts: fit_pts, color: pal.para_purple, dashed: true, dotted: false, thick: true, on_y2: false, is_data: false, run_id: None });
                                    }
                                }
                            }
                        }
                    }

                    // mineral model curve (fixed absolute monzogranite reference + optional shift)
                    if !is_out && matches!(view_mode, ViewMode::Corrected) {
                        if let Some(ref mix) = mix_entries {
                            let model_pts: Vec<(f64, f64)> = temps.iter()
                                .map(|&t| {
                                    let k = physics::mix_chi(mix, t, physics::T_REF_C) + model_shift;
                                    (t, k)
                                })
                                .filter(|(_, v)| v.is_finite())
                                .collect();
                            if model_pts.len() > 2 {
                                out.push(Series { pts: model_pts, color: pal.model_olive, dashed: false, dotted: true, thick: false, on_y2: false, is_data: false, run_id: None });
                            }
                        }
                    }

                    // Hopkinson peaks for HT runs
                    if kind == physics::CurveKind::Ht && !is_out {
                        let temps_h: Vec<f64> = active_curve.temp.iter().map(|v| *v as f64).collect();
                        let chis_h: Vec<f64> = active_curve.csusc.iter().map(|v| *v as f64).collect();
                        let peaks = physics::hopkinson_peaks(&temps_h, &chis_h, &active_curve.segment);
                        for pk in &peaks {
                            let key = format!("{}:{}:{}", rid, if matches!(pk.branch, parser::Segment::Heating) { "H" } else { "C" }, pk.mineral);
                            if ps.dismissed_hops.contains(&key) { continue; }
                            out.push(Series { pts: vec![(pk.t as f64, pk.chi as f64)], color: pal.accent, dashed: false, dotted: false, thick: true, on_y2: false, is_data: false, run_id: None });
                        }
                    }
                }
                (None, _) if !is_out => {
                    // no correction available (or dry run itself) — show raw TSUSC
                    let curve_data = &run.curve;
                    if let Some(rows) = segment_rows(curve_data.rows.as_slice(), kind == physics::CurveKind::Lt) {
                        push_curve_series(&mut out, &rows.temp, &rows.raw, &rows.seg, series_color_factory(&pal, kind), on_y2, false, true, None, rid);
                    }
                }
                (None, _) => {}
            }
        }
    }

    out
}

struct SegRows {
    temp: Vec<f64>,
    raw: Vec<f64>,
    seg: Vec<parser::Segment>,
}

fn segment_rows(rows: &[parser::CurvePoint], _lt: bool) -> Option<SegRows> {
    if rows.is_empty() { return None; }
    let temp_f32: Vec<f32> = rows.iter().map(|r| r.temp).collect();
    let temp: Vec<f64> = rows.iter().map(|r| r.temp as f64).collect();
    let raw: Vec<f64> = rows.iter().map(|r| r.tsusc as f64).collect();
    let seg = tx_core::holder::segments(&temp_f32);
    Some(SegRows { temp, raw, seg })
}

fn series_color_factory<'a>(pal: &'a theme::ThemePalette, kind: physics::CurveKind) -> impl Fn(&parser::Segment) -> Color32 + 'a {
    move |seg| series_color(seg, &kind, pal)
}

fn push_curve_series(
    out: &mut Vec<Series>,
    temps: &[f64],
    chis: &[f64],
    segs: &[parser::Segment],
    color_fn: impl Fn(&parser::Segment) -> Color32,
    on_y2: bool,
    _dashed: bool,
    _thick: bool,
    _extra_dots: Option<Color32>,
    run_id: &str,
) {
    let mut heating_pts = Vec::new();
    let mut cooling_pts = Vec::new();
    for (i, &t) in temps.iter().enumerate() {
        if i >= chis.len() || i >= segs.len() { continue; }
        if !chis[i].is_finite() { continue; }
        match segs[i] {
            parser::Segment::Heating => heating_pts.push((t, chis[i])),
            parser::Segment::Cooling => cooling_pts.push((t, chis[i])),
        }
    }
    if !heating_pts.is_empty() {
        let c = color_fn(&parser::Segment::Heating);
        out.push(Series { pts: heating_pts, color: c, dashed: false, dotted: false, thick: true, on_y2, is_data: true, run_id: Some(run_id.to_string()) });
    }
    if !cooling_pts.is_empty() {
        let c = color_fn(&parser::Segment::Cooling);
        out.push(Series { pts: cooling_pts, color: c, dashed: true, dotted: false, thick: true, on_y2, is_data: true, run_id: Some(run_id.to_string()) });
    }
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

    // Allocate the full plot rect
    let plot_response = ui.allocate_rect(avail, egui::Sense::click_and_drag());
    let plot_rect = plot_response.rect;
    if plot_rect.width() < 10.0 || plot_rect.height() < 10.0 {
        return PlotAction::None;
    }

    // Inner plot area (after margins for axes)
    let has_y2 = state.settings.comp_mode == CompMode::Both;
    let inner = Rect::from_min_max(
        plot_rect.min + egui::vec2(MARGIN_L, MARGIN_T),
        plot_rect.max - egui::vec2(if has_y2 { MARGIN_R } else { 16.0 }, MARGIN_B),
    );

    let comp_mode = state.settings.comp_mode.clone();
    let view_mode = state.settings.view_mode.clone();
    let show_stored = state.settings.use_stored_smoothing;

    // Build all series data
    let series = build_series(state, selected_ids, comp_mode, view_mode, show_stored, ps, dark);
    if series.is_empty() {
        // Show empty-state message
        ui.painter().text(
            plot_rect.center(),
            egui::Align2::CENTER_CENTER,
            "Select a run from the sidebar",
            egui::FontId::proportional(16.0),
            pal.text_muted,
        );
        return PlotAction::None;
    }

    // Resolve ranges
    let x_rng = ps.resolved_x(&series);
    let y_pri_raw = ps.data_y_range(&series, true).unwrap_or([0.0, 1.0]);
    let y_sec_raw = ps.data_y_range(&series, false);
    let (y_pri, y_sec) = if has_y2 {
        let p = pad_range(y_pri_raw);
        let s = pad_range(y_sec_raw.unwrap_or([0.0, 1.0]));
        let (np, ns) = align_zeros_y(p, s);
        (np, ns)
    } else {
        (pad_range(y_pri_raw), [0.0, 1.0])
    };

    let y_rng = ps.y_range.unwrap_or(y_pri);

    // ── Painter: background & grid ───────────────────────────────────────
    let painter = ui.painter_at(plot_rect);

    // Panel background
    painter.rect_filled(plot_rect, egui::CornerRadius::same(6), pal.panel);

    // Clip to inner plot area for curves
    // (we'll manually clip by checking bounds)

    // Grid lines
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

    // ── Reference transition lines (HT) ──────────────────────────────────
    let is_ht = selected_ids.iter().any(|id| {
        state.runs.get(id).map_or(false, |r| r.kind_label == "HT")
    });
    let ref_lines: &[(f64, &str, &str)] = if is_ht {
        &[
            (320.0, "Pyrrhotite", "Po"),
            (580.0, "Magnetite", "Mag"),
            (675.0, "Hematite", "Hem"),
        ]
    } else {
        &[( -153.0, "Tv", "Tv")]
    };

    for &(temp, _desc, label) in ref_lines {
        if temp >= x_rng[0] && temp <= x_rng[1] {
            let px = t2p_x(temp, &x_rng, &inner);
            painter.line_segment(
                [Pos2::new(px, inner.top()), Pos2::new(px, inner.bottom())],
                Stroke::new(1.0, Color32::from_rgba_premultiplied(pal.ref_line[0], pal.ref_line[1], pal.ref_line[2], 160)),
            );
            // Label pill at top
            let label_rect = egui::Rect::from_center_size(
                Pos2::new(px, inner.top() - 8.0),
                egui::vec2(40.0, 16.0),
            );
            painter.rect(label_rect, egui::CornerRadius::same(3), pal.panel_alt, Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
            painter.text(
                label_rect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(9.0),
                pal.text_muted,
            );
        }
    }

    // Off-scale LT markers (Besnus)
    if !is_ht {
        for line in physics::OFF_SCALE_LT {
            let mid = (line.from + line.to) / 2.0;
            if mid < x_rng[0] {
                // Left edge arrow marker
                painter.text(
                    Pos2::new(inner.left() + 16.0, inner.top() + 10.0),
                    egui::Align2::LEFT_TOP,
                    format!("← {} ({}–{} K)", line.label, line.from as i32, line.to as i32),
                    egui::FontId::proportional(9.0),
                    pal.text_dim,
                );
            }
        }
    }

    // ── Draw series curves ───────────────────────────────────────────────
    let curve_painter = painter.with_clip_rect(inner);
    let show_pts = state.settings.show_markers;
    for s in &series {
        let y_rng_for = if s.on_y2 { y_sec } else { y_rng };
        let mut pos_pts: Vec<Pos2> = Vec::with_capacity(s.pts.len());
        for &(x, y) in &s.pts {
            if !x.is_finite() || !y.is_finite() { continue; }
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

        let stroke = Stroke::new(if s.thick { 2.0 } else { 1.5 }, s.color);

        if s.dotted {
            draw_dotted(&curve_painter, &pos_pts, s.color, 1.5);
        } else if s.dashed {
            draw_dashed(&curve_painter, &pos_pts, stroke, 8.0, 4.0);
        } else {
            curve_painter.line(pos_pts.clone(), stroke);
        }

        // Point markers when show_markers is on
        if show_pts && s.is_data && pos_pts.len() < 500 {
            for &pt in &pos_pts {
                curve_painter.circle_filled(pt, 3.0, s.color);
            }
        }
    }

    // ── Multi-run overlay tags (greedy placement) ────────────────────────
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
        // Place tags at 50% of each curve's temperature range
        for (idx, tag_text) in &tags {
            if let Some(s) = series.iter().find(|s| s.run_id.as_deref() == selected_ids.get(*idx).map(|s| s.as_str()) && s.is_data) {
                if !s.pts.is_empty() {
                    let mid = s.pts[s.pts.len() / 2];
                    let px = t2p_x(mid.0, &x_rng, &inner);
                    let py = t2p_y(mid.1, &y_rng, &inner);
                    if px >= inner.left() && px <= inner.right() && py >= inner.top() && py <= inner.bottom() {
                        let tr = egui::Rect::from_center_size(Pos2::new(px + 6.0, py - 8.0), egui::vec2(50.0, 14.0));
                        painter.rect(tr, egui::CornerRadius::same(2), pal.panel_alt, Stroke::new(1.0, s.color), egui::StrokeKind::Inside);
                        painter.text(tr.center(), egui::Align2::CENTER_CENTER, tag_text.as_str(), egui::FontId::proportional(8.0), s.color);
                    }
                }
            }
        }
    }

    // ── Annotation marks ─────────────────────────────────────────────────
    for rid in selected_ids {
        if let Some(nf) = state.notes_map.get(&rid.to_lowercase()) {
            for (_stem, marks) in &nf.bundle.marks {
                for m in marks {
                    // Simple pill rendering at a default position
                    let label_rect = egui::Rect::from_center_size(
                        Pos2::new(inner.right() - 60.0, inner.top() + 20.0 + (marks.len() as f32 * 18.0)),
                        egui::vec2(100.0, 14.0),
                    );
                    if label_rect.bottom() < inner.bottom() {
                        painter.rect(label_rect, egui::CornerRadius::same(3), pal.panel_alt, Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
                        painter.text(label_rect.center(), egui::Align2::CENTER_CENTER, m.text.as_str(), egui::FontId::proportional(8.0), pal.text);
                    }
                }
            }
        }
    }

    // ── Axis labels & ticks ──────────────────────────────────────────────
    let y_title = match view_mode {
        ViewMode::Corrected => "χ (×10^-6 SI)",
        ViewMode::Raw => "χ, uncorrected",
        ViewMode::Norm => "χ/χmax",
        ViewMode::Inverse => "1/χ",
    };

    // X axis label
    painter.text(
        Pos2::new(inner.center().x, plot_rect.max.y - 8.0),
        egui::Align2::CENTER_BOTTOM,
        "Temperature (°C)",
        egui::FontId::proportional(11.0),
        pal.text_muted,
    );

    // Y axis title placed cleanly at top-left above axis ticks
    painter.text(
        Pos2::new(inner.left(), plot_rect.min.y + 8.0),
        egui::Align2::LEFT_TOP,
        y_title,
        egui::FontId::proportional(10.0),
        pal.text_muted,
    );

    // X tick labels
    for &tx in &x_ticks {
        let px = t2p_x(tx, &x_rng, &inner);
        if px >= inner.left() && px <= inner.right() {
            painter.text(
                Pos2::new(px, inner.bottom() + 14.0),
                egui::Align2::CENTER_TOP,
                format!("{:.0}", tx),
                egui::FontId::proportional(9.0),
                pal.text_muted,
            );
        }
    }

    // Y tick labels (primary)
    for &ty in &y_ticks {
        let py = t2p_y(ty, &y_rng, &inner);
        if py >= inner.top() && py <= inner.bottom() {
            painter.text(
                Pos2::new(inner.left() - 4.0, py),
                egui::Align2::RIGHT_CENTER,
                format!("{:.1}", ty),
                egui::FontId::proportional(9.0),
                pal.text_muted,
            );
        }
    }

    // Y tick labels (secondary axis, right side)
    if has_y2 {
        let y_sec_ticks = nice_tick_lo(y_sec, 4);
        for &ty in &y_sec_ticks {
            let py = t2p_y(ty, &y_sec, &inner);
            if py >= inner.top() && py <= inner.bottom() {
                painter.text(
                    Pos2::new(inner.right() + 4.0, py),
                    egui::Align2::LEFT_CENTER,
                    format!("{:.1}", ty),
                    egui::FontId::proportional(9.0),
                    pal.text_muted,
                );
            }
        }
    }

    // ── Alt-key crosshair + readout ──────────────────────────────────────
    if ps.alt_held {
        if let Some(cursor_pos) = plot_response.hover_pos() {
            if cursor_pos.x >= inner.left() && cursor_pos.x <= inner.right()
                && cursor_pos.y >= inner.top() && cursor_pos.y <= inner.bottom()
            {
                // Vertical crosshair line
                painter.line_segment(
                    [Pos2::new(cursor_pos.x, inner.top()), Pos2::new(cursor_pos.x, inner.bottom())],
                    Stroke::new(1.0, Color32::from_rgba_premultiplied(pal.accent[0], pal.accent[1], pal.accent[2], 140)),
                );

                let temp_at_cursor = p2t_x(cursor_pos.x, &x_rng, &inner);
                ps.hovered_temp = Some(temp_at_cursor);

                // Tooltip box
                let tooltip_text = format!("{:.1} °C", temp_at_cursor);
                let tooltip_rect = egui::Rect::from_center_size(
                    Pos2::new(cursor_pos.x + 60.0, inner.top() + 30.0),
                    egui::vec2(tooltip_text.len() as f32 * 7.0 + 12.0, 22.0),
                );
                painter.rect(tooltip_rect, egui::CornerRadius::same(4), pal.panel_alt, Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
                painter.text(
                    tooltip_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    &tooltip_text,
                    egui::FontId::proportional(10.0),
                    pal.text,
                );

                // Interpolate values from visible data series at this temperature
                for s in &series {
                    if !s.is_data { continue; }
                    // Find nearest point (in data space — no axis mapping needed)
                    let mut best_dist = f64::MAX;
                    let mut best_val = 0.0f64;
                    for &(px, py) in &s.pts {
                        let d = (px - temp_at_cursor).abs();
                        if d < best_dist {
                            best_dist = d;
                            best_val = py;
                        }
                    }
                    if best_dist < (x_rng[1] - x_rng[0]) * 0.02 {
                        ps.hovered_value = Some(best_val);
                    }
                }
            }
        }
    }

    // ── Border around plot area ──────────────────────────────────────────
    painter.rect_stroke(
        inner,
        egui::CornerRadius::ZERO,
        Stroke::new(1.0, pal.border_strong),
        egui::StrokeKind::Inside,
    );

    // ── Interaction handling ─────────────────────────────────────────────
    let mut action = PlotAction::None;

    // Right-click drag: box zoom
    if plot_response.dragged() {
        let drag = plot_response.drag_delta();
        if drag.x.abs() > AXIS_ONLY || drag.y.abs() > AXIS_ONLY {
            // Determine if this was a right-drag by checking primary vs secondary
            // For simplicity, treat any large drag as pan
            if plot_response.secondary_clicked() || plot_response.dragged_by(egui::PointerButton::Secondary) {
                // Box zoom handled via drag_start/drag_end set below
            } else {
                // Pan: shift x and y ranges
                let dx = -(drag.x as f64) / (inner.width() as f64) * (x_rng[1] - x_rng[0]);
                let dy = (drag.y as f64) / (inner.height() as f64) * (y_rng[1] - y_rng[0]);
                let new_xr = [x_rng[0] + dx, x_rng[1] + dx];
                let new_yr = [y_rng[0] + dy, y_rng[1] + dy];
                ps.x_range = Some(new_xr);
                if !has_y2 {
                    ps.y_range = Some(new_yr);
                }
                action = PlotAction::Zoomed;
            }
        }
    }

    // Scroll wheel zoom around cursor
    let scroll_delta = ui.input(|i| i.smooth_scroll_delta.y);
    if scroll_delta.abs() > 0.5 {
        if let Some(cursor) = plot_response.hover_pos() {
            if cursor.x >= inner.left() && cursor.x <= inner.right() {
                let factor = if scroll_delta > 0.0 { 0.85 } else { 1.18 };
                let pivot_t = p2t_x(cursor.x, &x_rng, &inner);
                let new_span = (x_rng[1] - x_rng[0]) * factor as f64;
                let ratio = (pivot_t - x_rng[0]) / (x_rng[1] - x_rng[0]).max(f64::EPSILON);
                let new_lo = pivot_t - ratio * new_span;
                let new_hi = pivot_t + (1.0 - ratio) * new_span;
                ps.x_range = Some([new_lo, new_hi]);
                action = PlotAction::Zoomed;
            }
        }
    }

    // Double-click or Esc: reset zoom
    if plot_response.double_clicked() {
        ps.reset_zoom();
        action = PlotAction::Zoomed;
    }

    // Alt + click on curve: add mark or complete link
    if plot_response.clicked() && plot_response.secondary_clicked() == false {
        let modifiers = ui.input(|i| i.modifiers);
        if modifiers.alt && plot_response.hover_pos().map_or(false, |p| {
            p.x >= inner.left() && p.x <= inner.right() && p.y >= inner.top() && p.y <= inner.bottom()
        }) {
            if let Some(cursor) = plot_response.hover_pos() {
                let temp = p2t_x(cursor.x, &x_rng, &inner);
                // Find closest data point across all series
                let mut best_run: Option<String> = None;
                let mut best_idx: Option<usize> = None;
                let mut best_dist = f64::MAX;
                for s in &series {
                    if !s.is_data || s.run_id.is_none() { continue; }
                    for (i, &(px, _)) in s.pts.iter().enumerate() {
                        let d = (px - temp).abs();
                        if d < best_dist {
                            best_dist = d;
                            best_run = s.run_id.clone();
                            best_idx = Some(i);
                        }
                    }
                }
                if best_dist < (x_rng[1] - x_rng[0]) * 0.03 {
                    action = PlotAction::AltClickedPoint {
                        run_id: best_run.unwrap_or_default(),
                        comp: CompMode::In,
                        idx: best_idx.unwrap_or(0),
                        temp,
                        screen_pos: cursor,
                    };
                }
            }
        }
    }

    // Right-drag box zoom with thin threshold for single-axis
    if ui.input(|i| i.pointer.secondary_down()) {
        if ps.drag_start.is_none() {
            if let Some(pos) = plot_response.interact_pointer_pos() {
                ps.drag_start = Some(pos);
                ps.drag_mode = Some(DragMode::BoxZoom);
            }
        }
        if let (Some(start), Some(end)) = (ps.drag_start, plot_response.interact_pointer_pos()) {
            ps.drag_end = Some(end);
            let x_lo = start.x.min(end.x).max(inner.left());
            let x_hi = start.x.max(end.x).min(inner.right());
            let y_lo = start.y.min(end.y).max(inner.top());
            let y_hi = start.y.max(end.y).min(inner.bottom());

            let x_span = (x_hi - x_lo) as f64;
            let y_span = (y_hi - y_lo) as f64;

            // Draw zoom rectangle
            let zoom_rect = Rect::from_two_pos(Pos2::new(x_lo, y_lo), Pos2::new(x_hi, y_hi));
            painter.rect_stroke(
                zoom_rect,
                egui::CornerRadius::ZERO,
                Stroke::new(1.5, pal.accent),
                egui::StrokeKind::Middle,
            );

            // On release: apply zoom
            if x_span >= AXIS_ONLY as f64 || y_span >= AXIS_ONLY as f64 {
                let t_lo = p2t_x(x_lo as f32, &x_rng, &inner);
                let t_hi = p2t_x(x_hi as f32, &x_rng, &inner);
                if x_span >= AXIS_ONLY as f64 {
                    ps.x_range = Some([t_lo, t_hi]);
                    action = PlotAction::Zoomed;
                }
                let v_hi = p2t_y(y_lo as f32, &y_rng, &inner);
                let v_lo = p2t_y(y_hi as f32, &y_rng, &inner);
                if y_span >= AXIS_ONLY as f64 && !has_y2 {
                    ps.y_range = Some([v_lo, v_hi]);
                    action = PlotAction::Zoomed;
                }
            }
        }
    } else {
        ps.drag_start = None;
        ps.drag_end = None;
        ps.drag_mode = None;
    }

    // Reset zoom button when zoomed
    let is_zoomed = ps.x_range.is_some() || ps.y_range.is_some();
    if is_zoomed {
        let btn_rect = Rect::from_min_max(
            plot_rect.max - egui::vec2(80.0, 24.0),
            plot_rect.max - egui::vec2(8.0, 6.0),
        );
        let btn_resp = ui.allocate_rect(btn_rect, egui::Sense::click());
        if btn_resp.clicked() {
            ps.reset_zoom();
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
}
