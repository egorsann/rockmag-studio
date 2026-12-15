//! Alteration intervals of a specimen (the `ALTERATION_INTERVALS` of the AMS dashboard code) and the deviation of a
//! cube's K1 / K3 from the mean of the background cubes.
//!
//! An interval has a type and, per cube letter, the first and last slice that belong to it; single cubes are added
//! (`add`) or taken out (`exclude`). Every cube outside all intervals is background. The deviation is the dashboard's
//! `cm_dir` fill: the axial angle (0-90 deg) between the cube's axis and the axial mean of the same axis over the
//! background cubes whose axis passes its F-tests.

use crate::core::slice_of;
use crate::depjson::{read_section_for, write_section_for};
use crate::tensor::{eig_sym, Mat3};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// 95 % critical values the dashboard uses (`ams_significance_dependancy`): F, and F12 / F23.
pub const F_CRITICAL: f64 = 3.4817;
pub const SUB_F_CRITICAL: f64 = 3.8853;
/// Fewer background cubes with a resolved axis than this: the reference is taken from all cubes with a resolved axis.
pub const MIN_BACKGROUND: usize = 3;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AltInterval {
    pub kind: String,
    /// cube letter -> (first slice, last slice), both included
    pub cubes: BTreeMap<char, (u32, u32)>,
    pub add: Vec<String>,
    pub exclude: Vec<String>,
    pub priority: i64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AltIntervals {
    pub intervals: Vec<AltInterval>,
}

/// Letter and slice of a cube name the way the dashboard reads it (`C24` -> ('C', 24); `A46_CANTED` -> ('A', 46)).
pub fn cube_key(name: &str) -> Option<(char, u32)> {
    let s = slice_of(name)?;
    Some((name.trim().chars().next()?.to_ascii_uppercase(), s))
}

impl AltIntervals {
    /// Does the cube belong to an alteration interval? `None` for a name that is no cube (no letter A-D and slice).
    pub fn altered(&self, name: &str) -> Option<bool> {
        let (l, s) = cube_key(name)?;
        let id = format!("{l}{s}");
        Some(self.intervals.iter().any(|iv| {
            if iv.exclude.iter().any(|e| e.eq_ignore_ascii_case(&id)) {
                return false;
            }
            iv.add.iter().any(|a| a.eq_ignore_ascii_case(&id)) || iv.cubes.get(&l).map_or(false, |&(a, b)| s >= a && s <= b)
        }))
    }

    pub fn to_json(&self, source: &str) -> Value {
        let iv: Vec<Value> = self
            .intervals
            .iter()
            .map(|i| {
                let cubes: serde_json::Map<String, Value> = i.cubes.iter().map(|(l, (a, b))| (l.to_string(), json!([a, b]))).collect();
                json!({ "type": i.kind, "cubes": cubes, "add": i.add, "exclude": i.exclude, "priority": i.priority })
            })
            .collect();
        json!({ "source": source, "intervals": iv })
    }

    pub fn from_json(v: &Value) -> Option<AltIntervals> {
        let arr = v.get("intervals")?.as_array()?;
        let strings = |x: Option<&Value>| -> Vec<String> { x.and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default() };
        let intervals = arr
            .iter()
            .map(|i| AltInterval {
                kind: i.get("type").and_then(|t| t.as_str()).unwrap_or("unspecified").to_string(),
                cubes: i
                    .get("cubes")
                    .and_then(|c| c.as_object())
                    .map(|o| o.iter().filter_map(|(k, r)| Some((k.chars().next()?.to_ascii_uppercase(), (r.get(0)?.as_u64()? as u32, r.get(1)?.as_u64()? as u32)))).collect())
                    .unwrap_or_default(),
                add: strings(i.get("add")),
                exclude: strings(i.get("exclude")),
                priority: i.get("priority").and_then(|p| p.as_i64()).unwrap_or(0),
            })
            .collect();
        Some(AltIntervals { intervals })
    }
}

/// The alteration intervals kept for the specimen of `file` (a source file or its `_geo` copy), if any.
pub fn read_alteration(file: &Path) -> Option<AltIntervals> {
    AltIntervals::from_json(&read_section_for(file, "alteration")?)
}

/// Stores (or, with `None`, removes) the alteration intervals of the specimen of `file`; the other sections stay.
pub fn write_alteration(file: &Path, a: Option<&AltIntervals>, source: &str) -> std::io::Result<()> {
    write_section_for(file, "alteration", a.map(|a| a.to_json(source)))
}

// ------------------------------------------------------------------------------------------------ the deviation

fn unit(dec: f64, inc: f64) -> [f64; 3] {
    let (d, i) = (dec.to_radians(), inc.to_radians());
    [i.cos() * d.sin(), i.cos() * d.cos(), i.sin()]
}

/// Mean of axial directions (dec, inc in degrees): the principal eigenvector of their orientation tensor, as a unit
/// (east, north, down) vector. `None` without a finite direction.
pub fn axial_mean(dirs: &[(f64, f64)]) -> Option<[f64; 3]> {
    let mut t: Mat3 = [[0.0; 3]; 3];
    let mut n = 0;
    for &(d, i) in dirs {
        if !(d.is_finite() && i.is_finite()) {
            continue;
        }
        let v = unit(d, i);
        for a in 0..3 {
            for b in 0..3 {
                t[a][b] += v[a] * v[b];
            }
        }
        n += 1;
    }
    if n == 0 {
        return None;
    }
    Some(eig_sym(&t).1[0])
}

/// Axial angle (0-90 deg) between a direction and the mean `m`.
pub fn axial_angle(dec: f64, inc: f64, m: &[f64; 3]) -> f64 {
    let v = unit(dec, inc);
    (v[0] * m[0] + v[1] * m[1] + v[2] * m[2]).abs().clamp(0.0, 1.0).acos().to_degrees()
}

/// How a reference mean came about, for the note next to the values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RefKind {
    /// `n` background cubes with a resolved axis.
    Background(usize),
    /// Too few background cubes (or no intervals): `n` cubes with a resolved axis.
    AllCubes(usize),
    None,
}

