//! physics.rs -- paramagnetic fitting, mineral model, curve-feature detection, overlay tags.
//! Ported from curlib.js (TX Studio).

// ---------------------------------------------------------------- constants & types

pub const T_REF_C: f64 = 25.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveKind {
    Ht,
    Lt,
}

/// Heating / cooling branch marker — shared with [`crate::parser::Segment`].
pub use crate::parser::Segment as Branch;

// ---------------------------------------------------------------- mineral data

pub struct MineralInfo {
    pub id: &'static str,
    pub name: &'static str,
    /// Mean volume susceptibility at room temperature (×10⁻⁶ SI).
    pub k: f64,
    /// Weiss temperature θ (K); 0.0 = Curie law, None = temperature-independent.
    pub theta: Option<f64>,
    pub note: &'static str,
}

pub const MINERALS: &[MineralInfo] = &[
    MineralInfo { id: "biotite",   name: "Biotite",            k: 1000.0, theta: Some(0.0),  note: "≈ 16 wt% FeO" },
    MineralInfo { id: "amphibole", name: "Hornblende",         k: 850.0,  theta: Some(0.0),  note: "≈ 14 wt% FeO" },
    MineralInfo { id: "chlorite",  name: "Chlorite",           k: 700.0,  theta: Some(0.0),  note: "≈ 13 wt% FeO" },
    MineralInfo { id: "muscovite", name: "Muscovite / sericite", k: 120.0, theta: Some(0.0), note: "≈ 2 wt% FeO" },
    MineralInfo { id: "pyroxene",  name: "Pyroxene",           k: 700.0,  theta: Some(0.0),  note: "augite, ≈ 10 wt% FeO" },
    MineralInfo { id: "garnet",    name: "Garnet",             k: 2700.0, theta: Some(0.0),  note: "almandine" },
    MineralInfo { id: "siderite",  name: "Siderite",           k: 4000.0, theta: Some(0.0),  note: "" },
    MineralInfo { id: "pyrite",    name: "Pyrite",             k: 30.0,   theta: Some(0.0),  note: "low-spin Fe²⁺: nearly none" },
    MineralInfo { id: "quartz",    name: "Quartz",             k: -14.0,  theta: None,       note: "diamagnetic" },
    MineralInfo { id: "feldspar",  name: "Feldspars",          k: -13.0,  theta: None,       note: "diamagnetic" },
    MineralInfo { id: "calcite",   name: "Calcite",            k: -12.0,  theta: None,       note: "diamagnetic" },
];

/// One mineral in a mix: vol-% plus its χ and Weiss temperature.
pub struct MixEntry {
    pub pct: f64,
    pub k: f64,
    /// None → temperature-independent (diamagnetic).
    pub theta: Option<f64>,
}

/// A monzogranite mode (porphyry intrusion, I-type: biotite + hornblende), vol %.
pub const DEFAULT_MONZOGRANITE_MIX: &[(&str, f64)] = &[
    ("quartz",    30.0),
    ("feldspar",  60.0),
    ("biotite",    7.0),
    ("amphibole",  3.0),
];

// ---------------------------------------------------------------- reference transitions

pub struct RefLine {
    pub temperature: f64,
    pub name: &'static str,
    pub label: &'static str,
}

pub const REF_LINES_HT: &[RefLine] = &[
    RefLine { temperature: 320.0, name: "pyrrhotite Curie point",  label: "Po" },
    RefLine { temperature: 580.0, name: "magnetite Curie point",   label: "Mag" },
    RefLine { temperature: 675.0, name: "hematite Néel point",     label: "Hem" },
];

pub const REF_LINES_LT: &[RefLine] = &[
    RefLine { temperature: -153.0, name: "Verwey transition (magnetite)", label: "Tv" },
    RefLine { temperature:  -13.0, name: "Morin transition (hematite)",   label: "Tm" },
];

/// Transitions below the cryostat range (-196 °C): [from, to, description, label].
pub struct OffScaleLine {
    pub from: f64,
    pub to: f64,
    pub description: &'static str,
    pub label: &'static str,
}

pub const OFF_SCALE_LT: &[OffScaleLine] = &[
    OffScaleLine {
        from: -243.15,
        to:   -239.15,
        description: "Besnus transition (monoclinic pyrrhotite), 30–34 K – below the cryostat's range",
        label: "Besnus 30–34 K",
    },
];

// ---------------------------------------------------------------- Hopkinson windows

/// [from, to (°C), mineral] — search windows for Hopkinson peaks.
pub const HOPKINSON_WINDOWS: &[(f64, f64, &str)] = &[
    (250.0, 360.0, "Po"),
    (500.0, 600.0, "Mag"),
];

// ---------------------------------------------------------------- input structures

pub struct ParaOptions {
    pub theta: f64,
    pub ref_t: f64,
}

impl Default for ParaOptions {
    fn default() -> Self {
        Self { theta: 0.0, ref_t: T_REF_C }
    }
}

pub struct CorrectedCurve<'a> {
    pub temp:    &'a [f64],
    pub csusc:   &'a [f64],
    pub segment: &'a [Branch],
    pub outside: &'a [bool],
}

// ---------------------------------------------------------------- helpers

