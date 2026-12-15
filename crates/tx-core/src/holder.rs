//! holder.rs — empty-holder correction for KLY5 / MFK thermomagnetic runs
//! (.cur = high-T furnace, .clw = low-T cryostat).
//!
//! The empty-holder correction:
//!   CSUSC(i) = TSUSC(i) − holder(T(i))    heating and cooling branches kept separate
//!   NSUSC(i) = CSUSC(i) / max(CSUSC)      signed (algebraic) maximum

use crate::parser::*;

// ====================================================================== types

/// How the empty holder's TSUSC trace is smoothed before subtraction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SmoothingMode {
    /// Raw measured values, no smoothing.
    None,
    /// Running mean over *N* points (centred window, edges copied from the
    /// nearest full window).
    Smooth(usize),
    /// The smoothing already stored in the file's CSUSC column; falls back to
    /// `running_mean` with N = 5 when nothing is stored.
    Stored,
}

/// How a dry run is chosen for a sample measurement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PairingRule {
    /// Nearest in time (by absolute difference).
    Nearest,
    /// Latest holder at or before the sample; falls back to `Nearest` when no
    /// holder precedes.
    Preceding,
}

/// Result of correcting one curve against an empty-holder run.
#[derive(Debug, Clone)]
pub struct CorrectedCurve {
    pub temp: Vec<f32>,
    pub time: Vec<f32>,
    pub tsusc: Vec<f32>,
    pub holder: Vec<f32>,
    pub csusc: Vec<f32>,
    pub nsusc: Vec<f32>,
    pub segment: Vec<Segment>,
    /// Per-point flag: true when the sample temperature falls outside the
    /// holder's measured range (clamped to the end value).
    pub outside: Vec<bool>,
    /// How many points are colder than the holder's range.
    pub cold_count: usize,
    /// How many points are hotter than the holder's range.
    pub warm_count: usize,
    /// Holder temperature extremes.
    pub holder_tmin: f32,
    pub holder_tmax: f32,
    /// Mean and maximum absolute difference from the stored CSUSC column (when
    /// the file carries one).
    pub compare_mean: Option<f64>,
    pub compare_max: Option<f64>,
}

/// A corrected run: in-phase against the holder's in-phase trace, and — when
/// both _Im files are present — out-of-phase against the holder's _Im trace.
#[derive(Debug, Clone)]
pub struct CorrectedRun {
    pub cin: CorrectedCurve,
    pub cout: Option<CorrectedCurve>,
}

/// One entry in the sources manifest produced by [`sources_manifest`].
#[derive(Debug, Clone)]
pub struct SourceEntry {
    /// Stem of the sample curve file.
    pub stem: String,
    /// Sample raw temperature value (°C).
    pub temp: f32,
    /// Corrected chi value (× 10⁻⁶ SI).
    pub csusc: f32,
    /// Holder value subtracted at this temperature.
    pub holder: f32,
}

/// One branch in temperature-sorted order with lightly smoothed chi.
#[derive(Debug, Clone)]
pub struct Branch {
    pub kind: Segment,
    /// Indices into the original arrays (heating first, then cooling).
    pub indices: Vec<usize>,
    pub temps: Vec<f32>,
    pub chis: Vec<f32>,
    /// Smoothed chi (centred mean of 5 points).
    pub smoothed: Vec<f32>,
}

// ====================================================================== helpers

fn argmax(a: &[f32]) -> usize {
    let mut k = 0;
    for i in 1..a.len() {
        if a[i] > a[k] {
            k = i;
        }
    }
    k
}

/// Round to `d` decimal places, matching the half-away-from-zero rounding used
/// by the instrument firmware (curlib `round`).
pub fn round(v: f32, d: u32) -> f32 {
    let f = 10f32.powi(d as i32);
    if v >= 0.0 {
        (v * f + 1e-9).round() / f
    } else {
        (v * f - 1e-9).round() / f
    }
}

/// Split a temperature sequence into heating / cooling segments at the maximum
/// temperature.  A unimodal run produces one heating branch and one cooling
/// branch; a run that only warms up is entirely heating.
pub fn segments(temps: &[f32]) -> Vec<Segment> {
    if temps.is_empty() {
        return vec![];
    }
    let k = argmax(temps);
    temps
        .iter()
        .enumerate()
        .map(|(i, _)| {
            if i <= k {
                Segment::Heating
            } else {
                Segment::Cooling
            }
        })
        .collect()
}

/// Index of the value nearest to `target`.
pub fn nearest_index(values: &[f32], target: f32) -> usize {
    let mut k = 0;
    for i in 1..values.len() {
        if (values[i] - target).abs() < (values[k] - target).abs() {
            k = i;
        }
    }
    k
}

/// Median of a slice.
fn median(a: &[f64]) -> f64 {
    let mut s = a.to_vec();
    s.sort_by(|x, y| x.partial_cmp(y).unwrap());
    let m = s.len() / 2;
    if s.is_empty() {
        0.0
    } else if s.len() % 2 == 1 {
        s[m]
    } else {
        (s[m - 1] + s[m]) / 2.0
    }
}

/// Noise sigma from second differences (robust: MAD of |d − median(d)|).
pub fn noise_sigma(ys: &[f32]) -> f64 {
    if ys.len() < 3 {
        return 0.0;
    }
    let d: Vec<f64> = (1..ys.len() - 1)
        .map(|i| {
            ys[i - 1] as f64 - 2.0 * ys[i] as f64 + ys[i + 1] as f64
        })
        .collect();
    if d.is_empty() {
        return 0.0;
    }
    let m = median(&d);
    let mad: Vec<f64> = d.iter().map(|v| (*v - m).abs()).collect();
    (1.4826 * median(&mad)) / f64::sqrt(6.0)
}

