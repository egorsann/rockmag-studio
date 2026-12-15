//! Curve extraction and analysis (DC linearity, AC saturation, AF demag) for ARM / IRM / AFD series.

use std::cmp::Ordering;
use std::collections::HashSet;

use crate::parser::{fmt_compact, RemanenceStep};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YMetric {
    NormalizedM,
    RawModulus,
    TargetMz,
    VectorDeltaM,
    PerpMxy,
}

impl YMetric {
    pub const ALL: [YMetric; 5] = [
        YMetric::NormalizedM,
        YMetric::RawModulus,
        YMetric::TargetMz,
        YMetric::VectorDeltaM,
        YMetric::PerpMxy,
    ];

    pub fn label(self) -> &'static str {
        match self {
            YMetric::NormalizedM => "Normalized M / Mmax",
            YMetric::RawModulus => "Raw |M| [A/m]",
            YMetric::TargetMz => "Target Axis Mz [A/m]",
            YMetric::VectorDeltaM => "Vector ΔM = |M - M₀| [A/m]",
            YMetric::PerpMxy => "Perpendicular M_xy [A/m]",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnalysisMode {
    #[default]
    Auto,
    DcLinearity,
    AcSaturation,
    AfDemag,
}

impl AnalysisMode {
    pub const ALL: [AnalysisMode; 4] = [
        AnalysisMode::Auto,
        AnalysisMode::DcLinearity,
        AnalysisMode::AcSaturation,
        AnalysisMode::AfDemag,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AnalysisMode::Auto => "Auto",
            AnalysisMode::DcLinearity => "DC Linearity (Rollover)",
            AnalysisMode::AcSaturation => "AC Saturation (Plateau)",
            AnalysisMode::AfDemag => "AF Demag (Wipe)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EffectiveMode {
    Short,
    #[default]
    DcLinearity,
    AcSaturation,
    AfDemag,
}

impl EffectiveMode {
    pub fn label(self) -> &'static str {
        match self {
            EffectiveMode::Short => "Short",
            EffectiveMode::DcLinearity => "DC Linearity (Rollover)",
            EffectiveMode::AcSaturation => "AC Saturation (Plateau)",
            EffectiveMode::AfDemag => "AF Demag (Wipe)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FitZeroMode {
    #[default]
    FixStep0,
    AutoSkipJump,
    FreeIntercept,
}

impl FitZeroMode {
    pub const ALL: [FitZeroMode; 3] = [
        FitZeroMode::FixStep0,
        FitZeroMode::AutoSkipJump,
        FitZeroMode::FreeIntercept,
    ];

    pub fn label(self) -> &'static str {
        match self {
            FitZeroMode::FixStep0 => "Fix Step 0 (anchor)",
            FitZeroMode::AutoSkipJump => "Auto (skip step 0→1 jump)",
            FitZeroMode::FreeIntercept => "Free Intercept",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AnalysisOptions<'a> {
    pub dev_tol_pct: f64,
    pub slope_drop_tol_pct: f64,
    pub custom_range: Option<(usize, usize)>,
    pub volume_scale: f64,
    pub analysis_mode: AnalysisMode,
    pub x_unit: &'a str,
    pub fit_zero_mode: FitZeroMode,
    pub sat_target_pct: f64,
}

impl Default for AnalysisOptions<'static> {
    fn default() -> Self {
        Self {
            dev_tol_pct: 10.0,
            slope_drop_tol_pct: 20.0,
            custom_range: None,
            volume_scale: 1.0,
            analysis_mode: AnalysisMode::Auto,
            x_unit: "µT",
            fit_zero_mode: FitZeroMode::FixStep0,
            sat_target_pct: 95.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct LinearityAnalysis {
    pub is_acquisition: bool,
    pub mode: EffectiveMode,
    pub reason: String,
    pub last_linear_idx: Option<usize>,
    pub first_nonlinear_idx: Option<usize>,
    pub last_linear_x: Option<f64>,
    pub first_nonlinear_x: Option<f64>,
    pub anchor_end_idx: usize,
    pub slope: f64,
    pub intercept: f64,
    pub r2_linear: f64,
    pub r2_full: f64,
    pub y_pred: Vec<f64>,
    pub dev_pct: Vec<f64>,
    pub res_pct_max: Vec<f64>,
    pub local_slopes: Vec<f64>,
    pub slope_ratios: Vec<f64>,
    pub has_residual_offset: bool,
    pub sat_idx: Option<usize>,
    pub sat_x: Option<f64>,
    pub sat_90_x: Option<f64>,
    pub sat_target_y: Option<f64>,
}

pub fn sort_steps(steps: &[RemanenceStep]) -> Vec<RemanenceStep> {
    let mut ordered = steps.to_vec();
    ordered.sort_by(|a, b| {
        a.x_field
            .partial_cmp(&b.x_field)
            .unwrap_or(Ordering::Equal)
            .then_with(|| a.index.cmp(&b.index))
    });
    ordered
}

pub fn extract_xy(
    steps: &[RemanenceStep],
    metric: YMetric,
    subtract_step0: bool,
    volume_scale: f64,
) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let ordered = sort_steps(steps);
    let n = ordered.len();
    let x: Vec<f64> = ordered.iter().map(|s| s.x_field).collect();
    let mx: Vec<f64> = ordered.iter().map(|s| s.mx * volume_scale).collect();
    let my: Vec<f64> = ordered.iter().map(|s| s.my * volume_scale).collect();
    let mz: Vec<f64> = ordered.iter().map(|s| s.mz * volume_scale).collect();
    let mod_vals: Vec<f64> = ordered.iter().map(|s| s.modulus * volume_scale).collect();
    let prec_pct: Vec<f64> = ordered
        .iter()
        .map(|s| s.prec_pct.unwrap_or(f64::NAN))
        .collect();

    let mut y = match metric {
        YMetric::TargetMz => mz,
        YMetric::VectorDeltaM => {
            if n == 0 {
                Vec::new()
            } else {
                let (m0x, m0y, m0z) = (mx[0], my[0], mz[0]);
                (0..n)
                    .map(|i| {
                        let dmx = mx[i] - m0x;
                        let dmy = my[i] - m0y;
                        let dmz = mz[i] - m0z;
                        (dmx * dmx + dmy * dmy + dmz * dmz).sqrt()
                    })
                    .collect()
            }
        }
        YMetric::PerpMxy => (0..n).map(|i| mx[i].hypot(my[i])).collect(),
        YMetric::RawModulus | YMetric::NormalizedM => mod_vals,
    };

    if subtract_step0 && metric != YMetric::VectorDeltaM && n > 0 {
        let y0 = y[0];
        for v in &mut y {
            *v -= y0;
        }
    }

    let mut err_y = vec![f64::NAN; n];
    for i in 0..n {
        if prec_pct[i].is_finite() {
            err_y[i] = y[i].abs() * (prec_pct[i] / 100.0);
        }
    }

    if metric == YMetric::NormalizedM {
        let ymax = y.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
        let scale = if ymax > 0.0 { ymax } else { 1.0 };
        for i in 0..n {
            y[i] /= scale;
            err_y[i] /= scale;
        }
    }

    (x, y, err_y)
}

fn r2_score(y_true: &[f64], y_hat: &[f64]) -> f64 {
    let n = y_true.len();
    if n < 2 {
        return 1.0;
    }
    let mean = y_true.iter().sum::<f64>() / n as f64;
    let ss_res: f64 = y_true
        .iter()
        .zip(y_hat)
        .map(|(yt, yh)| (yt - yh).powi(2))
        .sum();
    let ss_tot: f64 = y_true.iter().map(|yt| (yt - mean).powi(2)).sum();
    if ss_tot <= 1e-30 {
        1.0
    } else {
        1.0 - ss_res / ss_tot
    }
}

fn fit_line(x: &[f64], y: &[f64], anchor_origin: bool) -> (f64, f64) {
    let n = x.len();
    if n < 2 {
        return (0.0, y.first().copied().unwrap_or(0.0));
    }
    if x.iter().all(|&xi| (xi - x[0]).abs() <= 1e-12) {
        return (0.0, y[0]);
    }
    if anchor_origin {
        let (x0, y0) = (x[0], y[0]);
        let mut denom = 0.0;
        let mut num = 0.0;
        for (&xi, &yi) in x.iter().zip(y) {
            let dx = xi - x0;
            let dy = yi - y0;
            denom += dx * dx;
            num += dx * dy;
        }
        let slope = if denom > 0.0 { num / denom } else { 0.0 };
        let intercept = y0 - slope * x0;
        (slope, intercept)
    } else {
        let nf = n as f64;
        let mean_x = x.iter().sum::<f64>() / nf;
        let mean_y = y.iter().sum::<f64>() / nf;
        let mut sxx = 0.0;
        let mut sxy = 0.0;
        for (&xi, &yi) in x.iter().zip(y) {
            let dx = xi - mean_x;
            sxx += dx * dx;
            sxy += dx * (yi - mean_y);
        }
        if sxx.abs() <= 1e-30 {
            return (0.0, mean_y);
        }
        let slope = sxy / sxx;
        let intercept = mean_y - slope * mean_x;
        (slope, intercept)
    }
}

pub fn compute_local_slopes(x: &[f64], y: &[f64]) -> Vec<f64> {
    let n = x.len();
    let mut slopes = vec![f64::NAN; n];
    for i in 1..n {
        let dx = x[i] - x[i - 1];
        if dx.abs() > 1e-12 {
            slopes[i] = (y[i] - y[i - 1]) / dx;
        }
    }
    slopes
}

fn compute_res_pct_max(y: &[f64], y_pred: &[f64]) -> Vec<f64> {
    let ymax = if y.is_empty() {
        1.0
    } else {
        y.iter().map(|v| v.abs()).fold(0.0_f64, f64::max)
    };
    let scale = if ymax > 1e-30 { ymax } else { 1.0 };
    y.iter()
        .zip(y_pred)
        .map(|(&yi, &yp)| (yi - yp) / scale * 100.0)
        .collect()
}

fn detect_effective_mode(
    ordered: &[RemanenceStep],
    y: &[f64],
    x_unit: &str,
    analysis_mode: AnalysisMode,
) -> EffectiveMode {
    match analysis_mode {
        AnalysisMode::DcLinearity => return EffectiveMode::DcLinearity,
        AnalysisMode::AcSaturation => return EffectiveMode::AcSaturation,
        AnalysisMode::AfDemag => return EffectiveMode::AfDemag,
        AnalysisMode::Auto => {}
    }
    if y.len() >= 2 {
        let y_max = y.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if y[y.len() - 1] <= y[0] || (y_max - y[0]) <= 0.0 {
            return EffectiveMode::AfDemag;
        }
    }
    let tags: Vec<String> = ordered
        .iter()
        .map(|s| s.step_tag.to_ascii_uppercase())
        .collect();
    let distinct: HashSet<&str> = tags.iter().map(String::as_str).collect();
    let has_varying_arm = tags.iter().any(|t| t.starts_with("ARM")) && distinct.len() > 1;
    if x_unit == "mT" || has_varying_arm {
        EffectiveMode::AcSaturation
    } else {
        EffectiveMode::DcLinearity
    }
}

pub fn analyze_linearity(
    steps: &[RemanenceStep],
    metric: YMetric,
    subtract_step0: bool,
    opts: AnalysisOptions<'_>,
) -> LinearityAnalysis {
    let ordered = sort_steps(steps);
    let (x, y, _) = extract_xy(&ordered, metric, subtract_step0, opts.volume_scale);
    let n = x.len();
    let local_slopes = compute_local_slopes(&x, &y);

    let max_mod = ordered
        .iter()
        .map(|s| s.modulus)
        .fold(f64::NEG_INFINITY, f64::max);
    let has_residual_offset =
        n >= 2 && ordered[0].modulus.abs() > 0.05 * max_mod && ordered[0].modulus.abs() > 0.0;

    if n < 3 {
        return LinearityAnalysis {
            is_acquisition: false,
            mode: EffectiveMode::Short,
            reason: "Need at least 3 points to analyze curve.".to_string(),
            last_linear_idx: None,
            first_nonlinear_idx: None,
            last_linear_x: None,
            first_nonlinear_x: None,
            anchor_end_idx: n.saturating_sub(1),
            slope: 0.0,
            intercept: y.first().copied().unwrap_or(0.0),
            r2_linear: 1.0,
            r2_full: 1.0,
            y_pred: y,
            dev_pct: vec![0.0; n],
            res_pct_max: vec![0.0; n],
            local_slopes,
            slope_ratios: vec![f64::NAN; n],
            has_residual_offset,
            sat_idx: None,
            sat_x: None,
            sat_90_x: None,
            sat_target_y: None,
        };
    }

    let eff_mode = detect_effective_mode(&ordered, &y, opts.x_unit, opts.analysis_mode);
    let y_max = y.iter().copied().fold(f64::NEG_INFINITY, f64::max);

    // ---------------- AF Demagnetization Mode ----------------
    if eff_mode == EffectiveMode::AfDemag || y[n - 1] <= y[0] || (y_max - y[0]) <= 0.0 {
        let ymax = y.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
        let scale = if ymax > 1e-30 { ymax } else { 1.0 };
        let frac: Vec<f64> = y.iter().map(|v| v.abs() / scale).collect();
        let idx_10 = frac.iter().position(|&f| f <= 0.10);
        let idx_05 = frac.iter().position(|&f| f <= 0.05);
        let w10 = idx_10
            .map(|i| fmt_compact(x[i]))
            .unwrap_or_else(|| "—".to_string());
        let w05 = idx_05
            .map(|i| fmt_compact(x[i]))
            .unwrap_or_else(|| "—".to_string());
        let wipe_idx = idx_05.or(idx_10);
        let reason = format!(
            "AF Demag: final M/Mmax = {:.1}% at {} (≤10% at {w10}, ≤5% at {w05}).",
            frac[n - 1] * 100.0,
            fmt_compact(x[n - 1]),
        );
        let y_zero = vec![0.0; n];
        let res_pct_max: Vec<f64> = frac.iter().map(|&f| f * 100.0).collect();
        return LinearityAnalysis {
            is_acquisition: false,
            mode: EffectiveMode::AfDemag,
            reason,
            last_linear_idx: None,
            first_nonlinear_idx: None,
            last_linear_x: None,
            first_nonlinear_x: None,
            anchor_end_idx: n - 1,
            slope: 0.0,
            intercept: y[0],
            r2_linear: 0.0,
            r2_full: 0.0,
            y_pred: y_zero,
            dev_pct: vec![0.0; n],
            res_pct_max,
            local_slopes,
            slope_ratios: vec![f64::NAN; n],
            has_residual_offset,
            sat_idx: wipe_idx,
            sat_x: wipe_idx.map(|i| x[i]),
            sat_90_x: idx_10.map(|i| x[i]),
            sat_target_y: Some(0.05 * scale),
        };
    }

    // ---------------- AC Acquisition Saturation Mode ----------------
    if eff_mode == EffectiveMode::AcSaturation {
        let ymax = y_max;
        let y_base = y[0];
        let span = if (ymax - y_base) > 1e-30 {
            ymax - y_base
        } else {
            ymax
        };
        let target_frac = opts.sat_target_pct / 100.0;
        let target_y = y_base + target_frac * span;
        let target_90 = y_base + 0.90 * span;

        let sat_idx = y.iter().position(|&v| v >= target_y).unwrap_or(n - 1);
        let idx_90 = y.iter().position(|&v| v >= target_90);
        let sat_x = x[sat_idx];
        let x_90 = idx_90.map(|i| x[i]);

        let still_rising = n >= 2 && (y[n - 1] - y[n - 2]) / span.max(1e-30) > 0.03;
        let rise_note = if still_rising {
            format!(
                " Still rising (+{:.1}% on last step) — consider {}.",
                (y[n - 1] - y[n - 2]) / span * 100.0,
                fmt_compact(x[n - 1]),
            )
        } else {
            String::new()
        };
        let reason = if let Some(x90) = x_90 {
            format!(
                "AC Saturation: reaches 90% at {} and {:.0}% at {} (suggest ACmax ≥ {}).{}",
                fmt_compact(x90),
                opts.sat_target_pct,
                fmt_compact(sat_x),
                fmt_compact(sat_x),
                rise_note,
            )
        } else {
            format!(
                "AC Saturation: reaches {:.0}% at {} (suggest ACmax ≥ {}).{}",
                opts.sat_target_pct,
                fmt_compact(sat_x),
                fmt_compact(sat_x),
                rise_note,
            )
        };
        let y_ref = vec![target_y; n];
        let pct_of_max: Vec<f64> = y
            .iter()
            .map(|&yi| (yi - y_base) / span.max(1e-30) * 100.0)
            .collect();
        let dev_pct: Vec<f64> = pct_of_max
            .iter()
            .map(|&p| p - opts.sat_target_pct)
            .collect();
        return LinearityAnalysis {
            is_acquisition: true,
            mode: EffectiveMode::AcSaturation,
            reason,
            last_linear_idx: None,
            first_nonlinear_idx: None,
            last_linear_x: None,
            first_nonlinear_x: None,
            anchor_end_idx: sat_idx,
            slope: 0.0,
            intercept: y_base,
            r2_linear: 1.0,
            r2_full: 1.0,
            y_pred: y_ref,
            dev_pct,
            res_pct_max: pct_of_max,
            local_slopes,
            slope_ratios: vec![f64::NAN; n],
            has_residual_offset,
            sat_idx: Some(sat_idx),
            sat_x: Some(sat_x),
            sat_90_x: x_90,
            sat_target_y: Some(target_y),
        };
    }

    // ---------------- DC Linearity Mode ----------------
    if let Some((raw_s, raw_e)) = opts.custom_range {
        let s_idx = raw_s.min(n - 2);
        let e_idx = raw_e.max(s_idx + 1).min(n - 1);
        let anchor_custom = opts.fit_zero_mode == FitZeroMode::FixStep0 && s_idx == 0;
        let (slope, intercept) = fit_line(&x[s_idx..=e_idx], &y[s_idx..=e_idx], anchor_custom);
        let y_pred: Vec<f64> = x.iter().map(|&xi| slope * xi + intercept).collect();
        let base_c = if anchor_custom { y[0] } else { intercept };
        let step_floor_c = if n >= 2 {
            (slope * (x[1] - x[0])).abs() * 0.25
        } else {
            1e-12
        }
        .max(1e-12);
        let mut dev_pct: Vec<f64> = (0..n)
            .map(|i| {
                let denom = (y_pred[i] - base_c).abs().max(step_floor_c);
                (y[i] - y_pred[i]) / denom * 100.0
            })
            .collect();
        if anchor_custom {
            dev_pct[0] = 0.0;
        }
        let slope_ratios: Vec<f64> = local_slopes
            .iter()
            .map(|&ls| {
                if slope.abs() > 1e-15 {
                    ls / slope
                } else {
                    f64::NAN
                }
            })
            .collect();
        return LinearityAnalysis {
            is_acquisition: true,
            mode: EffectiveMode::DcLinearity,
            reason: format!(
                "Custom fit over steps {}..{} ({}..{}).",
                s_idx + 1,
                e_idx + 1,
                fmt_compact(x[s_idx]),
                fmt_compact(x[e_idx]),
            ),
            last_linear_idx: Some(e_idx),
            first_nonlinear_idx: (e_idx + 1 < n).then_some(e_idx + 1),
            last_linear_x: Some(x[e_idx]),
            first_nonlinear_x: (e_idx + 1 < n).then_some(x[e_idx + 1]),
            anchor_end_idx: e_idx,
            slope,
            intercept,
            r2_linear: r2_score(&y[s_idx..=e_idx], &y_pred[s_idx..=e_idx]),
            r2_full: r2_score(&y, &y_pred),
            res_pct_max: compute_res_pct_max(&y, &y_pred),
            y_pred,
            dev_pct,
            local_slopes,
            slope_ratios,
            has_residual_offset,
            sat_idx: None,
            sat_x: None,
            sat_90_x: None,
            sat_target_y: None,
        };
    }

    // Determine Step 0 anchoring policy
    let (mut use_anchor_0, mut start_idx) = match opts.fit_zero_mode {
        FitZeroMode::FixStep0 => (true, 0usize),
        FitZeroMode::FreeIntercept => (false, 0usize),
        FitZeroMode::AutoSkipJump => {
            let mut ua0 = true;
            let mut sidx = 0usize;
            if n >= 5 && (x[1] - x[0]).abs() > 1e-12 {
                let s_01 = (y[1] - y[0]) / (x[1] - x[0]);
                let (s_13, _) = fit_line(&x[1..4], &y[1..4], false);
                if s_13.abs() > 1e-15 && (s_01 - s_13).abs() / s_13.abs() > 0.25 {
                    ua0 = false;
                    sidx = 1;
                }
            }
            (ua0, sidx)
        }
    };
    let _ = (&mut use_anchor_0, &mut start_idx);

    let mut anchor_end = if n >= start_idx + 5 {
        (start_idx + 3).min(n - 1)
    } else {
        (start_idx + 2).min(n - 1)
    };
    let (mut slope, mut intercept) =
        fit_line(&x[start_idx..=anchor_end], &y[start_idx..=anchor_end], use_anchor_0);
    let mut y_pred: Vec<f64> = x.iter().map(|&xi| slope * xi + intercept).collect();

    if anchor_end >= start_idx + 3 && slope.abs() > 1e-15 {
        let (s_tight, i_tight) =
            fit_line(&x[start_idx..start_idx + 3], &y[start_idx..start_idx + 3], use_anchor_0);
        let yp_tight: Vec<f64> = x.iter().map(|&xi| s_tight * xi + i_tight).collect();
        let denom_chk = (yp_tight[anchor_end] - y_pred[start_idx]).abs().max(1e-12);
        if (y[anchor_end] - yp_tight[anchor_end]).abs() / denom_chk * 100.0 > opts.dev_tol_pct {
            anchor_end = start_idx + 2;
            slope = s_tight;
            intercept = i_tight;
            y_pred = yp_tight;
        }
    }

    let compute_dev = |yp: &[f64], slp: f64, icp: f64| -> Vec<f64> {
        let ref_base = if use_anchor_0 { y[0] } else { icp };
        let step_floor = if n >= 2 {
            (slp * (x[1] - x[0])).abs() * 0.25
        } else {
            1e-12
        }
        .max(1e-12);
        let mut out: Vec<f64> = (0..n)
            .map(|i| {
                let denom = (yp[i] - ref_base).abs().max(step_floor);
                (y[i] - yp[i]) / denom * 100.0
            })
            .collect();
        if use_anchor_0 && start_idx == 0 {
            out[0] = 0.0;
        } else if start_idx > 0 {
            out[0] = f64::NAN;
        }
        out
    };

    let dev_pct = compute_dev(&y_pred, slope, intercept);
    let slope_ratios: Vec<f64> = local_slopes
        .iter()
        .map(|&ls| {
            if slope.abs() > 1e-15 {
                ls / slope
            } else {
                f64::NAN
            }
        })
        .collect();

    let min_slope_ratio = 1.0 - opts.slope_drop_tol_pct / 100.0;
    let mut first_nl: Option<usize> = None;
    let mut reason_detail = String::new();
    let check_from = (start_idx + 2).max(3);

    for i in check_from..n {
        let dev_exceeded = dev_pct[i].abs() > opts.dev_tol_pct;
        let slope_dropped = slope_ratios[i].is_finite()
            && slope_ratios[i] < min_slope_ratio
            && (i + 1 >= n
                || (slope_ratios[i + 1].is_finite() && slope_ratios[i + 1] < min_slope_ratio));
        if dev_exceeded || slope_dropped {
            first_nl = Some(i);
            let mut reasons = Vec::new();
            if dev_exceeded {
                reasons.push(format!(
                    "initial-tangent dev {:+.1}% exceeds ±{:.0}%",
                    dev_pct[i], opts.dev_tol_pct
                ));
            }
            if slope_dropped {
                reasons.push(format!(
                    "local slope dropped to {:.0}% of initial",
                    slope_ratios[i] * 100.0
                ));
            }
            reason_detail = reasons.join("; ");
            break;
        }
    }

    if first_nl.is_none() {
        let last_lin = n - 1;
        let (slope_lin, intercept_lin) =
            fit_line(&x[start_idx..], &y[start_idx..], use_anchor_0);
        let y_pred_lin: Vec<f64> = x.iter().map(|&xi| slope_lin * xi + intercept_lin).collect();
        let dev_pct_lin = compute_dev(&y_pred_lin, slope_lin, intercept_lin);
        let slope_ratios_lin: Vec<f64> = local_slopes
            .iter()
            .map(|&ls| {
                if slope_lin.abs() > 1e-15 {
                    ls / slope_lin
                } else {
                    f64::NAN
                }
            })
            .collect();
        let r2_lin = r2_score(&y[start_idx..], &y_pred_lin[start_idx..]);
        let r2_full = r2_score(&y, &y_pred_lin);
        return LinearityAnalysis {
            is_acquisition: true,
            mode: EffectiveMode::DcLinearity,
            reason: format!(
                "Linear across steps {}..{} up to {} (R² = {:.4}).",
                start_idx + 1,
                n,
                fmt_compact(x[n - 1]),
                r2_lin
            ),
            last_linear_idx: Some(last_lin),
            first_nonlinear_idx: None,
            last_linear_x: Some(x[last_lin]),
            first_nonlinear_x: None,
            anchor_end_idx: anchor_end,
            slope: slope_lin,
            intercept: intercept_lin,
            r2_linear: r2_lin,
            r2_full,
            res_pct_max: compute_res_pct_max(&y, &y_pred_lin),
            y_pred: y_pred_lin,
            dev_pct: dev_pct_lin,
            local_slopes,
            slope_ratios: slope_ratios_lin,
            has_residual_offset,
            sat_idx: None,
            sat_x: None,
            sat_90_x: None,
            sat_target_y: None,
        };
    }

    let nl_idx = first_nl.unwrap();
    let last_lin = (start_idx + 1).max(nl_idx - 1);
    let (slope_lin, intercept_lin) =
        fit_line(&x[start_idx..=last_lin], &y[start_idx..=last_lin], use_anchor_0);
    let y_pred_lin: Vec<f64> = x.iter().map(|&xi| slope_lin * xi + intercept_lin).collect();
    let dev_pct_lin = compute_dev(&y_pred_lin, slope_lin, intercept_lin);
    let slope_ratios_lin: Vec<f64> = local_slopes
        .iter()
        .map(|&ls| {
            if slope_lin.abs() > 1e-15 {
                ls / slope_lin
            } else {
                f64::NAN
            }
        })
        .collect();
    let r2_lin = r2_score(&y[start_idx..=last_lin], &y_pred_lin[start_idx..=last_lin]);
    let r2_full = r2_score(&y[start_idx..], &y_pred_lin[start_idx..]);
    let offset_note = if start_idx > 0 {
        " (fit from step 2 due to step 0→1 jump)"
    } else {
        ""
    };

    LinearityAnalysis {
        is_acquisition: true,
        mode: EffectiveMode::DcLinearity,
        reason: format!(
            "Stops after step {} (X = {}): step {} (X = {}) {}{}.",
            last_lin + 1,
            fmt_compact(x[last_lin]),
            nl_idx + 1,
            fmt_compact(x[nl_idx]),
            reason_detail,
            offset_note,
        ),
        last_linear_idx: Some(last_lin),
        first_nonlinear_idx: Some(nl_idx),
        last_linear_x: Some(x[last_lin]),
        first_nonlinear_x: Some(x[nl_idx]),
        anchor_end_idx: anchor_end,
        slope: slope_lin,
        intercept: intercept_lin,
        r2_linear: r2_lin,
        r2_full,
        res_pct_max: compute_res_pct_max(&y, &y_pred_lin),
        y_pred: y_pred_lin,
        dev_pct: dev_pct_lin,
        local_slopes,
        slope_ratios: slope_ratios_lin,
        has_residual_offset,
        sat_idx: None,
        sat_x: None,
        sat_90_x: None,
        sat_target_y: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_synthetic_fully_linear_curve() {
        let xs = [0.0, 25.0, 50.0, 100.0, 200.0, 300.0, 400.0, 500.0];
        let steps: Vec<RemanenceStep> = xs
            .iter()
            .enumerate()
            .map(|(i, &x)| RemanenceStep {
                index: i,
                file_order: i,
                specimen: "SYN".into(),
                step_tag: "ARM180".into(),
                x_field: x,
                mz: 0.01 * x,
                modulus: 0.01 * x,
                ..Default::default()
            })
            .collect();
        let ana = analyze_linearity(&steps, YMetric::RawModulus, false, AnalysisOptions::default());
        assert!(ana.is_acquisition);
        assert_eq!(ana.mode, EffectiveMode::DcLinearity);
        assert!(ana.first_nonlinear_idx.is_none());
        assert_eq!(ana.last_linear_x, Some(500.0));
        assert!((ana.r2_linear - 1.0).abs() < 1e-6);
    }

    #[test]
    fn test_rollover_detection() {
        let xs = [0.0, 5.0, 10.0, 20.0, 40.0, 60.0, 100.0, 200.0];
        let ys = [0.0, 0.05, 0.10, 0.20, 0.40, 0.50, 0.65, 0.75];
        let steps: Vec<RemanenceStep> = xs
            .iter()
            .zip(ys)
            .enumerate()
            .map(|(i, (&x, y))| RemanenceStep {
                index: i,
                x_field: x,
                mz: y,
                modulus: y,
                ..Default::default()
            })
            .collect();
        let ana = analyze_linearity(&steps, YMetric::RawModulus, false, AnalysisOptions::default());
        assert!(ana.is_acquisition);
        assert_eq!(ana.last_linear_x, Some(40.0));
        assert_eq!(ana.first_nonlinear_x, Some(60.0));
    }

    #[test]
    fn test_demag_decreasing_curve() {
        let xs = [0.0, 10.0, 20.0, 40.0];
        let ys = [1.0, 0.8, 0.5, 0.04];
        let steps: Vec<RemanenceStep> = xs
            .iter()
            .zip(ys)
            .enumerate()
            .map(|(i, (&x, y))| RemanenceStep {
                index: i,
                x_field: x,
                modulus: y,
                mz: y,
                ..Default::default()
            })
            .collect();
        let ana = analyze_linearity(&steps, YMetric::RawModulus, false, AnalysisOptions::default());
        assert!(!ana.is_acquisition);
        assert_eq!(ana.mode, EffectiveMode::AfDemag);
        assert_eq!(ana.sat_x, Some(40.0));
    }

    #[test]
    fn test_ac_saturation_and_fit_zero_modes() {
        assert_eq!(FitZeroMode::ALL[0], FitZeroMode::FixStep0);
        let ac_xs = [0.0, 5.0, 10.0, 20.0, 30.0, 50.0, 70.0, 90.0, 120.0, 150.0, 200.0];
        let ac_ys = [0.0, 0.25, 0.45, 0.65, 0.78, 0.88, 0.92, 0.94, 0.96, 0.985, 1.0];
        let ac_steps: Vec<RemanenceStep> = ac_xs
            .iter()
            .zip(ac_ys)
            .enumerate()
            .map(|(i, (&x, y))| RemanenceStep {
                index: i,
                file_order: i,
                specimen: "AC1".into(),
                step_tag: format!("ARM{}", x as i32),
                x_field: x,
                mz: y,
                modulus: y,
                ..Default::default()
            })
            .collect();
        let sat = analyze_linearity(
            &ac_steps,
            YMetric::NormalizedM,
            false,
            AnalysisOptions {
                x_unit: "mT",
                sat_target_pct: 95.0,
                ..Default::default()
            },
        );
        assert_eq!(sat.mode, EffectiveMode::AcSaturation);
        assert_eq!(sat.sat_x, Some(120.0));
        assert_eq!(sat.sat_90_x, Some(70.0));

        // FitZeroMode comparison when step 0 has a residual jump
        let dc_xs = [0.0, 5.0, 10.0, 20.0, 40.0, 60.0, 100.0];
        let dc_ys = [0.05, 0.20, 0.25, 0.35, 0.55, 0.65, 0.75];
        let dc_steps: Vec<RemanenceStep> = dc_xs
            .iter()
            .zip(dc_ys)
            .enumerate()
            .map(|(i, (&x, y))| RemanenceStep {
                index: i,
                x_field: x,
                mz: y,
                modulus: y,
                ..Default::default()
            })
            .collect();
        let a_fix = analyze_linearity(
            &dc_steps,
            YMetric::RawModulus,
            false,
            AnalysisOptions {
                fit_zero_mode: FitZeroMode::FixStep0,
                ..Default::default()
            },
        );
        let a_free = analyze_linearity(
            &dc_steps,
            YMetric::RawModulus,
            false,
            AnalysisOptions {
                fit_zero_mode: FitZeroMode::FreeIntercept,
                ..Default::default()
            },
        );
        let a_auto = analyze_linearity(
            &dc_steps,
            YMetric::RawModulus,
            false,
            AnalysisOptions {
                fit_zero_mode: FitZeroMode::AutoSkipJump,
                ..Default::default()
            },
        );
        assert!(a_free.intercept > a_fix.intercept);
        assert!((a_fix.slope - a_free.slope).abs() > 1e-4);
        assert!(a_auto.reason.contains("step 0→1 jump"));
        assert!(a_fix.res_pct_max.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn test_volume_correction_scaling() {
        let xs = [0.0, 5.0, 10.0, 20.0, 40.0, 60.0];
        let ys = [0.0, 0.05, 0.10, 0.20, 0.40, 0.50];
        let steps: Vec<RemanenceStep> = xs
            .iter()
            .zip(ys)
            .enumerate()
            .map(|(i, (&x, y))| RemanenceStep {
                index: i,
                x_field: x,
                mz: y,
                modulus: y,
                ..Default::default()
            })
            .collect();
        let vscale = 10.0 / 3.375;
        let (_, y_raw, _) = extract_xy(&steps, YMetric::RawModulus, false, 1.0);
        let (_, y_corr, _) = extract_xy(&steps, YMetric::RawModulus, false, vscale);
        assert!(((y_corr[5] / y_raw[5]) - vscale).abs() < 1e-6);

        let a_raw = analyze_linearity(&steps, YMetric::RawModulus, false, AnalysisOptions::default());
        let a_corr = analyze_linearity(
            &steps,
            YMetric::RawModulus,
            false,
            AnalysisOptions {
                volume_scale: vscale,
                ..Default::default()
            },
        );
        assert_eq!(a_raw.last_linear_x, a_corr.last_linear_x);
        assert!(((a_corr.slope / a_raw.slope) - vscale).abs() < 1e-6);
    }
}