/// Deviation (deg) of every direction from the axial mean of the reference cubes: those that are background and resolved
/// (`resolved`), or all resolved ones when fewer than [`MIN_BACKGROUND`] qualify. `background[i]` is `None` for a record
/// that is no cube. NaN for a record without a direction.
pub fn deviations(dirs: &[(f64, f64)], resolved: &[bool], background: &[Option<bool>]) -> (Vec<f64>, RefKind) {
    let finite = |i: usize| dirs[i].0.is_finite() && dirs[i].1.is_finite();
    let bg: Vec<usize> = (0..dirs.len()).filter(|&i| finite(i) && resolved[i] && background[i] == Some(true)).collect();
    let (idx, kind) = if bg.len() >= MIN_BACKGROUND {
        (bg.clone(), RefKind::Background(bg.len()))
    } else {
        let all: Vec<usize> = (0..dirs.len()).filter(|&i| finite(i) && resolved[i]).collect();
        let n = all.len();
        (all, RefKind::AllCubes(n))
    };
    let pick: Vec<(f64, f64)> = idx.iter().map(|&i| dirs[i]).collect();
    // nothing resolved at all: use every direction, like the dashboard
    let m = axial_mean(&pick).or_else(|| axial_mean(dirs));
    let kind = if m.is_none() { RefKind::None } else { kind };
    let out = (0..dirs.len()).map(|i| match (&m, finite(i)) { (Some(m), true) => axial_angle(dirs[i].0, dirs[i].1, m), _ => f64::NAN }).collect();
    (out, kind)
}

// ------------------------------------------------------------------------------------ K1 classes against the host fabric

/// Where a cube's K1 lies relative to the host fabric of its specimen (see [`classify_k1`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum K1Class {
    /// Inside the cluster of the host lineation: the angle to the host mean K1 is not above the 95th percentile of the
    /// reference cubes.
    Cluster,
    /// Outside the cluster but still in the host foliation plane: rotated within the foliation.
    InPlane,
    /// Outside the cluster and out of the host foliation plane: a different orientation altogether.
    OffPlane,
    /// K1 not resolved (overall F-test or F12 fails), so its direction says nothing.
    Unresolved,
}

/// The host fabric and the class of every record's K1.
#[derive(Debug, Clone, PartialEq)]
pub struct K1Classes {
    pub class: Vec<K1Class>,
    /// How the reference cubes came about (background cubes, or all cubes with a resolved K1).
    pub kind: RefKind,
    /// Host lineation (axial mean K1 of the reference cubes) and host foliation pole (their axial mean K3, made
    /// perpendicular to the lineation), as unit vectors in the coordinate system of the directions.
    pub lineation: [f64; 3],
    pub pole: [f64; 3],
    /// 95th percentile of the reference cubes' angle to the host lineation (radius of the cluster), deg.
    pub cone95: f64,
    /// 95th percentile of the reference cubes' angle out of the host foliation plane (half-width of the plane band), deg.
    pub plane95: f64,
}

/// Fewer reference cubes than this: no classes (a 95th percentile of a handful of angles means nothing).
pub const MIN_K1_REFERENCE: usize = 8;

/// Percentile `q` (0-100) with linear interpolation between order statistics (numpy's default).
pub fn percentile(v: &[f64], q: f64) -> f64 {
    let mut s: Vec<f64> = v.iter().copied().filter(|x| x.is_finite()).collect();
    if s.is_empty() {
        return f64::NAN;
    }
    s.sort_by(|a, b| a.total_cmp(b));
    let pos = (q / 100.0).clamp(0.0, 1.0) * (s.len() - 1) as f64;
    let (lo, hi) = (pos.floor() as usize, pos.ceil() as usize);
    s[lo] + (s[hi] - s[lo]) * (pos - lo as f64)
}