// ====================================================================== smoothing

/// Running mean: N-point centred window over `values`.  Edge values are copied
/// from the nearest full window.  Result is rounded to 0.01.
///
/// An even `n` is incremented to the next odd number so that the window stays
/// centred.
pub fn running_mean(values: &[f32], n: usize) -> Vec<f32> {
    let mut n = n.max(1);
    if n % 2 == 0 {
        n += 1;
    }
    let total = values.len();
    if total == 0 {
        return vec![];
    }
    if total < n {
        let m: f32 = values.iter().sum::<f32>() / total as f32;
        return values.iter().map(|_| round(m, 2)).collect();
    }

    let h = n / 2;
    let mut out = values.to_vec();
    // initial window sum (first n points)
    let mut s: f64 = values[..n].iter().map(|&v| v as f64).sum();

    for i in h..total - h {
        if i > h {
            s += values[i + h] as f64 - values[i - h - 1] as f64;
        }
        out[i] = round((s / n as f64) as f32, 2);
    }

    // edges: copy from the nearest full window
    for i in 0..h {
        out[i] = out[h];
        out[total - 1 - i] = out[total - 1 - h];
    }

    out
}

/// Does the curve carry a meaningful stored CSUSC column?
pub fn has_stored_smoothing(rows: &[CurveRow]) -> bool {
    rows.iter()
        .any(|r| r.csusc.abs() > 5e-3)
}

/// Width of the running mean that reproduces the file's stored smoothing, or 0.
pub fn stored_smoothing_n(rows: &[CurveRow]) -> usize {
    if !has_stored_smoothing(rows) {
        return 0;
    }
    let ts: Vec<f32> = rows.iter().map(|r| r.tsusc).collect();
    let mut n = 1;
    while n <= 31 {
        let sm = running_mean(&ts, n);
        if sm.len() == rows.len()
            && sm
                .iter()
                .zip(rows.iter())
                .all(|(v, r)| (*v - r.csusc).abs() < 0.006)
        {
            return n;
        }
        n += 2;
    }
    0
}

/// The values subtracted from the sample: the holder's TSUSC trace smoothed
/// according to `mode`.
pub fn holder_values(rows: &[CurveRow], mode: SmoothingMode) -> Vec<f32> {
    let ts: Vec<f32> = rows.iter().map(|r| r.tsusc).collect();
    match mode {
        SmoothingMode::None => ts,
        SmoothingMode::Smooth(n) => running_mean(&ts, n),
        SmoothingMode::Stored => {
            if has_stored_smoothing(rows) {
                rows.iter().map(|r| r.csusc).collect()
            } else {
                running_mean(&ts, 5)
            }
        }
    }
}

// ====================================================================== interpolation

/// Closure that linearly interpolates `xs → ys`, clamped to the end values.
pub struct Interp {
    x: Vec<f32>,
    y: Vec<f32>,
}

impl Interp {
    /// Build from paired data (will be sorted by `x`).
    pub fn new(xs: &[f32], ys: &[f32]) -> Self {
        let mut order: Vec<usize> = (0..xs.len()).collect();
        order.sort_by(|&a, &b| xs[a].partial_cmp(&xs[b]).unwrap());
        Interp {
            x: order.iter().map(|&i| xs[i]).collect(),
            y: order.iter().map(|&i| ys[i]).collect(),
        }
    }

    pub fn eval(&self, x: f32) -> f32 {
        if self.x.is_empty() {
            return f32::NAN;
        }
        if x <= self.x[0] {
            return self.y[0];
        }
        let last = self.x.len() - 1;
        if x >= self.x[last] {
            return self.y[last];
        }
        // binary search: first index whose x > query
        let hi = {
            let mut lo = 0;
            let mut hi = last;
            while hi - lo > 1 {
                let m = (lo + hi) / 2;
                if self.x[m] <= x {
                    lo = m;
                } else {
                    hi = m;
                }
            }
            hi
        };
        let lo = hi - 1;
        if self.x[hi] == self.x[lo] {
            self.y[lo]
        } else {
            self.y[lo] + (self.y[hi] - self.y[lo]) * (x - self.x[lo]) / (self.x[hi] - self.x[lo])
        }
    }
}

/// Branch-aware holder lookup: returns a closure that, given a sample
/// temperature, interpolates the holder trace along `temps → values`.
///
/// When `heating` is true, temperatures are expected in increasing order and
/// only pairs where `temps[j-1] <= x < temps[j]` are used (the *first* such
/// pair in measurement order).  When false (cooling branch), temperatures are
/// decreasing and the first pair with `temps[j] < x <= temps[j-1]` is used.
/// Outside the range the end value is returned.
pub fn branch_lookup<'a>(temps: &'a [f32], values: &'a [f32], heating: bool) -> Box<dyn Fn(f32) -> f32 + 'a> {
    let n = temps.len();
    if n == 0 {
        return Box::new(|_| f32::NAN);
    }
    // Pre-sorted copies for fallback interpolation.
    let sorted_interp = Interp::new(temps, values);

    Box::new(move |x: f32| -> f32 {
        if heating {
            // below first point → clamp
            if temps[0] >= x {
                return values[0];
            }
            // above last point → clamp
            if temps[n - 1] <= x {
                return values[n - 1];
            }
        } else {
            // cooling: temps expected decreasing, but check both ends.
            if temps[0] <= x {
                return values[0];
            }
            if temps[n - 1] >= x {
                return values[n - 1];
            }
        }

        // walk in measurement order for the *first* bracketing pair
        for j in 1..n {
            let inside = if heating {
                temps[j - 1] <= x && x < temps[j]
            } else {
                temps[j] < x && x <= temps[j - 1]
            };
            if !inside {
                continue;
            }
            // linear interpolation between the two bracketing points
            let dt = temps[j] - temps[j - 1];
            if dt == 0.0 {
                return values[j];
            }
            let a = (values[j] - values[j - 1]) / dt;
            let b = values[j] - a * temps[j];
            return a * x + b;
        }
        // no bracketing pair found in measurement order: fallback
        sorted_interp.eval(x)
    })
}