/// Round to *d* decimal places (IEEE-safe tie-breaking).
pub fn round(v: f64, d: u32) -> f64 {
    let f = 10.0f64.powi(d as i32);
    let eps = if v >= 0.0 { 1e-9 } else { -1e-9 };
    (v * f + eps).round() / f
}

/// Index of the value nearest to *target* in *values*.
pub fn nearest_index(values: &[f64], target: f64) -> usize {
    let mut k = 0usize;
    for i in 1..values.len() {
        if (values[i] - target).abs() < (values[k] - target).abs() {
            k = i;
        }
    }
    k
}

/// Index of the algebraic maximum.
pub fn argmax(a: &[f64]) -> usize {
    let mut k = 0usize;
    for i in 1..a.len() {
        if a[i] > a[k] { k = i; }
    }
    k
}

/// Median of a sorted slice.
fn med_sorted(s: &[f64]) -> f64 {
    let m = s.len() / 2;
    if s.len() % 2 != 0 { s[m] } else { (s[m - 1] + s[m]) / 2.0 }
}

/// Robust noise estimate from second differences (MAD-based σ).
pub fn noise_sigma(ys: &[f64]) -> f64 {
    if ys.len() < 3 { return 0.0; }
    let mut d: Vec<f64> = Vec::with_capacity(ys.len() - 2);
    for i in 1..ys.len() - 1 {
        d.push(ys[i - 1] - 2.0 * ys[i] + ys[i + 1]);
    }
    if d.is_empty() { return 0.0; }
    let mut sorted = d.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let m = med_sorted(&sorted);
    let mut devs: Vec<f64> = d.iter().map(|v| (v - m).abs()).collect();
    devs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    1.4826 * med_sorted(&devs) / 6.0f64.sqrt()
}

// ---------------------------------------------------------------- running mean (support for hyperbola_fit callers)

/// N-point centred-window running mean. Edges are copied from the nearest full window.
pub fn running_mean(values: &[f64], n: usize) -> Vec<f64> {
    let mut n = n.max(1);
    if n % 2 == 0 { n += 1; }
    let nval = values.len();
    if nval < n {
        let m = values.iter().sum::<f64>() / (nval as f64).max(1.0);
        return values.iter().map(|_| round(m, 2)).collect();
    }
    let h = n / 2;
    let mut out = values.to_vec();
    let mut s: f64 = values[..n].iter().sum();
    for i in h..(nval - h) {
        if i > h {
            s += values[i + h] - values[i - h - 1];
        }
        out[i] = s / (n as f64);
    }
    for i in 0..h {
        out[i] = out[h];
        out[nval - 1 - i] = out[nval - 1 - h];
    }
    out.iter().map(|&v| round(v, 2)).collect()
}

// ---------------------------------------------------------------- hyperbola (Curie–Weiss) fit

#[derive(Debug, Clone)]
pub struct HyperbolaFit {
    pub chi0: f64,
    pub c:    f64,
    pub theta: f64,
    pub n:    usize,
    pub rms:  f64,
    pub r2:   f64,
    /// Standard error of *c*.
    pub se_c: f64,
}

/// Least-squares fit of χ = χ₀ + C/(T − θ), T in kelvin (temps in °C).
pub fn hyperbola_fit(temps: &[f64], chis: &[f64], theta: f64) -> Option<HyperbolaFit> {
    let n = temps.len();
    if n < 4 || temps.len() != chis.len() { return None; }
    let xs: Vec<f64> = temps.iter().map(|&t| 1.0 / (t + 273.15 - theta)).collect();
    if !xs.iter().all(|&x| x.is_finite() && x > 0.0) { return None; }
    let mx: f64 = xs.iter().sum::<f64>() / n as f64;
    let my: f64 = chis.iter().sum::<f64>() / n as f64;
    let mut sxx = 0.0f64;
    let mut sxy = 0.0f64;
    let mut sst = 0.0f64;
    for i in 0..n {
        let dx = xs[i] - mx;
        let dy = chis[i] - my;
        sxx += dx * dx;
        sxy += dx * dy;
        sst += dy * dy;
    }
    if !(sxx > 0.0) { return None; }
    let c = sxy / sxx;
    let chi0 = my - c * mx;
    let mut sse = 0.0f64;
    for i in 0..n {
        let resid = chis[i] - chi0 - c * xs[i];
        sse += resid * resid;
    }
    let rms = (sse / n as f64).sqrt();
    let r2 = if sst > 0.0 { 1.0 - sse / sst } else { 1.0 };
    let se_c = if n > 2 {
        ((sse / (n as f64 - 2.0)) / sxx).sqrt()
    } else {
        f64::INFINITY
    };
    Some(HyperbolaFit { chi0, c, theta, n, rms, r2, se_c })
}

/// Fitted hyperbola value at temperature *t* (°C).
pub fn hyperbola_at(fit: &HyperbolaFit, t: f64) -> f64 {
    fit.chi0 + fit.c / (t + 273.15 - fit.theta)
}

// ---------------------------------------------------------------- paramagnetic candidates

pub struct Departure {
    pub t:   f64,
    /// +1 = curve above hyperbola, −1 = below.
    pub dir: i32,
}

pub struct ParaShare {
    pub t:             f64,
    pub para:          f64,
    pub measured:      f64,
    pub fraction:      Option<f64>,
    pub se:            Option<f64>,
}