/// Angle (deg, 0-90) of a direction out of the plane with pole `n`.
fn out_of_plane(v: &[f64; 3], n: &[f64; 3]) -> f64 {
    (v[0] * n[0] + v[1] * n[1] + v[2] * n[2]).abs().clamp(0.0, 1.0).asin().to_degrees()
}

/// Classes of every record's K1 against the host fabric of the specimen.
///
/// Reference cubes: background (`background[i] == Some(true)`) with K1 resolved, or every cube with K1 resolved when
/// fewer than [`MIN_BACKGROUND`] background cubes qualify (as for the deviations). Host lineation = their axial mean K1,
/// host foliation = the plane perpendicular to their axial mean K3 (made perpendicular to the lineation). The cluster is
/// the cone around the lineation that holds 95 % of the reference K1 (`cone95`); the plane band holds 95 % of their
/// angles out of the foliation (`plane95`). A resolved K1 inside the cone is [`K1Class::Cluster`]; outside it but within
/// the band, [`K1Class::InPlane`]; otherwise [`K1Class::OffPlane`]. `None` with fewer than [`MIN_K1_REFERENCE`]
/// reference cubes.
pub fn classify_k1(k1: &[(f64, f64)], k3: &[(f64, f64)], k1_resolved: &[bool], background: &[Option<bool>]) -> Option<K1Classes> {
    let n = k1.len().min(k3.len()).min(k1_resolved.len()).min(background.len());
    let finite = |i: usize| k1[i].0.is_finite() && k1[i].1.is_finite() && k3[i].0.is_finite() && k3[i].1.is_finite();
    let ok: Vec<usize> = (0..n).filter(|&i| finite(i) && k1_resolved[i]).collect();
    let bg: Vec<usize> = ok.iter().copied().filter(|&i| background[i] == Some(true)).collect();
    let (refs, kind) = if bg.len() >= MIN_BACKGROUND { (bg.clone(), RefKind::Background(bg.len())) } else { (ok.clone(), RefKind::AllCubes(ok.len())) };
    if refs.len() < MIN_K1_REFERENCE {
        return None;
    }
    let l = axial_mean(&refs.iter().map(|&i| k1[i]).collect::<Vec<_>>())?;
    let m3 = axial_mean(&refs.iter().map(|&i| k3[i]).collect::<Vec<_>>())?;
    // foliation pole: the mean K3 without its component along the lineation
    let d = m3[0] * l[0] + m3[1] * l[1] + m3[2] * l[2];
    let p = [m3[0] - d * l[0], m3[1] - d * l[1], m3[2] - d * l[2]];
    let np = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
    if np < 1e-9 {
        return None;
    }
    let pole = [p[0] / np, p[1] / np, p[2] / np];
    let cone: Vec<f64> = refs.iter().map(|&i| axial_angle(k1[i].0, k1[i].1, &l)).collect();
    let band: Vec<f64> = refs.iter().map(|&i| out_of_plane(&unit(k1[i].0, k1[i].1), &pole)).collect();
    let (cone95, plane95) = (percentile(&cone, 95.0), percentile(&band, 95.0));
    let class = (0..k1.len())
        .map(|i| {
            if i >= n || !finite(i) || !k1_resolved[i] {
                K1Class::Unresolved
            } else if axial_angle(k1[i].0, k1[i].1, &l) <= cone95 {
                K1Class::Cluster
            } else if out_of_plane(&unit(k1[i].0, k1[i].1), &pole) <= plane95 {
                K1Class::InPlane
            } else {
                K1Class::OffPlane
            }
        })
        .collect();
    Some(K1Classes { class, kind, lineation: l, pole, cone95, plane95 })
}

// ------------------------------------------------------------------------------------ Non-magnetic SWIR 5-zone classification

/// Non-magnetic SWIR alteration zone of a cube (`ams_phyllic_veins_swir_pipeline.py`), ordered from host rock to vein core.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SwirZone {
    Unaltered,
    LeastAltered,
    WeakPhyllic,
    IlliteRich,
    MuscoviteRich,
    PyriteQuartzCore,
}

impl SwirZone {
    pub const ALL: [SwirZone; 6] = [
        SwirZone::Unaltered,
        SwirZone::LeastAltered,
        SwirZone::WeakPhyllic,
        SwirZone::IlliteRich,
        SwirZone::MuscoviteRich,
        SwirZone::PyriteQuartzCore,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SwirZone::Unaltered => "Unaltered rock",
            SwirZone::LeastAltered => "Least altered",
            SwirZone::WeakPhyllic => "Weak phyllic",
            SwirZone::IlliteRich => "Illite-rich",
            SwirZone::MuscoviteRich => "Muscovite-rich",
            SwirZone::PyriteQuartzCore => "Pyrite + quartz core",
        }
    }

    pub fn rgb(self) -> [u8; 3] {
        match self {
            SwirZone::Unaltered => [0x21, 0x66, 0xac],
            SwirZone::LeastAltered => [0x1b, 0x9e, 0x77],
            SwirZone::WeakPhyllic => [0x80, 0xb1, 0x33],
            SwirZone::IlliteRich => [0xe6, 0xab, 0x02],
            SwirZone::MuscoviteRich => [0xe6, 0x55, 0x0d],
            SwirZone::PyriteQuartzCore => [0x86, 0x2e, 0x9c],
        }
    }
}