// ====================================================================== holder trace

/// The smoothed holder trace evaluated at each of the sample's temperatures,
/// with heating and cooling branches kept separate (the furnace/cryostat
/// behaves differently going up vs. coming down).
pub fn holder_trace(
    holder_rows: &[CurveRow],
    sample_temps: &[f32],
    smooth: SmoothingMode,
) -> (Vec<f32>, f32, f32, Vec<bool>) {
    let h_t: Vec<f32> = holder_rows.iter().map(|r| r.temp).collect();
    let h_s = holder_values(holder_rows, smooth);

    if h_t.is_empty() || sample_temps.is_empty() {
        return (
            vec![f32::NAN; sample_temps.len()],
            f32::NAN,
            f32::NAN,
            vec![false; sample_temps.len()],
        );
    }

    // split holder at its maximum temperature → heating vs. cooling branch
    let hk = argmax(&h_t);
    let sk = argmax(sample_temps);

    let heat_t = &h_t[..=hk];
    let heat_s = &h_s[..=hk];
    let cool_t = &h_t[hk + 1..];
    let cool_s = &h_s[hk + 1..];

    let heat_fn = branch_lookup(heat_t, heat_s, true);
    let cool_fn = if cool_t.is_empty() {
        None
    } else {
        Some(branch_lookup(cool_t, cool_s, false))
    };

    let trace: Vec<f32> = sample_temps
        .iter()
        .enumerate()
        .map(|(i, &t)| {
            if i <= sk {
                heat_fn(t)
            } else if let Some(ref cf) = cool_fn {
                cf(t)
            } else {
                heat_fn(t)
            }
        })
        .collect();

    let tmin = h_t.iter().cloned().fold(f32::INFINITY, f32::min);
    let tmax = h_t.iter().cloned().fold(f32::NEG_INFINITY, f32::max);

    // outside: true when the sample temperature is colder or hotter than any
    // holder measurement.
    let outside: Vec<bool> = sample_temps
        .iter()
        .map(|&t| t < tmin - 0.05 || t > tmax + 0.05)
        .collect();

    (trace, tmin, tmax, outside)
}

// ====================================================================== correction

/// Correct one curve against one empty-holder run.
pub fn correct_curve(sample: &ParsedCurve, holder: &ParsedCurve, smooth: SmoothingMode) -> CorrectedCurve {
    let rows = &sample.rows;
    let temp: Vec<f32> = rows.iter().map(|r| r.temp).collect();
    let time: Vec<f32> = rows.iter().map(|r| r.time).collect();
    let tsusc: Vec<f32> = rows.iter().map(|r| r.tsusc).collect();

    let (holder_trace_vals, holder_tmin, holder_tmax, outside) =
        holder_trace(&holder.rows, &temp, smooth);

    let csusc: Vec<f32> = tsusc
        .iter()
        .zip(holder_trace_vals.iter())
        .map(|(v, h)| round(v - h, 2))
        .collect();

    let smax = csusc.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
    let nsusc: Vec<f32> = if smax > 0.0 {
        csusc.iter().map(|v| round(v / smax, 3)).collect()
    } else {
        vec![0.0; csusc.len()]
    };

    let seg = segments(&temp);

    // compare against stored CSUSC when present
    let has_stored = rows.iter().any(|r| r.csusc.abs() > 5e-3);
    let (compare_mean, compare_max) = if has_stored && csusc.len() == rows.len() {
        let diffs: Vec<f64> = rows
            .iter()
            .zip(csusc.iter())
            .map(|(r, c)| (*c - r.csusc).abs() as f64)
            .collect();
        let mean = diffs.iter().sum::<f64>() / diffs.len() as f64;
        let max = diffs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        (Some(mean), Some(max))
    } else {
        (None, None)
    };

    // Cold/warm counts: colder / hotter than the holder's measured range.
    let (cold_count, warm_count) = {
        let mut c = 0usize;
        let mut w = 0usize;
        for &t in &temp {
            if t < holder_tmin - 0.05 {
                c += 1;
            } else if t > holder_tmax + 0.05 {
                w += 1;
            }
        }
        (c, w)
    };

    CorrectedCurve {
        temp: temp.clone(),
        time: time.clone(),
        tsusc: tsusc.clone(),
        holder: holder_trace_vals,
        csusc: csusc.clone(),
        nsusc,
        segment: seg,
        outside,
        cold_count,
        warm_count,
        holder_tmin,
        holder_tmax,
        compare_mean,
        compare_max,
    }
}