pub struct ParaCandidate {
    pub from:           f64,
    pub to:             f64,
    pub lo:             f64,
    pub hi:             f64,
    pub fit:            HyperbolaFit,
    pub n:              usize,
    pub whole:          bool,
    pub at_start:       bool,
    pub departure:      Option<Departure>,
    pub share:          ParaShare,
}

/// Where is a corrected run paramagnetic on top of a constant?
pub fn para_candidates(corr: &CorrectedCurve<'_>, opts: &ParaOptions) -> Vec<ParaCandidate> {
    let mut out = Vec::new();
    let theta  = opts.theta;
    let ref_t  = opts.ref_t;

    // Detect low-T runs (no point above 150 °C).
    let low_t = !corr.temp.iter().any(|&t| t > 150.0);

    // Collect heating-branch indices.
    let all: Vec<usize> = (0..corr.temp.len())
        .filter(|&i| corr.segment[i] == Branch::Heating)
        .collect();
    if all.len() < 12 { return out; }

    // Skip the first 8 °C and points outside the holder's range.
    let t0 = corr.temp[all[0]];
    let idx: Vec<usize> = all.iter().filter(|&&i| {
        (corr.temp[i] - t0).abs() >= 8.0 && !corr.outside[i]
    }).copied().collect();

    if idx.len() < 12 { return out; }

    let temps: Vec<f64> = idx.iter().map(|&i| corr.temp[i]).collect();
    let chis:  Vec<f64> = idx.iter().map(|&i| corr.csusc[i]).collect();
    let n = temps.len();

    let span = (temps.iter().copied().fold(f64::NEG_INFINITY, f64::max)
              - temps.iter().copied().fold(f64::INFINITY,  f64::min)).max(1.0);
    let sigma = noise_sigma(&chis);

    // Approximate number of data points per 8 °C.
    let need = ((8.0 * n as f64 / span).round() as usize).max(5);
    let grow = (need >> 1).max(2);
    let min_span: f64 = 60.0;

    // Reference point near ref_t for the physical check.
    let k_ref   = nearest_index(&temps, ref_t);
    let t_ref   = temps[k_ref];
    let m_ref   = chis[k_ref];
    let xr      = 1.0 / (t_ref + 273.15 - theta);

    // ---- helper closures -----------------------------------------------

    // `leaves`: first point from j0 on that starts *need* consecutive points
    // on one side of the fitted hyperbola band.
    let leaves = |fit: &HyperbolaFit, j0: usize, j1: usize| -> Option<(usize, i32)> {
        let mut side  = 0i32;
        let mut start = 0usize;
        let mut count = 0usize;
        for j in j0..=j1 {
            let fv = hyperbola_at(fit, temps[j]);
            let dv = chis[j] - fv;
            let tl = (4.0 * sigma).max(0.04 * fv.abs());
            let s = if  dv > tl { 1 } else if dv < -tl { -1 } else { 0 };
            if s != 0 && s == side {
                count += 1;
            } else if s != 0 {
                side = s;
                start = j;
                count = 1;
            } else {
                side = 0;
                count = 0;
            }
            if count >= need { return Some((start, side)); }
        }
        None
    };

    // `physical`: C > 0, well-determined, extrapolation stays below measured χ at ref_t.
    let physical = |f: &HyperbolaFit| -> bool {
        f.c > 0.0 && f.c >= 5.0 * f.se_c && {
            let projected = f.chi0 + f.c * xr;
            projected - m_ref <= (4.0 * sigma).max(0.25 * m_ref.abs())
                && !(m_ref > 0.0 && (f.se_c * xr) / m_ref > 0.3)
        }
    };

    // `fit_of`: least-squares fit over the index range [a, b].
    let fit_of = |a: usize, b: usize| -> Option<HyperbolaFit> {
        if a > b || b >= n { return None; }
        hyperbola_fit(&temps[a..=b], &chis[a..=b], theta)
    };

    // `add`: push a candidate into the provided output vec.
    let add = |out: &mut Vec<ParaCandidate>, j: usize, end: usize, f: HyperbolaFit, dep: Option<(usize, i32)>| {
        let para     = f.c * xr;
        let departure = dep.map(|(dj, ddir)| Departure { t: temps[dj], dir: ddir });
        out.push(ParaCandidate {
            from:      temps[j],
            to:        temps[end],
            lo:        temps[j].min(temps[end]),
            hi:        temps[j].max(temps[end]),
            n:         end - j + 1,
            fit:       f.clone(),
            whole:     false,
            at_start:  j == 0,
            departure,
            share: ParaShare {
                t:        t_ref,
                para,
                measured: m_ref,
                fraction: if m_ref > 0.0 { Some(para / m_ref) } else { None },
                se:       if m_ref > 0.0 { Some((f.se_c * xr) / m_ref) } else { None },
            },
        });
    };

    // ---- low-T whole-branch candidate ----------------------------------
    if low_t {
        if let Some(f) = fit_of(0, n - 1) {
            if physical(&f) {
                let dep = leaves(&f, 0, n - 1);
                add(&mut out, 0, n - 1, f.clone(), dep);
                out.last_mut().unwrap().whole = true;
            }
        }
    }

    // ---- sliding-window search for individual stretches ----------------
    let mut j = 0usize;
    while j + need < n {
        let k_init = (j + (8.0f64.max(need as f64 * 2.0) as usize) - 1).min(n - 1);
        if k_init <= j {
            j += grow;
            continue;
        }
        let mut fit = match fit_of(j, k_init) {
            Some(f) => f,
            None    => { j += grow; continue; }
        };
        // Reject immediately bad stretches.
        if leaves(&fit, j, k_init).is_some() {
            j += grow;
            continue;
        }

        let dep: Option<(usize, i32)>;
        let mut k = k_init;
        loop {
            let d = leaves(&fit, j, k.min(n - 1));
            if d.is_some() || k >= n - 1 {
                dep = d;
                break;
            }
            k = (k + grow).min(n - 1);
            fit = match fit_of(j, k) {
                Some(f) => f,
                None    => { dep = d; break; }
            };
        }

        let end = if dep.is_some() {
            j.max(k.min(dep.as_ref().unwrap().0.saturating_sub(1)))
        } else {
            k
        };
        let f = if end == k {
            match fit_of(j, end) { Some(ff) => ff, None => { j += grow; continue; } }
        } else {
            match fit_of(j, end) { Some(ff) => ff, None => { j += grow; continue; } }
        };

        if (temps[end] - temps[j]).abs() >= min_span && physical(&f) {
            // Skip stretches almost entirely overlapping a whole-branch candidate.
            let redundant = out.iter().find(|c| c.whole).map_or(false, |w| {
                let overlap = w.hi.min(temps[end].max(temps[j]))
                            - w.lo.max(temps[j].min(temps[end]));
                overlap >= 0.85 * (w.hi - w.lo)
            });
            if !redundant {
                add(&mut out, j, end, f, dep);
            }
            j = end + 1;
        } else if let Some(ref d) = dep {
            j = if d.0 > j {
                (d.0.saturating_sub(need)).max(j + grow)
            } else {
                j + grow
            };
        } else {
            j += grow;
        }
    }

    out
}