/// Cube-level SWIR medians across all measured faces of one cube (`compute_specimen_spectral`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwirCubeMetrics {
    pub d2200: f64,
    pub w2200: f64,
    pub ism: f64,
    pub d1900: f64,
    pub d2250: f64,
    pub n_pq_faces: usize,
}

/// Specimen-level background SWIR baselines and derived thresholds for [`classify_swir5`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwirCutoffs {
    pub bg_d19: f64,
    pub bg_w22: f64,
    pub bg_d22_q75: f64,
    pub ism_cut: f64,
    pub w22_la: f64,
    pub d22_la: f64,
    pub kind: RefKind,
}

/// Result of [`classify_swir5`]: per-record zone (`None` when the cube has no SWIR data) and specimen cutoffs.
#[derive(Debug, Clone, PartialEq)]
pub struct SwirClassification {
    pub zones: Vec<Option<SwirZone>>,
    pub cutoffs: SwirCutoffs,
}

/// Classifies each record's cube into the 5 non-magnetic SWIR alteration zones (`ams_phyllic_veins_swir_pipeline.py`).
///
/// Uses cubes outside alteration intervals (`background[i] == Some(true)`) that have SWIR metrics for the specimen
/// baseline; falls back to all cubes with SWIR metrics when no background cubes qualify. Returns `None` if no record has
/// SWIR metrics.
pub fn classify_swir5(metrics: &[Option<&SwirCubeMetrics>], background: &[Option<bool>]) -> Option<SwirClassification> {
    let n = metrics.len().min(background.len());
    let all_idx: Vec<usize> = (0..metrics.len()).filter(|&i| metrics[i].is_some()).collect();
    if all_idx.is_empty() {
        return None;
    }
    let bg_idx: Vec<usize> = (0..n).filter(|&i| metrics[i].is_some() && background[i] == Some(true)).collect();
    let (refs, kind) = if !bg_idx.is_empty() {
        (bg_idx, RefKind::Background(0))
    } else {
        (all_idx, RefKind::AllCubes(0))
    };
    let kind = match kind {
        RefKind::Background(_) => RefKind::Background(refs.len()),
        _ => RefKind::AllCubes(refs.len()),
    };
    let d19s: Vec<f64> = refs.iter().filter_map(|&i| metrics[i].map(|m| m.d1900)).collect();
    let w22s: Vec<f64> = refs.iter().filter_map(|&i| metrics[i].map(|m| m.w2200)).collect();
    let d22s: Vec<f64> = refs.iter().filter_map(|&i| metrics[i].map(|m| m.d2200)).collect();
    let bg_d19 = percentile(&d19s, 50.0);
    let bg_w22 = percentile(&w22s, 50.0);
    let bg_d22_q75 = percentile(&d22s, 75.0);

    let ism_cut = if bg_d19.is_finite() { 3.0_f64.min(3.0 * (0.20 / 0.20_f64.max(bg_d19))) } else { 3.0 };
    let w22_la = if bg_w22.is_finite() { 2197.0_f64.max(bg_w22 + 0.8) } else { 2197.0 };
    let d22_la = if bg_d22_q75.is_finite() { 0.075_f64.max(bg_d22_q75) } else { 0.075 };

    let classify_one = |m: &SwirCubeMetrics| -> SwirZone {
        let (d22, w22, ism, d19, d25) = (m.d2200, m.w2200, m.ism, m.d1900, m.d2250);
        let pq_face = m.n_pq_faces >= 1 && d22.is_finite() && d22 < 0.40;
        let pq_bulk = d19.is_finite() && d19 < 0.08 && d22.is_finite() && d22 < 0.25 && d25.is_finite() && d25 < 0.01;
        if pq_face || pq_bulk {
            return SwirZone::PyriteQuartzCore;
        }
        if w22.is_finite() && w22 >= 2201.4 && ism.is_finite() && ism >= ism_cut {
            return SwirZone::MuscoviteRich;
        }
        if (w22.is_finite() && w22 >= 2199.0 && d22.is_finite() && d22 >= 0.14) || (d22.is_finite() && d22 >= 0.15 && d25.is_finite() && d25 < 0.01) {
            // Cut B splits the phyllic halo: mature white mica / strong ISM stays Illite-rich; outer weaker fringe is Weak phyllic.
            let illite_inner = (w22.is_finite() && w22 >= 2201.4)
                || (w22.is_finite() && w22 >= 2200.0 && ism.is_finite() && ism >= 0.5 * ism_cut);
            return if illite_inner { SwirZone::IlliteRich } else { SwirZone::WeakPhyllic };
        }
        if (w22.is_finite() && w22 >= w22_la && d22.is_finite() && d22 >= 0.065)
            || (d22.is_finite() && d22 >= d22_la && w22.is_finite() && bg_w22.is_finite() && w22 >= bg_w22 + 0.4)
        {
            return SwirZone::LeastAltered;
        }
        SwirZone::Unaltered
    };

    let zones = metrics.iter().map(|m| m.map(classify_one)).collect();
    Some(SwirClassification {
        zones,
        cutoffs: SwirCutoffs { bg_d19, bg_w22, bg_d22_q75, ism_cut, w22_la, d22_la, kind },
    })
}