/// Correct a full run: in-phase against the holder's in-phase trace and — when
/// both _Im files exist — out-of-phase against the holder's _Im trace.
pub fn correct_run(
    curve: &ParsedCurve,
    curve_im: Option<&ParsedCurve>,
    holder: &ParsedCurve,
    holder_im: Option<&ParsedCurve>,
    smooth: SmoothingMode,
) -> CorrectedRun {
    let cin = correct_curve(curve, holder, smooth);
    let cout = match (curve_im, holder_im) {
        (Some(ci), Some(hi)) => Some(correct_curve(ci, hi, smooth)),
        _ => None,
    };
    CorrectedRun { cin, cout }
}

// ====================================================================== pairing

/// Pick the dry run for a sample: same kind (HT / LT), nearest in time (or
/// latest at or before the sample with `PairingRule::Preceding`).
pub fn pair_dry_run(
    sample_time: Option<i64>,
    candidates: &[(String, Option<i64>)],
    rule: PairingRule,
) -> Option<String> {
    if candidates.is_empty() {
        return None;
    }

    let dated: Vec<&(String, Option<i64>)> = candidates
        .iter()
        .filter(|(_, t)| t.is_some())
        .collect();

    let sample_time = match (sample_time, dated.first()) {
        (Some(st), _) => st,
        (None, Some(_)) => {
            // undated sample: pick the newest holder
            return dated
                .iter()
                .max_by_key(|(_, t)| t.unwrap_or(0))
                .map(|(name, _)| name.clone());
        }
        (None, None) => return None,
    };

    match rule {
        PairingRule::Preceding => {
            // first try: latest at or before the sample
            let before: Vec<_> = dated
                .iter()
                .copied()
                .filter(|(_, t)| t.unwrap_or(0) <= sample_time)
                .collect();
            if !before.is_empty() {
                return before
                    .into_iter()
                    .max_by_key(|(_, t)| t.unwrap_or(0))
                    .map(|(name, _)| name.clone());
            }
            // nothing earlier: fall through to nearest
        }
        PairingRule::Nearest => {}
    }

    // Nearest by absolute time difference.
    dated
        .iter()
        .min_by_key(|(_, t)| {
            let diff = (t.unwrap_or(0) - sample_time).abs();
            (diff, t.unwrap_or(0))
        })
        .map(|(name, _)| name.clone())
}

// ====================================================================== curve features

/// Group temperatures / chi values into heating and cooling branches sorted by
/// temperature, each lightly smoothed (centred mean of 5 points).
pub fn branches_by_t(temps: &[f32], chis: &[f32], seg: &[Segment]) -> Vec<Branch> {
    let mut out = Vec::new();

    for &kind in &[Segment::Heating, Segment::Cooling] {
        let indices: Vec<usize> = (0..temps.len())
            .filter(|&i| seg[i] == kind && chis[i].is_finite())
            .collect();
        if indices.len() < 15 {
            continue;
        }

        // sort by temperature
        let mut sorted = indices.clone();
        sorted.sort_by(|&a, &b| temps[a].partial_cmp(&temps[b]).unwrap());

        let bt: Vec<f32> = sorted.iter().map(|&i| temps[i]).collect();
        let bc: Vec<f32> = sorted.iter().map(|&i| chis[i]).collect();

        // centred mean of 5 (light smoothing)
        let smoothed: Vec<f32> = bc
            .iter()
            .enumerate()
            .map(|(k, _)| {
                let a = k.saturating_sub(2);
                let b = (k + 2).min(bc.len() - 1);
                let sum: f32 = bc[a..=b].iter().sum();
                sum / (b - a + 1) as f32
            })
            .collect();

        out.push(Branch {
            kind,
            indices: sorted,
            temps: bt,
            chis: bc,
            smoothed,
        });
    }

    out
}

/// Hopkinson peaks: a maximum of chi just below a Curie point — above the curve
/// 40–120 °C colder by ≥ 4 %, and followed within 60 °C by a drop to ≤ 60 %.
pub fn hopkinson_peaks(temps: &[f32], chis: &[f32], seg: &[Segment]) -> Vec<PeakHit> {
    const WINDOWS: &[(f32, f32)] = &[(250.0, 360.0), (500.0, 600.0)];
    let mut out = Vec::new();

    for br in branches_by_t(temps, chis, seg) {
        let mut last_t: Option<f32> = None;
        for k in 0..br.temps.len() {
            let t = br.temps[k];
            let y = br.smoothed[k];
            if y <= 0.0 {
                continue;
            }

            let mut is_max = true;
            let mut min_after = f32::INFINITY;
            let mut below_sum = 0.0f32;
            let mut below_cnt = 0u32;

            for j in 0..br.temps.len() {
                let d = br.temps[j] - t;
                if d.abs() <= 15.0 && br.smoothed[j] > y {
                    is_max = false;
                    break;
                }
                if d > 0.0 && d <= 60.0 {
                    min_after = min_after.min(br.smoothed[j]);
                }
                if d >= -120.0 && d <= -40.0 {
                    below_sum += br.smoothed[j];
                    below_cnt += 1;
                }
            }

            if !is_max || min_after > 0.6 * y || below_cnt < 3 {
                continue;
            }
            let base = below_sum / below_cnt as f32;
            if y < 1.04 * base {
                continue;
            }

            // avoid two peaks within 15 °C
            if let Some(lt) = last_t {
                if (t - lt).abs() < 15.0 {
                    continue;
                }
            }

            // check Hopkinson window membership
            let in_window = WINDOWS.iter().any(|&(a, b)| t >= a && t <= b);
            if !in_window {
                continue;
            }

            out.push(PeakHit {
                t,
                chi: chis[br.indices[k]],
                branch: br.kind,
                index: br.indices[k],
            });
            last_t = Some(t);
        }
    }

    out
}