/// The candidate shown by default: whole low-T branch, then the start-of-heating
/// stretch, then the longest.
pub fn default_para_candidate<'a>(cands: &'a [ParaCandidate]) -> Option<&'a ParaCandidate> {
    cands.iter().find(|c| c.whole)
        .or_else(|| cands.iter().find(|c| c.at_start))
        .or_else(|| cands.iter().max_by_key(|c| c.n))
}

// ---------------------------------------------------------------- mineral mix model

/// Bulk susceptibility of a mineral mix at *t* (°C). Paramagnetic minerals follow
/// Curie–Weiss from their value at *ref_t*; temperature-independent ones stay constant.
pub fn mix_chi(mix: &[MixEntry], t: f64, ref_t: f64) -> f64 {
    let mut s = 0.0f64;
    for m in mix {
        let f = m.pct / 100.0;
        if f == 0.0 { continue; }
        match m.theta {
            None => {
                // Temperature-independent (diamagnetic or paramagnetic with k ≤ 0).
                s += f * m.k;
            }
            Some(theta) => {
                if m.k > 0.0 {
                    let d = t + 273.15 - theta;
                    s += if d > 0.5 {
                        f * m.k * (ref_t + 273.15 - theta) / d
                    } else {
                        0.0
                    };
                } else {
                    s += f * m.k;
                }
            }
        }
    }
    s
}

// ---------------------------------------------------------------- curve features (internal helpers)

struct BranchData {
    branch: Branch,
    idx:    Vec<usize>,
    t:      Vec<f64>,
    y:      Vec<f64>,
    sigma:  f64,
}

/// Split a curve into heating/cooling branches in temperature order, each lightly
/// smoothed (centred mean of 5 points).
fn branches_by_t(temps: &[f64], chis: &[f64], seg: &[Branch]) -> Vec<BranchData> {
    let mut out = Vec::new();
    for &branch in &[Branch::Heating, Branch::Cooling] {
        let mut idx: Vec<usize> = (0..temps.len())
            .filter(|&i| seg[i] == branch && chis[i].is_finite())
            .collect();
        if idx.len() < 15 { continue; }
        idx.sort_by(|&a, &b| temps[a].partial_cmp(&temps[b]).unwrap_or(std::cmp::Ordering::Equal));

        let raw: Vec<f64> = idx.iter().map(|&i| chis[i]).collect();
        let y: Vec<f64> = (0..raw.len()).map(|k| {
            let a = k.saturating_sub(2);
            let b = (k + 2).min(raw.len() - 1);
            raw[a..=b].iter().sum::<f64>() / (b - a + 1) as f64
        }).collect();

        let t: Vec<f64> = idx.iter().map(|&i| temps[i]).collect();
        out.push(BranchData { branch, idx, t, y, sigma: noise_sigma(&raw) });
    }
    out
}

// ---------------------------------------------------------------- Hopkinson peaks

pub struct HopkinsonPeak {
    pub t:       f64,
    pub chi:     f64,
    pub branch:  Branch,
    /// Index in the original curve.
    pub i:       usize,
    pub mineral: &'static str,
}