// ------------------------------------------------------------------------------------ Python dictionary reader

#[derive(Debug, Clone, PartialEq)]
enum Py {
    Num(f64),
    Str(String),
    List(Vec<Py>),
    Dict(Vec<(Py, Py)>),
    Other,
}

struct Parser<'a> {
    s: &'a [u8],
    p: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.p < self.s.len() && (self.s[self.p].is_ascii_whitespace()) {
            self.p += 1;
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.s.get(self.p).copied()
    }
    fn value(&mut self) -> Result<Py, String> {
        match self.peek().ok_or("unexpected end")? {
            b'{' => {
                self.p += 1;
                let mut items = vec![];
                loop {
                    if self.peek() == Some(b'}') {
                        self.p += 1;
                        break;
                    }
                    let k = self.value()?;
                    if self.peek() != Some(b':') {
                        return Err(format!("expected ':' at {}", self.p));
                    }
                    self.p += 1;
                    let v = self.value()?;
                    items.push((k, v));
                    if self.peek() == Some(b',') {
                        self.p += 1;
                    }
                }
                Ok(Py::Dict(items))
            }
            c @ (b'[' | b'(') => {
                self.p += 1;
                let close = if c == b'[' { b']' } else { b')' };
                let mut items = vec![];
                loop {
                    if self.peek() == Some(close) {
                        self.p += 1;
                        break;
                    }
                    items.push(self.value()?);
                    if self.peek() == Some(b',') {
                        self.p += 1;
                    }
                }
                Ok(Py::List(items))
            }
            q @ (b'"' | b'\'') => {
                self.p += 1;
                let st = self.p;
                while self.p < self.s.len() && self.s[self.p] != q {
                    self.p += 1;
                }
                let t = String::from_utf8_lossy(&self.s[st..self.p]).to_string();
                self.p += 1;
                Ok(Py::Str(t))
            }
            c if c == b'-' || c.is_ascii_digit() => {
                let st = self.p;
                self.p += 1;
                while self.p < self.s.len() && (self.s[self.p].is_ascii_digit() || matches!(self.s[self.p], b'.' | b'e' | b'E' | b'-')) {
                    self.p += 1;
                }
                std::str::from_utf8(&self.s[st..self.p]).unwrap_or("").parse().map(Py::Num).map_err(|_| format!("bad number at {st}"))
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                while self.p < self.s.len() && (self.s[self.p].is_ascii_alphanumeric() || self.s[self.p] == b'_') {
                    self.p += 1;
                }
                Ok(Py::Other)
            }
            c => Err(format!("unexpected '{}' at {}", c as char, self.p)),
        }
    }
}

/// The source with its `#` comments removed (a `#` inside a string stays).
fn strip_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut quote: Option<char> = None;
    let mut comment = false;
    for ch in src.chars() {
        if comment {
            if ch == '\n' {
                comment = false;
                out.push(ch);
            }
            continue;
        }
        match quote {
            Some(q) => {
                out.push(ch);
                if ch == q {
                    quote = None;
                }
            }
            None => match ch {
                '#' => comment = true,
                '"' | '\'' => {
                    quote = Some(ch);
                    out.push(ch);
                }
                _ => out.push(ch),
            },
        }
    }
    out
}