/// A detected Hopkinson peak.
#[derive(Debug, Clone)]
pub struct PeakHit {
    pub t: f32,
    pub chi: f32,
    pub branch: Segment,
    pub index: usize,
}

/// Steepest changes of chi with temperature (Curie points, Verwey steps): the
/// steepest spot of each stretch where chi changes by ≥ 25 % within ±15 °C.
pub fn steep_changes(temps: &[f32], chis: &[f32], seg: &[Segment]) -> Vec<SteepHit> {
    let mut out = Vec::new();

    for br in branches_by_t(temps, chis, seg) {
        // helper: smoothed Y at temperature t (linear between neighbours)
        let at = |t: f32| -> f32 {
            let mut j = 0;
            while j < br.temps.len() - 1 && br.temps[j + 1] < t {
                j += 1;
            }
            if j >= br.temps.len() - 1 || (br.temps[j + 1] - br.temps[j]).abs() < 1e-9 {
                return br.smoothed[j];
            }
            let f = ((t - br.temps[j]) / (br.temps[j + 1] - br.temps[j])).clamp(0.0, 1.0);
            br.smoothed[j] + f * (br.smoothed[j + 1] - br.smoothed[j])
        };

        let scale = br
            .smoothed
            .iter()
            .fold(0.0f32, |a, v| a.abs().max(*v))
            .max(1.0);

        struct Hit {
            t: f32,
            d: f64,
        }

        let mut hits = Vec::new();
        for k in 0..br.temps.len() {
            let t = br.temps[k];
            // skip the first and last 15 °C (no bracketing)
            if t - 15.0 < br.temps[0] || t + 15.0 > *br.temps.last().unwrap() {
                continue;
            }
            // skip start-up (first/last 25 °C of a branch)
            if br.kind == Segment::Heating && t - br.temps[0] < 25.0 {
                continue;
            }
            if br.kind == Segment::Cooling
                && br.temps[br.temps.len() - 1] - t < 25.0
            {
                continue;
            }

            let a = at(t - 15.0);
            let b = at(t + 15.0);
            let d = (b - a) as f64;
            let threshold = 0.25 * a.abs().max(b.abs()) as f64;
            if d.abs() >= threshold && d.abs() >= 0.08 * scale as f64 {
                hits.push(Hit { t, d });
            }
        }

        // group consecutive same-direction hits and keep the steepest per group
        let mut group: Vec<Hit> = Vec::new();
        let flush_group = |group: &Vec<Hit>, out: &mut Vec<SteepHit>| {
            if group.is_empty() {
                return;
            }
            let best = group.iter().max_by(|a, b| a.d.abs().partial_cmp(&b.d.abs()).unwrap());
            if let Some(b) = best {
                out.push(SteepHit {
                    t: b.t,
                    branch: br.kind,
                    direction: if b.d < 0.0 { -1 } else { 1 },
                });
            }
        };

        for h in &hits {
            let same_dir = group
                .first()
                .map_or(true, |g0| h.d.signum() == g0.d.signum());
            let close = group.is_empty() || (h.t - group.last().unwrap().t).abs() <= 15.0;
            if !group.is_empty() && (!close || !same_dir) {
                flush_group(&group, &mut out);
                group.clear();
            }
            group.push(Hit { t: h.t, d: h.d });
        }
        flush_group(&group, &mut out);
    }

    out
}

/// A detected steep change.
#[derive(Debug, Clone)]
pub struct SteepHit {
    pub t: f32,
    pub branch: Segment,
    /// −1 when chi falls with rising temperature, +1 when it rises.
    pub direction: i32,
}

// ====================================================================== mineral mixing

/// Susceptibility of a mineral mix at temperature `t` (°C).  Paramagnetic
/// minerals follow Curie–Weiss from their value at `ref_t`; diamagnetic
/// minerals contribute a constant.
pub fn mix_chi(mix: &[(f32, f32, Option<f32>)], t: f32, ref_t: f32) -> f64 {
    let mut s = 0.0;
    for &(pct, k, theta) in mix {
        let f = (pct as f64) / 100.0;
        if f == 0.0 {
            continue;
        }
        match theta {
            None | Some(0.0) if k <= 0.0 => s += f * k as f64,
            _ => {
                let theta = theta.unwrap_or(0.0);
                let d = t as f64 + 273.15 - theta as f64;
                if d > 0.5 {
                    s += (f * k as f64 * (ref_t as f64 + 273.15 - theta as f64)) / d;
                }
            }
        }
    }
    s
}

// ====================================================================== CSV export