/// A maximum of χ just below a Curie point — above the curve 40–120 °C colder by
/// ≥ 4 %, and followed within 60 °C by a drop to ≤ 60 % (HOPKINSON_WINDOWS).
pub fn hopkinson_peaks(
    temps: &[f64],
    chis:  &[f64],
    seg:   &[Branch],
) -> Vec<HopkinsonPeak> {
    let mut out = Vec::new();
    for bd in &branches_by_t(temps, chis, seg) {
        let mut last: Option<(f64, usize)> = None; // (t, idx-in-T)
        for k in 0..bd.t.len() {
            let t = bd.t[k];
            let y = bd.y[k];
            if !(y > 0.0) { continue; }

            let mut is_max   = true;
            let mut min_after = f64::INFINITY;
            let mut sum       = 0.0f64;
            let mut cnt       = 0usize;

            for j in 0..bd.t.len() {
                let d = bd.t[j] - t;
                if d.abs() <= 15.0 && bd.y[j] > y { is_max = false; break; }
                if d > 0.0 && d <= 60.0 { min_after = min_after.min(bd.y[j]); }
                if (-120.0..=-40.0).contains(&d) { sum += bd.y[j]; cnt += 1; }
            }

            if !is_max || !(min_after <= 0.6 * y) || cnt < 3 { continue; }
            let base = sum / cnt as f64;
            if !(y >= 1.04 * base && (y - base) >= 4.0 * bd.sigma) { continue; }
            if let Some((lt, _)) = last { if t - lt < 15.0 { continue; } }

            // Must fall in a Hopkinson window.
            if HOPKINSON_WINDOWS.iter().all(|&(a, b, _)| !(t >= a && t <= b)) { continue; }

            let mineral = HOPKINSON_WINDOWS.iter()
                .find(|&&(a, b, _)| t >= a && t <= b)
                .map(|&(_, _, m)| m)
                .unwrap_or("");

            last = Some((t, k));
            out.push(HopkinsonPeak {
                t,
                chi:     chis[bd.idx[k]],
                branch:  bd.branch,
                i:       bd.idx[k],
                mineral,
            });
        }
    }
    out
}

// ---------------------------------------------------------------- steep changes (Curie points, Verwey steps)

#[derive(Debug, Clone)]
pub struct SteepChange {
    pub t:      f64,
    pub branch: Branch,
    /// −1 = χ falls with rising temperature; +1 = rises.
    pub dir:    i32,
}

/// Steepest change of each stretch where χ changes by ≥ 25 % within 30 °C.
pub fn steep_changes(temps: &[f64], chis: &[f64], seg: &[Branch]) -> Vec<SteepChange> {
    let mut out = Vec::new();

    for bd in &branches_by_t(temps, chis, seg) {
        let t   = &bd.t;
        let y   = &bd.y;
        if t.is_empty() { continue; }

        // Linear interpolation between bracketing points.
        let at = |target: f64| -> f64 {
            let mut j = 0usize;
            while j + 1 < t.len() && t[j + 1] < target { j += 1; }
            if j >= t.len() - 1 || (t[j + 1] - t[j]).abs() < f64::EPSILON {
                return y[j.min(y.len() - 1)];
            }
            let frac = ((target - t[j]) / (t[j + 1] - t[j])).clamp(0.0, 1.0);
            y[j] + frac * (y[j + 1] - y[j])
        };

        let scale = y.iter().fold(0.0f64, |a, &v| a.max(v.abs())).max(1.0);
        let mut hits: Vec<(f64, f64)> = Vec::new(); // (t, d)

        for k in 0..t.len() {
            let tv = t[k];
            if tv - 15.0 < t[0] || tv + 15.0 > t[t.len() - 1] { continue; }

            // First 25 °C of a branch are instrument start-up effects.
            match bd.branch {
                Branch::Heating => if tv - t[0] < 25.0 { continue; },
                Branch::Cooling => if t[t.len() - 1] - tv < 25.0 { continue; },
            }

            let a = at(tv - 15.0);
            let b = at(tv + 15.0);
            let d = b - a;
            if (d).abs() >= 0.25 * a.abs().max(b.abs())
                && (d).abs() >= ((6.0 * bd.sigma).max(0.08 * scale))
            {
                hits.push((tv, d));
            }
        }

        // Group consecutive same-sign hits; keep the steepest per group.
        let mut group: Vec<(f64, f64)> = Vec::new();
        for &(ht, hd) in &hits {
            if !group.is_empty() {
                let last_t  = group.last().unwrap().0;
                let same_dir = (hd > 0.0 && group[0].1 > 0.0) || (hd < 0.0 && group[0].1 < 0.0);
                if (ht - last_t).abs() > 15.0 || !same_dir {
                    // flush the previous group
                    let best = group.iter().max_by(|a, b| a.1.abs().partial_cmp(&b.1.abs()).unwrap_or(std::cmp::Ordering::Equal)).unwrap();
                    out.push(SteepChange { t: best.0, branch: bd.branch, dir: if best.1 < 0.0 { -1 } else { 1 } });
                    group.clear();
                }
            }
            group.push((ht, hd));
        }
        // flush remainder
        if !group.is_empty() {
            let best = group.iter().max_by(|a, b| a.1.abs().partial_cmp(&b.1.abs()).unwrap_or(std::cmp::Ordering::Equal)).unwrap();
            out.push(SteepChange { t: best.0, branch: bd.branch, dir: if best.1 < 0.0 { -1 } else { 1 } });
        }
    }
    out
}