/// Reads the `ALTERATION_INTERVALS = {...}` dictionary of a Python file (`ams_intervals_dependancy.py`): specimen ID ->
/// intervals. Only the literal is read; nothing is run.
pub fn parse_python_intervals(src: &str) -> Result<BTreeMap<String, AltIntervals>, String> {
    let text = strip_comments(src);
    // the assignment `ALTERATION_INTERVALS = {...}`: the name also appears in text and comments, so every candidate is tried
    // until one reads as a dictionary of lists
    let mut spec = None;
    let mut last_err = "no ALTERATION_INTERVALS = {...} in this file".to_string();
    for (at, _) in text.match_indices("ALTERATION_INTERVALS") {
        let after = text[at + "ALTERATION_INTERVALS".len()..].trim_start();
        let Some(r) = after.strip_prefix('=') else { continue };
        if !r.trim_start().starts_with('{') {
            continue;
        }
        let mut p = Parser { s: text.as_bytes(), p: text.len() - r.len() };
        match p.value() {
            Ok(Py::Dict(d)) if d.iter().any(|(_, v)| matches!(v, Py::List(_))) => {
                spec = Some(d);
                break;
            }
            Ok(_) => last_err = "ALTERATION_INTERVALS is not a dictionary of lists".to_string(),
            Err(e) => last_err = e,
        }
    }
    let spec = spec.ok_or(last_err)?;
    let key = |v: &Py| if let Py::Str(s) = v { Some(s.clone()) } else { None };
    let mut out = BTreeMap::new();
    for (k, v) in spec {
        let (Some(id), Py::List(list)) = (key(&k), v) else { continue };
        let mut ivs = AltIntervals::default();
        for item in list {
            let Py::Dict(fields) = item else { continue };
            let mut iv = AltInterval { kind: "unspecified".into(), ..Default::default() };
            for (fk, fv) in fields {
                match (key(&fk).as_deref(), fv) {
                    (Some("type"), Py::Str(s)) => iv.kind = s,
                    (Some("priority"), Py::Num(n)) => iv.priority = n as i64,
                    (Some("cubes"), Py::Dict(c)) => {
                        for (l, r) in c {
                            if let (Some(l), Py::List(r)) = (key(&l), r) {
                                if let (Some(Py::Num(a)), Some(Py::Num(b)), Some(l)) = (r.get(0), r.get(1), l.chars().next()) {
                                    iv.cubes.insert(l.to_ascii_uppercase(), (*a as u32, *b as u32));
                                }
                            }
                        }
                    }
                    (Some(f @ ("add" | "exclude")), Py::List(l)) => {
                        let names: Vec<String> = l.iter().filter_map(key).map(|s| s.trim().to_uppercase()).collect();
                        if f == "add" { iv.add = names } else { iv.exclude = names }
                    }
                    _ => {}
                }
            }
            ivs.intervals.push(iv);
        }
        out.insert(id, ivs);
    }
    if out.is_empty() {
        return Err("ALTERATION_INTERVALS holds no specimen".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Host fabric: K1 about north and horizontal, foliation horizontal (K3 vertical), with a little scatter.
    fn host(n: usize) -> (Vec<(f64, f64)>, Vec<(f64, f64)>) {
        let k1 = (0..n).map(|i| (((i as f64 * 2.3).sin() * 8.0).rem_euclid(360.0), (i as f64 * 1.7).cos() * 4.0)).collect();
        let k3 = (0..n).map(|i| ((i as f64 * 40.0) % 360.0, 85.0 + (i as f64).sin() * 3.0)).collect();
        (k1, k3)
    }

    #[test]
    fn k1_is_cluster_in_plane_off_plane_or_unresolved() {
        let (mut k1, mut k3) = host(40);
        let mut res = vec![true; 40];
        let mut bg = vec![Some(true); 40];
        // altered cubes: one near the lineation, one turned 60 deg within the foliation, one 60 deg out of it, one unresolved
        for (d, r) in [((2.0, 1.0), true), ((60.0, 0.0), true), ((0.0, 60.0), true), ((90.0, 45.0), false)] {
            k1.push(d);
            k3.push((180.0, 88.0));
            res.push(r);
            bg.push(Some(false));
        }
        let c = classify_k1(&k1, &k3, &res, &bg).unwrap();
        assert_eq!(c.kind, RefKind::Background(40));
        assert_eq!(&c.class[40..], &[K1Class::Cluster, K1Class::InPlane, K1Class::OffPlane, K1Class::Unresolved]);
        // 95 % of the reference cubes are in the cluster (the percentile is interpolated, so 38 of 40)
        assert_eq!(c.class[..40].iter().filter(|&&k| k == K1Class::Cluster).count(), 38);
        assert!(c.cone95 > 3.0 && c.cone95 < 12.0 && c.plane95 < 6.0, "{c:?}");
        // the pole is perpendicular to the lineation and close to vertical
        let dot = c.pole.iter().zip(c.lineation.iter()).map(|(a, b)| a * b).sum::<f64>();
        assert!(dot.abs() < 1e-9 && c.pole[2].abs() > 0.99);
    }

    #[test]
    fn k1_classes_need_enough_reference_cubes_and_fall_back_to_all_resolved_cubes() {
        let (k1, k3) = host(12);
        // no background cubes: all resolved cubes are the reference
        let c = classify_k1(&k1, &k3, &[true; 12], &[Some(false); 12]).unwrap();
        assert_eq!(c.kind, RefKind::AllCubes(12));
        // too few resolved cubes: no classes
        let mut res = vec![false; 12];
        res[..MIN_K1_REFERENCE - 1].iter_mut().for_each(|r| *r = true);
        assert!(classify_k1(&k1, &k3, &res, &[Some(true); 12]).is_none());
    }

    #[test]
    fn the_percentile_matches_numpy() {
        let v = [1.0, 2.0, 3.0, 4.0, 10.0];
        assert!((percentile(&v, 95.0) - 8.8).abs() < 1e-12);
        assert!((percentile(&v, 50.0) - 3.0).abs() < 1e-12);
        assert!(percentile(&[], 95.0).is_nan());
    }

    const SRC: &str = r#"
"""Edit ALTERATION_INTERVALS below, like  ALTERATION_INTERVALS = {x}  in the notes"""
# comment with a brace {
ALTERATION_INTERVALS = {
    "ER26PB002": [
        {"type": "brown/red halo",   "cubes": {"A": (21, 29), "B": (19, 29)}, "add": ["C24"]},
        {"type": "brown/red strong", "cubes": {"A": (23, 28)}, "add": ["C24"], "priority": 1},  # strong
    ],
    "ER26PB004": [
        {"type": "halo", "cubes": {"D": (15, 30)}, "exclude": ["D23"]},
        {"type": "strong", "add": ["A24", "A25"], "priority": 1},
    ],
    # "ER26PB015": [ {"type": "x"} ],
}
VEIN_TYPE = {}
"#;

    #[test]
    fn the_python_dictionary_is_read_without_running_it() {
        let m = parse_python_intervals(SRC).unwrap();
        assert_eq!(m.keys().cloned().collect::<Vec<_>>(), ["ER26PB002", "ER26PB004"]);
        let a = &m["ER26PB002"];
        assert_eq!(a.intervals.len(), 2);
        assert_eq!(a.intervals[0].cubes[&'A'], (21, 29));
        assert_eq!(a.intervals[1].priority, 1);
        assert_eq!(a.intervals[0].add, ["C24"]);
        assert!(parse_python_intervals("x = 1").is_err());
    }

    #[test]
    fn a_cube_is_background_outside_every_interval_and_exclude_and_add_work_per_cube() {
        let m = parse_python_intervals(SRC).unwrap();
        let a = &m["ER26PB002"];
        assert_eq!(a.altered("A21"), Some(true));
        assert_eq!(a.altered("A30"), Some(false));
        assert_eq!(a.altered("C24"), Some(true), "added single cube");
        assert_eq!(a.altered("C23"), Some(false));
        assert_eq!(a.altered("B19_CANTED"), Some(true), "a suffix after the slice does not matter");
        assert_eq!(a.altered("hello"), None);
        let b = &m["ER26PB004"];
        assert_eq!(b.altered("D15"), Some(true));
        assert_eq!(b.altered("D23"), Some(false), "excluded");
        assert_eq!(b.altered("A25"), Some(true));
    }

    #[test]
    fn the_intervals_survive_json() {
        let m = parse_python_intervals(SRC).unwrap();
        let v = m["ER26PB004"].to_json("test");
        assert_eq!(AltIntervals::from_json(&v), Some(m["ER26PB004"].clone()));
    }

    #[test]
    fn deviation_is_the_axial_angle_to_the_mean_of_the_background() {
        // five background cubes with K1 near 90/0 (the axis 90 and 270 count the same), one altered cube at 0/0
        let dirs = [(90.0, 0.0), (270.0, 2.0), (92.0, 1.0), (88.0, 0.0), (270.0, -1.0), (0.0, 0.0)];
        let ok = [true; 6];
        let bg = [Some(true), Some(true), Some(true), Some(true), Some(true), Some(false)];
        let (d, kind) = deviations(&dirs, &ok, &bg);
        assert_eq!(kind, RefKind::Background(5));
        assert!(d[..5].iter().all(|x| *x < 3.0), "{d:?}");
        assert!((d[5] - 90.0).abs() < 3.0, "{d:?}");
        // too few background cubes: all resolved cubes make the reference
        let bg2 = [Some(false), Some(false), Some(true), Some(false), Some(false), Some(false)];
        assert!(matches!(deviations(&dirs, &ok, &bg2).1, RefKind::AllCubes(6)));
        // an unresolved axis is not part of the reference but still gets its angle; no direction gives NaN
        let mut dirs3 = dirs;
        dirs3[1] = (f64::NAN, f64::NAN);
        let ok3 = [true, true, true, true, true, false];
        let (d3, _) = deviations(&dirs3, &ok3, &bg);
        assert!(d3[1].is_nan() && d3[5].is_finite());
    }

    #[test]
    fn swir5_classifies_all_six_zones_in_priority_order() {
        let m = |d2200, w2200, ism, d1900, d2250, n_pq_faces| SwirCubeMetrics { d2200, w2200, ism, d1900, d2250, n_pq_faces };
        // Background cubes: wetter core (D1900 = 0.25 -> ism_cut = 2.4, 0.5*ism_cut = 1.2), W2200 = 2196.0, D2200_q75 = 0.05
        let cubes = vec![
            Some(m(0.04, 2196.0, 0.2, 0.25, 0.05, 0)), // Unaltered (bg)
            Some(m(0.05, 2196.0, 0.3, 0.25, 0.05, 0)), // Unaltered (bg)
            Some(m(0.08, 2197.1, 0.4, 0.20, 0.04, 0)), // Least altered (w2200 >= 2197.0 & d2200 >= 0.065)
            Some(m(0.16, 2196.5, 0.8, 0.20, 0.005, 0)), // Weak phyllic (chlorite destroyed: d2250 < 0.01 & d2200 >= 0.15, w2200 < 2200)
            Some(m(0.20, 2200.5, 1.1, 0.20, 0.02, 0)), // Weak phyllic (w2200 in [2200.0, 2201.4) but ism 1.1 < 0.5*ism_cut 1.2)
            Some(m(0.20, 2200.5, 1.3, 0.20, 0.02, 0)), // Illite-rich (w2200 >= 2200.0 & ism 1.3 >= 0.5*ism_cut 1.2)
            Some(m(0.30, 2202.0, 2.0, 0.15, 0.005, 0)), // Illite-rich (w2200 >= 2201.4 regardless of low ism)
            Some(m(0.35, 2201.5, 2.5, 0.15, 0.005, 0)), // Muscovite-rich (w2200 >= 2201.4 & ism >= 2.4)
            Some(m(0.30, 2202.0, 3.5, 0.12, 0.005, 1)), // Pyrite+qtz core (n_pq_faces >= 1 & d2200 < 0.40, beats Muscovite)
            Some(m(0.10, 2200.0, 1.2, 0.05, 0.005, 0)), // Pyrite+qtz core (whole-cube dilution: d1900 < 0.08 & d2200 < 0.25 & d2250 < 0.01)
            None,                                        // No SWIR data
        ];
        let refs: Vec<Option<&SwirCubeMetrics>> = cubes.iter().map(|c| c.as_ref()).collect();
        let bg = [
            Some(true),
            Some(true),
            Some(false),
            Some(false),
            Some(false),
            Some(false),
            Some(false),
            Some(false),
            Some(false),
            Some(false),
            Some(false),
        ];
        let res = classify_swir5(&refs, &bg).unwrap();
        assert_eq!(res.cutoffs.kind, RefKind::Background(2));
        assert!((res.cutoffs.ism_cut - 2.4).abs() < 1e-12);
        assert!((res.cutoffs.w22_la - 2197.0).abs() < 1e-12);
        assert!((res.cutoffs.d22_la - 0.075).abs() < 1e-12);
        assert_eq!(
            res.zones,
            vec![
                Some(SwirZone::Unaltered),
                Some(SwirZone::Unaltered),
                Some(SwirZone::LeastAltered),
                Some(SwirZone::WeakPhyllic),
                Some(SwirZone::WeakPhyllic),
                Some(SwirZone::IlliteRich),
                Some(SwirZone::IlliteRich),
                Some(SwirZone::MuscoviteRich),
                Some(SwirZone::PyriteQuartzCore),
                Some(SwirZone::PyriteQuartzCore),
                None,
            ]
        );
    }

    #[test]
    fn swir5_falls_back_to_all_cubes_and_handles_nans() {
        let m = |d2200, w2200, ism, d1900, d2250, n_pq_faces| SwirCubeMetrics { d2200, w2200, ism, d1900, d2250, n_pq_faces };
        let cubes = vec![
            Some(m(0.04, f64::NAN, f64::NAN, f64::NAN, 0.04, 0)),
            Some(m(0.20, 2199.5, f64::NAN, 0.15, 0.03, 0)), // Weak phyllic even when ISM is NaN
            Some(m(0.20, 2201.6, f64::NAN, 0.15, 0.03, 0)), // Illite-rich when W2200 >= 2201.4 even if ISM is NaN
        ];
        let refs: Vec<Option<&SwirCubeMetrics>> = cubes.iter().map(|c| c.as_ref()).collect();
        let bg = [Some(false), Some(false), Some(false)];
        let res = classify_swir5(&refs, &bg).unwrap();
        assert_eq!(res.cutoffs.kind, RefKind::AllCubes(3));
        assert!((res.cutoffs.ism_cut - 3.0).abs() < 1e-12);
        assert!((res.cutoffs.w22_la - 2201.35).abs() < 1e-12);
        assert_eq!(res.zones, vec![Some(SwirZone::Unaltered), Some(SwirZone::WeakPhyllic), Some(SwirZone::IlliteRich)]);
        // All-NaN W2200 / D1900 baseline falls back to 2197.0 / 3.0 without NaN cutoffs
        let all_nan = [Some(m(0.04, f64::NAN, f64::NAN, f64::NAN, 0.04, 0))];
        let res_nan = classify_swir5(&[all_nan[0].as_ref()], &[Some(false)]).unwrap();
        assert!((res_nan.cutoffs.ism_cut - 3.0).abs() < 1e-12);
        assert!((res_nan.cutoffs.w22_la - 2197.0).abs() < 1e-12);
        assert!((res_nan.cutoffs.d22_la - 0.075).abs() < 1e-12);
        assert_eq!(res_nan.zones, vec![Some(SwirZone::Unaltered)]);
        // None when zero cubes have SWIR data
        assert!(classify_swir5(&[None, None], &[Some(true), Some(true)]).is_none());
    }
}