fn csv_q(s: &str) -> String {
    if s.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Produce a tidy CSV of one corrected run.  Column order matches the lab's
/// established layout so that per-folder CSVs concatenate.
pub fn run_csv(
    piece: &str,
    run: &str,
    kind: &str,
    cin: &CorrectedCurve,
    cout: Option<&CorrectedCurve>,
) -> String {
    let head = [
        "piece",
        "run",
        "mode",
        "temp_C",
        "time_s",
        "segment",
        "chi_in_1e6SI",
        "chi_in_norm",
        "chi_out_1e6SI",
        "chi_raw_1e6SI",
        "holder_1e6SI",
    ];

    let mut lines = Vec::with_capacity(cin.temp.len() + 1);
    lines.push(head.join(","));

    // detect one-way (heating only) runs
    let k_max = argmax(&cin.temp);
    let n = cin.temp.len();
    let one_way = k_max == 0 || k_max == n - 1;

    for i in 0..n {
        let seg_str = if one_way {
            "warming".to_string()
        } else {
            match cin.segment[i] {
                Segment::Heating => "heating",
                Segment::Cooling => "cooling",
            }
            .to_string()
        };

        let chi_out = cout.map_or(String::new(), |c| format!("{}", c.csusc[i]));

        lines.push(format!(
            "{},{},{},{},{},{},{},{},{},{},{}",
            csv_q(piece),
            csv_q(run),
            kind,
            cin.temp[i],
            (cin.time[i] as i64), // rounded to integer seconds
            seg_str,
            cin.csusc[i],
            cin.nsusc[i],
            chi_out,
            cin.tsusc[i],
            round(cin.holder[i], 2),
        ));
    }

    let mut text = lines.join("\r\n");
    text.push_str("\r\n");
    text
}

// ====================================================================== sources manifest

/// Build a sources manifest for one corrected run: per-measurement-point provenance
/// linking each CSUSC value back to the raw TSUSC and the holder trace subtracted.
pub fn sources_manifest(
    stem: &str,
    cin: &CorrectedCurve,
) -> Vec<SourceEntry> {
    cin.temp
        .iter()
        .zip(cin.csusc.iter().zip(cin.holder.iter()))
        .map(|(&temp, (&csusc, &holder))| SourceEntry {
            stem: stem.to_string(),
            temp,
            csusc,
            holder,
        })
        .collect()
}

// ====================================================================== tests

#[cfg(test)]
mod tests {
    use super::*;

    // -- helpers (mirrors curlib.test.js synthRun / ramp) ------------------

    fn ramp(a: f32, b: f32, step: f32) -> Vec<f32> {
        let n = ((b - a) / step).round() as usize;
        (0..=n).map(|i| a + i as f32 * step).collect()
    }

    fn synth_run(temps: &[f32], chi: impl Fn(f32, Segment) -> f32, wobble: f32) -> (Vec<f32>, Vec<f32>, Vec<Segment>) {
        let seg = segments(temps);
        let chis: Vec<f32> = temps
            .iter()
            .enumerate()
            .map(|(i, &t)| {
                chi(t, seg[i]) + wobble * (i as f32 * 2.3).sin()
            })
            .collect();
        (temps.to_vec(), chis, seg)
    }

    fn rows_from_temps_tsusc(temps: &[f32], tsusc_vals: &[f32]) -> Vec<CurveRow> {
        temps
            .iter()
            .zip(tsusc_vals.iter())
            .enumerate()
            .map(|(_, (&t, &s))| CurveRow {
                temp: t,
                tsusc: s,
                csusc: 0.0,
                nsusc: 0.0,
                time: t, // time = temp placeholder for tests
                tail: String::new(),
                raw: None,
            })
            .collect()
    }

    fn make_parsed(temps: &[f32], tsusc_vals: &[f32]) -> ParsedCurve {
        ParsedCurve {
            header: String::new(),
            rows: rows_from_temps_tsusc(temps, tsusc_vals),
            empty_tag: String::new(),
        }
    }

    // -- running_mean ------------------------------------------------------

    #[test]
    fn running_mean_edge_points() {
        let v = [1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
        assert_eq!(running_mean(&v, 5), vec![3.0, 3.0, 3.0, 4.0, 5.0, 5.0, 5.0]);
        // short sequence: mean of everything
        let short = [1.0f32, 2.0];
        assert_eq!(running_mean(&short, 5), vec![1.5, 1.5]);
    }

    #[test]
    fn running_mean_even_n_becomes_odd() {
        // n=4 → becomes 5, same as n=5
        let v = [1.0f32, 2.0, 3.0, 4.0, 5.0];
        assert_eq!(running_mean(&v, 4), running_mean(&v, 5));
    }

    // -- holder_values / SmoothingMode -------------------------------------

    #[test]
    fn empty_holder_smoothing_modes() {
        let rows: Vec<CurveRow> = (0..7)
            .map(|i| CurveRow {
                temp: i as f32,
                tsusc: (i + 1) as f32,
                csusc: 0.0,
                nsusc: 0.0,
                time: 0.0,
                tail: String::new(),
                raw: None,
            })
            .collect();

        assert_eq!(
            holder_values(&rows, SmoothingMode::None),
            vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]
        );
        assert_eq!(
            holder_values(&rows, SmoothingMode::Smooth(5)),
            vec![3.0, 3.0, 3.0, 4.0, 5.0, 5.0, 5.0]
        );

        // Stored with nothing stored → falls back to running_mean(5)
        assert_eq!(
            holder_values(&rows, SmoothingMode::Stored),
            vec![3.0, 3.0, 3.0, 4.0, 5.0, 5.0, 5.0]
        );

        // Now write a running mean of 3 into csusc and re-check
        let sm = running_mean(&rows.iter().map(|r| r.tsusc).collect::<Vec<_>>(), 3);
        let rows2: Vec<CurveRow> = rows
            .iter()
            .zip(sm.iter())
            .map(|(r, &s)| CurveRow {
                temp: r.temp,
                tsusc: r.tsusc,
                csusc: s,
                nsusc: r.nsusc,
                time: r.time,
                tail: r.tail.clone(),
                raw: r.raw.clone(),
            })
            .collect();
        assert_eq!(stored_smoothing_n(&rows2), 3);
        assert_eq!(holder_values(&rows2, SmoothingMode::Stored), sm);
    }

    #[test]
    fn stored_smoothing_n_detects_zero() {
        let rows: Vec<CurveRow> = (0..5)
            .map(|i| CurveRow {
                temp: i as f32,
                tsusc: 1.0,
                csusc: 0.0,
                nsusc: 0.0,
                time: 0.0,
                tail: String::new(),
                raw: None,
            })
            .collect();
        assert_eq!(stored_smoothing_n(&rows), 0);
        assert!(!has_stored_smoothing(&rows));
    }

    // -- branch_lookup / holder_trace --------------------------------------

    #[test]
    fn branch_lookup_first_bracketing_pair_and_clamping() {
        // heating holder with a temperature wobble: 20 → 30 → 29 → 31 → 40 → 35 → 25
        let temps = [20.0f32, 30.0, 29.0, 31.0, 40.0, 35.0, 25.0];
        let vals = [0.0f32, 10.0, 12.0, 14.0, 20.0, 30.0, 40.0];

        // Build a parsed curve for holder_trace (which splits at argmax)
        let holder = make_parsed(&temps, &vals);

        // sample temps: 10 (cold), 30.5 (mid heating), 45 (hot), then post-max cooling
        let sample_temps = [10.0f32, 30.5, 45.0, 38.0, 20.0];

        // We need to set up a holder with a clear heating/cooling split.
        // For this test we use holder_trace with Smooth(1) (no smoothing).
        let (trace, tmin, tmax, _outside) =
            holder_trace(&holder.rows, &sample_temps, SmoothingMode::Smooth(1));

        // The max temp in the holder is at index 4 (T=40), so:
        //   heating branch: indices 0..4 → T=[20,30,29,31,40]
        //   cooling branch: indices 5..6 → T=[35,25]

        // sample index 0 (t=10): pre-max, heating; below first holder T (20) → clamp to 0
        assert_eq!(trace[0], 0.0);
        // tmin/tmax should be the actual min/max of the full holder temps
        assert_eq!(tmin, 20.0);
        assert_eq!(tmax, 40.0);
    }

    #[test]
    fn holder_trace_clamping() {
        let h = make_parsed(
            &[10.0, 50.0],
            &[0.0, 100.0],
        );
        let (trace, _, _, _) =
            holder_trace(&h.rows, &[-5.0, 30.0, 75.0], SmoothingMode::Smooth(1));
        assert_eq!(trace[0], 0.0);    // clamped below
        assert_eq!(trace[2], 100.0);  // clamped above
    }

    // -- correct_curve / correct_run ---------------------------------------

    #[test]
    fn out_of_phase_corrected_with_its_own_holder() {
        let t = ramp(30.0, 700.0, 10.0)
            .iter()
            .cloned()
            .chain(ramp(690.0, 30.0, 10.0).into_iter())
            .collect::<Vec<_>>();

        let sample = make_parsed(&t, &vec![5.0; t.len()]);
        let sample_im = make_parsed(&t, &vec![0.3; t.len()]);
        let holder = make_parsed(&t, &vec![-45.0; t.len()]);
        let holder_im = make_parsed(&t, &vec![-2.0; t.len()]);

        let run = correct_run(
            &sample,
            Some(&sample_im),
            &holder,
            Some(&holder_im),
            SmoothingMode::None,
        );

        // in-phase: 5 − (−45) = 50
        for v in &run.cin.csusc {
            assert!((*v - 50.0).abs() < 1e-6, "csusc {}", v);
        }
        // out-of-phase: 0.3 − (−2) = 2.3
        if let Some(ref cout) = run.cout {
            for v in &cout.csusc {
                assert!((*v - 2.3).abs() < 1e-6, "cout csusc {}", v);
            }
        } else {
            panic!("expected out-of-phase correction");
        }

        // no _Im holder → no out-of-phase
        let run2 = correct_run(&sample, Some(&sample_im), &holder, None, SmoothingMode::None);
        assert!(run2.cout.is_none());
    }

    #[test]
    fn correct_curve_produces_normalised_nsusc() {
        let t = ramp(0.0, 600.0, 10.0);
        let sample = make_parsed(&t, &t.iter().map(|&v| v).collect::<Vec<_>>());
        let holder = make_parsed(&t, &vec![0.0; t.len()]);
        let corr = correct_curve(&sample, &holder, SmoothingMode::None);

        // NSUSC should have max 1.0 somewhere (or close)
        assert!(corr.nsusc.iter().cloned().fold(f32::NEG_INFINITY, f32::max) <= 1.0 + 1e-6);
    }

    // -- pair_dry_run ------------------------------------------------------

    #[test]
    fn pairing_rules() {
        let day = 86_400_000i64;
        let at = |d: i64| d * day + 43_200_000; // noon
        let cands: Vec<(String, Option<i64>)> = vec![
            ("jan02".into(), Some(at(2))),
            ("jan20".into(), Some(at(20))),
            ("undated".into(), None),
        ];

        assert_eq!(pair_dry_run(Some(at(10)), &cands, PairingRule::Nearest), Some("jan02".into()));
        assert_eq!(pair_dry_run(Some(at(17)), &cands, PairingRule::Nearest), Some("jan20".into()));
        assert_eq!(pair_dry_run(Some(at(17)), &cands, PairingRule::Preceding), Some("jan02".into()));
        // sample on day 1: nothing before jan02 (day 2) → falls back to nearest
        assert_eq!(pair_dry_run(Some(at(1)), &cands, PairingRule::Preceding), Some("jan02".into()));
        // undated sample → newest holder
        assert_eq!(pair_dry_run(None, &cands, PairingRule::Nearest), Some("jan20".into()));
    }

    #[test]
    fn pairing_empty_candidates() {
        assert_eq!(pair_dry_run(Some(0), &[], PairingRule::Nearest), None);
    }

    // -- mix_chi -----------------------------------------------------------

    #[test]
    fn mineral_mix_curie_law_and_diamagnets() {
        let mix = [(10.0f32, 1000.0f32, Some(0.0)), (90.0, -14.0, None)];
        // paramagnetic: 0.10 × 1000 = 100 at refT; diamagnetic: 0.90 × (−14) = −12.6
        assert!((mix_chi(&mix, 25.0, 25.0) - (100.0 - 12.6)).abs() < 1e-9);

        // at a low T the paramagnetic part scales with Curie law
        let expected = 100.0 * 298.15 / 77.0 - 12.6;
        assert!((mix_chi(&mix, -196.15, 25.0) - expected).abs() < 1e-4);
    }

    // -- segments ----------------------------------------------------------

    #[test]
    fn split_at_max_temp() {
        let temps = [10.0f32, 50.0, 90.0, 70.0, 30.0];
        let seg = segments(&temps);
        assert_eq!(seg[0], Segment::Heating);
        assert_eq!(seg[2], Segment::Heating); // at max
        assert_eq!(seg[3], Segment::Cooling);
        assert_eq!(seg[4], Segment::Cooling);
    }

    #[test]
    fn unimodal_heating_only() {
        let temps = [10.0f32, 50.0, 90.0];
        let seg = segments(&temps);
        assert!(seg.iter().all(|&s| s == Segment::Heating));
    }

    // -- run_csv -----------------------------------------------------------

    #[test]
    fn csv_has_correct_header_and_row_count() {
        let temps = ramp(0.0, 20.0, 5.0);
        let sample = make_parsed(&temps, &temps.iter().cloned().collect::<Vec<_>>());
        let holder = make_parsed(&temps, &vec![0.0; temps.len()]);
        let corr = correct_curve(&sample, &holder, SmoothingMode::None);

        let text = run_csv("27", "H1", "high-T", &corr, None);
        let lines: Vec<&str> = text.trim_end().lines().collect();
        assert!(lines[0].starts_with("piece,run,mode,"));
        assert_eq!(lines.len(), temps.len() + 1); // header + data rows

        // heating-only run → segment column says "warming"
        for (i, line) in lines[1..].iter().enumerate() {
            let fields: Vec<&str> = line.split(',').collect();
            assert_eq!(fields[5], "warming", "row {}", i);
        }
    }

    // -- sources_manifest --------------------------------------------------

    #[test]
    fn manifest_links_every_point() {
        let temps = ramp(0.0, 10.0, 5.0); // 3 points: 0, 5, 10
        let sample = make_parsed(&temps, &temps.iter().cloned().collect::<Vec<_>>());
        let holder = make_parsed(&temps, &vec![1.0; temps.len()]);
        let corr = correct_curve(&sample, &holder, SmoothingMode::None);

        let manifest = sources_manifest("TEST-1H1", &corr);
        assert_eq!(manifest.len(), temps.len());
        for (i, entry) in manifest.iter().enumerate() {
            assert_eq!(entry.stem, "TEST-1H1");
            assert!((entry.csusc - (corr.csusc[i])).abs() < 1e-6);
            assert!((entry.holder - (corr.holder[i])).abs() < 1e-6);
        }
    }

    // -- hopkinson / steep_changes -----------------------------------------

    #[test]
    fn hopkinson_peak_on_synthetic_magnetite_heating() {
        let temps: Vec<f32> = ramp(30.0, 700.0, 3.0)
            .into_iter()
            .chain(ramp(697.0, 30.0, 3.0))
            .collect();

        let chi_fn = |t: f32, seg: Segment| -> f32 {
            match seg {
                Segment::Cooling => 50.0,
                Segment::Heating => {
                    if t <= 570.0 {
                        100.0 + (if t > 450.0 { (t - 450.0) * 0.25 } else { 0.0 })
                    } else {
                        (2.0f32).max(130.0 - (t - 570.0) * 4.5)
                    }
                }
            }
        };

        let (temps, chis, seg) = synth_run(&temps, chi_fn, 0.05);
        let hp = hopkinson_peaks(&temps, &chis, &seg);
        assert_eq!(hp.len(), 1, "expected exactly one Hopkinson peak");
        assert_eq!(hp[0].branch, Segment::Heating);
        assert!((hp[0].t - 570.0).abs() <= 6.0, "peak at {}", hp[0].t);

        let st = steep_changes(&temps, &chis, &seg)
            .iter()
            .filter(|x| x.branch == Segment::Heating)
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(st.len(), 1);
        assert_eq!(st[0].direction, -1);
        assert!(st[0].t > 570.0 && st[0].t < 600.0, "drop at {}", st[0].t);

        // a plain hyperbola has neither
        let para = synth_run(&temps, |_t, _s| 1.0 + 900.0 / (273.15_f32), 0.0);
        assert_eq!(hopkinson_peaks(&para.0, &para.1, &para.2).len(), 0);
        assert_eq!(steep_changes(&para.0, &para.1, &para.2).len(), 0);
    }

    // -- round -------------------------------------------------------------

    #[test]
    fn round_positive_and_negative() {
        assert_eq!(round(1.23456, 2), 1.23);
        assert_eq!(round(-1.23456, 2), -1.23);
        assert_eq!(round(1.005, 2), 1.01); // half away from zero with epsilon nudge
    }

    // -- noise_sigma -------------------------------------------------------

    #[test]
    fn noise_sigma_of_constant_is_zero() {
        let v = vec![5.0f32; 100];
        assert_eq!(noise_sigma(&v), 0.0);
    }
}