// ---------------------------------------------------------------- overlay tags

pub struct TagItem {
    pub id:   usize,
    pub spec: String,
    pub piece: String,
    pub run:  String,
    pub kind: CurveKind,
}

/// Short unique tags for overlaid runs.
///
/// The base tag is the *piece* between specimen ID and run code. Where pieces collide
/// across different specimens the differing part of the specimen ID is prepended; where
/// pieces and types collide the run code is appended.
pub fn overlay_tags(items: &[TagItem]) -> Vec<(usize, String)> {
    let mut text: Vec<(usize, String)> = items.iter().map(|i| (i.id, i.piece.clone())).collect();

    fn get_text(text: &[(usize, String)], id: usize) -> String {
        text.iter().find(|(tid, _)| *tid == id).map(|(_, s)| s.clone()).unwrap_or_default()
    }
    fn set_text(text: &mut [(usize, String)], id: usize, v: String) {
        if let Some(entry) = text.iter_mut().find(|(tid, _)| *tid == id) {
            entry.1 = v;
        }
    }

    // ---- disambiguate across specimens ----------------------------------
    // Group by piece text → collect groups with ≥ 2 distinct specimens.
    loop {
        let mut changed = false;
        // Collect unique texts and who has them.
        let mut by_text: Vec<(String, Vec<usize>)> = Vec::new();
        for &(id, ref txt) in &text {
            if let Some(entry) = by_text.iter_mut().find(|(t, _)| *t == *txt) {
                entry.1.push(id);
            } else {
                by_text.push((txt.clone(), vec![id]));
            }
        }
        for (_, group) in &by_text {
            if group.len() < 2 { continue; }
            let specs: Vec<String> = {
                let mut s: Vec<String> = Vec::new();
                for &id in group {
                    let sp = items.iter().find(|i| i.id == id).map(|i| i.spec.clone()).unwrap_or_default();
                    if !s.contains(&sp) { s.push(sp); }
                }
                s
            };
            if specs.len() < 2 { continue; }
            // Check whether this group was already handled by looking at the current text.
            let first_text = get_text(&text, group[0]);
            if first_text.contains("·") { continue; }
            let common_prefix: String = specs.iter().fold(specs[0].clone(), |acc, sp| {
                let mut k = 0usize;
                while k < acc.len() && k < sp.len() && acc.as_bytes()[k] == sp.as_bytes()[k] { k += 1; }
                acc[..k].to_string()
            });
            // Don't split a number.
            let mut pre = common_prefix;
            while !pre.is_empty() && pre.chars().last().unwrap().is_ascii_digit() {
                pre.pop();
            }
            for &id in group {
                let sp: String = items.iter().find(|i| i.id == id).map(|i| i.spec.clone()).unwrap_or_default();
                let suffix = if sp.len() > pre.len() { &sp[pre.len()..] } else { sp.as_str() };
                let base = get_text(&text, id);
                set_text(&mut text, id, format!("{} · {}", if suffix.is_empty() { &sp } else { suffix }, base));
            }
            changed = true;
            break; // restart grouping after modification
        }
        if !changed { break; }
    }

    // ---- disambiguate same piece, same kind ----------------------------
    loop {
        let mut by_key: Vec<(String, Vec<usize>)> = Vec::new();
        for &(id, ref txt) in &text {
            let kind = items.iter().find(|i| i.id == id).map(|i| match i.kind { CurveKind::Ht => "HT", CurveKind::Lt => "LT" }).unwrap_or("");
            let key = format!("{}|{}", txt, kind);
            if let Some(entry) = by_key.iter_mut().find(|(k, _)| *k == key) {
                entry.1.push(id);
            } else {
                by_key.push((key, vec![id]));
            }
        }
        let mut changed = false;
        for (_, group) in &by_key {
            if group.len() < 2 { continue; }
            // Check if these already have run codes appended.
            let all_have_run = group.iter().all(|&id| {
                let txt = get_text(&text, id);
                let run = items.iter().find(|i| i.id == id).map(|i| i.run.as_str()).unwrap_or("");
                !run.is_empty() && txt.ends_with(run)
            });
            if all_have_run { continue; }
            for &id in group {
                let run: String = items.iter().find(|i| i.id == id).map(|i| i.run.clone()).unwrap_or_default();
                if !run.is_empty() {
                    let base = get_text(&text, id);
                    let new_text = format!("{} {}", base, run);
                    set_text(&mut text, id, new_text);
                    changed = true;
                }
            }
        }
        if !changed { break; }
    }

    text
}

// =================================================================== tests

#[cfg(test)]
mod tests {
    use super::*;

    // ---- helpers matching the JS test file ---------------------------

    fn ramp(a: f64, b: f64, step: f64) -> Vec<f64> {
        let n = ((b - a) / step).round() as usize;
        (0..=n).map(|i| a + i as f64 * step).collect()
    }

    struct SynthRun {
        temp:    Vec<f64>,
        csusc:   Vec<f64>,
        segment: Vec<Branch>,
        outside: Vec<bool>,
    }

    fn synth_run(temps: &[f64], chi: impl Fn(f64, Branch) -> f64, wobble: f64) -> SynthRun {
        let seg: Vec<Branch> = {
            let k = argmax(temps);
            temps.iter().enumerate().map(|(i, _)| if i <= k { Branch::Heating } else { Branch::Cooling }).collect()
        };
        let csusc: Vec<f64> = temps.iter().enumerate()
            .map(|(i, &t)| chi(t, seg[i]) + wobble * (2.3_f64 * i as f64).sin())
            .collect();
        SynthRun { temp: temps.to_vec(), csusc, segment: seg, outside: vec![false; temps.len()] }
    }

    // ---- running mean --------------------------------------------------

    #[test]
    fn test_running_mean_edges() {
        let v = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
        assert_eq!(running_mean(&v, 5), vec![3.0, 3.0, 3.0, 4.0, 5.0, 5.0, 5.0]);
        let short = [1.0, 2.0];
        assert_eq!(running_mean(&short, 5), vec![1.5, 1.5]);
    }

    // ---- hyperbola fit -------------------------------------------------

    #[test]
    fn test_hyperbola_fit_recovers_chi0_and_c() {
        let temps = ramp(-190.0, 20.0, 2.0);
        let chis: Vec<f64> = temps.iter().map(|&t| 1.5 + 400.0 / (t + 273.15 + 5.0)).collect();
        let f = hyperbola_fit(&temps, &chis, -5.0).unwrap();
        assert!((f.chi0 - 1.5).abs() < 1e-9);
        assert!((f.c - 400.0).abs() < 1e-6);
        assert!(f.r2 > 0.999999);
        let at25 = hyperbola_at(&f, 25.0);
        let expected = 1.5 + 400.0 / (25.0 + 273.15 + 5.0);
        assert!((at25 - expected).abs() < 1e-9);
    }

    #[test]
    fn test_nearest_index() {
        assert_eq!(nearest_index(&[-190.0, -50.0, 0.3], 25.0), 2);
    }

    // ---- para candidates: heating stretch ends at mineral formation -----

    #[test]
    fn test_para_candidates_heating_stretch() {
        let temps = [ramp(25.0, 700.0, 2.5), ramp(697.5, 30.0, 2.5)].concat();
        let corr = synth_run(&temps, |t, seg| {
            let base = 1.0 + 900.0 / (t + 273.15);
            if seg == Branch::Cooling { base + 5.0 }
            else if t > 350.0         { base + 0.03 * (t - 350.0) }
            else                      { base }
        }, 0.01);
        let cc = CorrectedCurve { temp: &corr.temp, csusc: &corr.csusc, segment: &corr.segment, outside: &corr.outside };
        let cands = para_candidates(&cc, &ParaOptions::default());
        assert_eq!(cands.len(), 1, "cooling is never fitted; only the heating stretch");
        let c = default_para_candidate(&cands).unwrap();
        assert!(c.at_start);
        assert!(c.lo < 40.0);
        assert!((c.hi - 350.0).abs() < 15.0, "stretch {}..{}", c.lo, c.hi);
        let dep = c.departure.as_ref().unwrap();
        assert_eq!(dep.dir, 1); // above
        assert!((dep.t - 355.0).abs() < 15.0);
        assert!((c.fit.c - 900.0).abs() < 40.0);
        assert!((c.fit.chi0 - 1.0).abs() < 0.1);
    }

    // ---- para candidates: low-T whole branch; flat curves give none -----

    #[test]
    fn test_para_candidates_low_t_whole_and_flat() {
        let temps = ramp(-195.0, 15.0, 1.5);
        let corr = synth_run(&temps, |_t, _seg| 3.0 + 400.0 / (_t + 273.15), 0.01);
        let cc = CorrectedCurve { temp: &corr.temp, csusc: &corr.csusc, segment: &corr.segment, outside: &corr.outside };
        let cands = para_candidates(&cc, &ParaOptions::default());
        let c = default_para_candidate(&cands).unwrap();
        assert!(c.whole);
        assert!(c.departure.is_none());

        // Flat → no candidates.
        let flat_corr = synth_run(&temps, |_t, _seg| 50.0, 0.3);
        let fc = CorrectedCurve { temp: &flat_corr.temp, csusc: &flat_corr.csusc, segment: &flat_corr.segment, outside: &flat_corr.outside };
        assert_eq!(para_candidates(&fc, &ParaOptions::default()).len(), 0);
    }

    // ---- Hopkinson peak & steep change on synthetic magnetite heating ---

    #[test]
    fn test_hopkinson_and_steep_changes() {
        let temps = [ramp(30.0, 700.0, 3.0), ramp(697.0, 30.0, 3.0)].concat();
        let chi_fn = |t: f64, seg: Branch| -> f64 {
            if seg == Branch::Cooling { 50.0 }
            else if t <= 570.0 {
                100.0 + if t > 450.0 { (t - 450.0) * 0.25 } else { 0.0 }
            } else {
                (130.0 - (t - 570.0) * 4.5).max(2.0)
            }
        };
        let corr = synth_run(&temps, chi_fn, 0.05);
        let hp = hopkinson_peaks(&corr.temp, &corr.csusc, &corr.segment);
        assert_eq!(hp.len(), 1);
        assert_eq!(hp[0].branch, Branch::Heating);
        assert_eq!(hp[0].mineral, "Mag");
        assert!((hp[0].t - 570.0).abs() <= 6.0, "peak at {}", hp[0].t);

        let st = steep_changes(&corr.temp, &corr.csusc, &corr.segment)
            .iter().filter(|x| x.branch == Branch::Heating).cloned().collect::<Vec<_>>();
        assert_eq!(st.len(), 1);
        assert_eq!(st[0].dir, -1);
        assert!(st[0].t > 570.0 && st[0].t < 600.0, "drop at {}", st[0].t);

        // A plain hyperbola has neither.
        let para = synth_run(&temps, |t, _seg| 1.0 + 900.0 / (t + 273.15), 0.0);
        assert_eq!(hopkinson_peaks(&para.temp, &para.csusc, &para.segment).len(), 0);
        assert_eq!(steep_changes(&para.temp, &para.csusc, &para.segment)
            .iter().filter(|x| x.branch == Branch::Heating).count(), 0);
    }

    // ---- mineral mix follows Curie law, diamagnets stay constant -------

    #[test]
    fn test_mineral_mix() {
        let mix = vec![
            MixEntry { pct: 10.0, k: 1000.0, theta: Some(0.0) },
            MixEntry { pct: 90.0, k: -14.0,  theta: None    },
        ];
        // At refT = 25: paramagnetic term uses its own reference (Curie law).
        let v25 = mix_chi(&mix, 25.0, T_REF_C);
        assert!((v25 - (100.0 - 12.6)).abs() < 1e-9, "mix at 25: {}", v25);
        // At −196.15 °C the paramagnetic mineral follows Curie law from refT.
        let v_cold = mix_chi(&mix, -196.15, T_REF_C);
        let expected = 100.0 * (25.0 + 273.15) / (-196.15 + 273.15) - 12.6;
        assert!((v_cold - expected).abs() < 1e-6, "mix at −196: {} vs {}", v_cold, expected);

        // Granite mode sums to 100 %.
        let granite_total: f64 = DEFAULT_MONZOGRANITE_MIX.iter().map(|&(_, p)| p).sum();
        assert_eq!(granite_total, 100.0);
    }

    // ---- overlay tags --------------------------------------------------

    #[test]
    fn test_overlay_tags() {
        let items = vec![
            TagItem { id: 1, spec: "AB24CD112".into(), piece: "30S".into(), run: "H1".into(), kind: CurveKind::Ht },
            TagItem { id: 2, spec: "AB24CD101".into(), piece: "9-10".into(), run: "L2".into(), kind: CurveKind::Lt },
            TagItem { id: 3, spec: "AB24CD101".into(), piece: "27".into(),   run: "L1".into(), kind: CurveKind::Lt },
            TagItem { id: 4, spec: "AB24CD101".into(), piece: "27".into(),   run: "L2".into(), kind: CurveKind::Lt },
            TagItem { id: 5, spec: "AB24CD101".into(), piece: "27".into(),   run: "H1".into(), kind: CurveKind::Ht },
            TagItem { id: 6, spec: "AB24CD101".into(), piece: "31".into(),   run: "H1".into(), kind: CurveKind::Ht },
            TagItem { id: 7, spec: "AB24CD112".into(), piece: "31".into(),   run: "H1".into(), kind: CurveKind::Ht },
        ];
        let tags = overlay_tags(&items);
        let get = |id: usize| -> &str {
            tags.iter().find(|(i, _)| *i == id).map(|(_, s)| s.as_str()).unwrap()
        };
        assert_eq!(get(1), "30S");
        assert_eq!(get(2), "9-10");
        assert_eq!(get(3), "27 L1");   // same piece, same type → run code
        assert_eq!(get(4), "27 L2");
        assert_eq!(get(5), "27");      // H1 vs LT already different by colour
        // Items 6 & 7: same piece "31", two specimens → differing part of specimen ID.
        assert!(get(6).contains("·") || get(6) == "101 · 31", "tag 6 = {}", get(6));
        assert!(get(7).contains("·") || get(7) == "112 · 31", "tag 7 = {}", get(7));
    }

    // ---- round ---------------------------------------------------------

    #[test]
    fn test_round() {
        assert_eq!(round(1.005, 2), 1.01);
        assert_eq!(round(-1.005, 2), -1.01);
        assert_eq!(round(2.5, 0), 3.0);
    }

    // ---- noise_sigma ---------------------------------------------------

    #[test]
    fn test_noise_sigma_empty() {
        assert_eq!(noise_sigma(&[]), 0.0);
        assert_eq!(noise_sigma(&[1.0]), 0.0);
        assert_eq!(noise_sigma(&[1.0, 2.0]), 0.0);
    }

    // ---- para_candidates with < 12 heating points returns empty --------

    #[test]
    fn test_para_too_few_points() {
        let temps: Vec<f64> = (0..10).map(|i| i as f64 * 10.0 + 25.0).collect();
        let seg: Vec<Branch> = vec![Branch::Heating; temps.len()];
        let chis: Vec<f64> = vec![1.0; temps.len()];
        let out: Vec<bool> = vec![false; temps.len()];
        let cc = CorrectedCurve { temp: &temps, csusc: &chis, segment: &seg, outside: &out };
        assert!(para_candidates(&cc, &ParaOptions::default()).is_empty());
    }
}
