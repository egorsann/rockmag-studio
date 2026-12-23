//! AIRM / AARM remanence anisotropy (JR6 Rema6 multi-position parsing, tensor fit, and AMS matching).

use crate::ams::Specimen;
use crate::coords::{CoordSys, Orientation};
use crate::tensor::{dec_inc, dot, eig_sym, mat_vec, norm, Mat3, Vec3};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct Jr6Row {
    pub name: String,
    pub step: String,
    /// Remanence vector in JR6 specimen coordinates [N, E, D] (A/m).
    pub vector: Vec3,
    pub az: f64,
    pub dip: f64,
    pub bed: (f64, f64),
    pub fold: (f64, f64),
    pub params: Option<[i32; 4]>,
    pub prec: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PosMeasurement {
    pub label: String,
    pub position: u32,
    /// Measured remanence vector in JR6 specimen coordinates [N, E, D] (A/m).
    pub vector: Vec3,
    /// Angle (deg) between measured remanence and Rema6 field direction.
    pub off_angle: f64,
    /// True for the last measurement at each Rema6 position (which enters the fit).
    pub used: bool,
}

#[derive(Debug, Clone)]
pub struct RemTensor {
    pub name: String,
    /// Symmetric tensor in JR6 specimen coordinates [N, E, D].
    pub tensor: Mat3,
    pub k: [f64; 3],
    /// Principal eigenvectors [K1, K2, K3] in JR6 specimen coordinates [N, E, D].
    pub vecs: [Vec3; 3],
    pub mean: f64,
    pub measurements: Vec<PosMeasurement>,
    pub misfit: f64,
    pub n_positions: usize,
}

impl RemTensor {
    pub fn k_norm(&self) -> [f64; 3] {
        if self.mean == 0.0 {
            return [0.0; 3];
        }
        [self.k[0] / self.mean, self.k[1] / self.mean, self.k[2] / self.mean]
    }
    pub fn p(&self) -> f64 {
        if self.k[2] > 0.0 { self.k[0] / self.k[2] } else { f64::NAN }
    }
    pub fn l(&self) -> f64 {
        if self.k[1] > 0.0 { self.k[0] / self.k[1] } else { f64::NAN }
    }
    pub fn f(&self) -> f64 {
        if self.k[2] > 0.0 { self.k[1] / self.k[2] } else { f64::NAN }
    }
    pub fn pj(&self) -> f64 {
        pj(self.k)
    }
    pub fn t(&self) -> f64 {
        shape_t(self.k)
    }
    /// True if any used measurement is an axial position (`U1..U6`).
    pub fn has_axial_positions(&self) -> bool {
        self.measurements.iter().any(|m| m.used && m.position < 7)
    }
    /// True if at least 6 used measurements lie on the A-mode face-diagonal directions (`U7..U18`).
    pub fn has_a_mode(&self) -> bool {
        self.measurements.iter().filter(|m| m.used && (7..=18).contains(&m.position)).count() >= 6
    }
    /// Refit the tensor using only the A-mode face-diagonal positions (`U7..U18`, 6 antipodal pairs).
    /// Axial positions (`U1..U6`) are marked unused (`used = false`) in the returned copy.
    pub fn a_mode_tensor(&self) -> Option<RemTensor> {
        let mut meas = self.measurements.clone();
        let mut used = Vec::new();
        for m in &mut meas {
            if m.used && (7..=18).contains(&m.position) {
                if let Some(h) = position_dir(m.position) {
                    used.push((h, m.vector));
                }
            } else {
                m.used = false;
            }
        }
        if used.len() < 6 {
            return None;
        }
        let (t, misfit) = fit_tensor(&used)?;
        let (k, v) = eig_sym(&t);
        Some(RemTensor {
            name: self.name.clone(),
            tensor: t,
            k,
            vecs: [lower(v[0]), lower(v[1]), lower(v[2])],
            mean: (k[0] + k[1] + k[2]) / 3.0,
            measurements: meas,
            misfit,
            n_positions: used.len(),
        })
    }
}

/// Extract core/specimen prefix from a filename stem (matching `arm_core::aniso::core_of`).
pub fn core_of(stem: &str) -> String {
    stem.split(|c: char| c == '_' || c == '-' || c == ' ' || c == '.')
        .next()
        .unwrap_or("")
        .to_string()
}

/// Convert a symmetric tensor from JR6/Rema6 `[N, E, D]` coordinates to `ams_core` `[E, N, D]` coordinates (`P T P^T`).
pub fn ned_tensor_to_end(t: &Mat3) -> Mat3 {
    [
        [t[1][1], t[1][0], t[1][2]],
        [t[0][1], t[0][0], t[0][2]],
        [t[2][1], t[2][0], t[2][2]],
    ]
}

/// Compute `ams_core::params` values and `[K1, K2, K3]` `(dec, inc)` pairs in `[E, N, D]` for a `RemTensor`.
/// Susceptibility-only parameters (`Kmean` at index 0, `K1..K3_unnorm*` at 28..31, `FTest`, `Phase_Angle*`)
/// are left `NaN` because the JR-6 measures remanence only, never magnetic susceptibility.
pub fn rem_tensor_params(t: &RemTensor, rot_end: &Mat3) -> ([f64; crate::params::N_PARAMS], [(f64, f64); 3]) {
    let di = tensor_di(t, rot_end);
    let mut v = [f64::NAN; crate::params::N_PARAMS];
    if let Some(s) = crate::tensor::Shape::from_k(t.k) {
        v[1..9].copy_from_slice(&[s.l, s.f, s.p, s.pj, s.t, s.u, s.q, s.e]);
    }
    let kn = t.k_norm();
    for a in 0..3 {
        v[9 + a] = kn[a];
        v[12 + 2 * a] = di[a].0;
        v[13 + 2 * a] = di[a].1;
    }
    v[31] = di[0].1;
    v[32] = 90.0 - di[2].1;
    v[33] = if di[2].0 > 180.0 { di[2].0 - 180.0 } else { di[2].0 + 180.0 };
    (v, di)
}

/// Compute Jelinek normalized mean tensor principal axes `[K1, K2, K3]` in `[E, N, D]`,
/// preserving `K1 >= K2 >= K3` ordering even for negative (diamagnetic) mean tensors.
pub fn mean_principal_axes(tensors_end: &[Mat3]) -> Option<[Vec3; 3]> {
    if tensors_end.is_empty() {
        return None;
    }
    let mut sum = [[0.0f64; 3]; 3];
    let mut count = 0usize;
    for t in tensors_end {
        let tr = t[0][0] + t[1][1] + t[2][2];
        let mean = tr / 3.0;
        let denom = mean.abs();
        if !denom.is_finite() || denom <= 1e-30 {
            continue;
        }
        for r in 0..3 {
            for c in 0..3 {
                sum[r][c] += t[r][c] / denom;
            }
        }
        count += 1;
    }
    if count == 0 {
        return None;
    }
    let inv = 1.0 / count as f64;
    let avg = [
        [sum[0][0] * inv, sum[0][1] * inv, sum[0][2] * inv],
        [sum[1][0] * inv, sum[1][1] * inv, sum[1][2] * inv],
        [sum[2][0] * inv, sum[2][1] * inv, sum[2][2] * inv],
    ];
    let (_, vecs) = eig_sym(&avg);
    Some([lower(vecs[0]), lower(vecs[1]), lower(vecs[2])])
}

/// Convert a JR6/Rema6 [N, E, D] vector to `ams_core::tensor` [E, N, D] coordinates.
pub fn ned_to_ams_end(v: Vec3) -> Vec3 {
    [v[1], v[0], v[2]]
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Jr6Orient {
    pub az: f64,
    pub dip: f64,
    pub bed: (f64, f64),
    pub fold: (f64, f64),
    pub params: Option<[i32; 4]>,
}

#[derive(Debug, Clone, Default)]
pub struct LoadedAirm {
    pub files: Vec<PathBuf>,
    pub tensors: Vec<RemTensor>,
    pub src: Vec<usize>,
    pub labels: Vec<String>,
    pub row_orient: Vec<Jr6Orient>,
}

fn norm_name(s: &str) -> String {
    s.trim_matches(|c: char| !c.is_ascii_alphanumeric()).to_ascii_uppercase()
}

fn strip_core_prefix(s: &str) -> &str {
    if let Some((head, tail)) = s.split_once('_') {
        if !head.is_empty() && head.chars().all(|c| c.is_ascii_digit()) {
            return tail;
        }
    }
    s
}

fn same_tail_or_delimited(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let sa = strip_core_prefix(a);
    let sb = strip_core_prefix(b);
    if sa == sb {
        return true;
    }
    let has_sep = |long: &str, short: &str| {
        if let Some(rest) = long.strip_prefix(short) {
            return rest.starts_with(|c: char| !c.is_ascii_alphanumeric());
        }
        if let Some(rest) = long.strip_suffix(short) {
            return rest.ends_with(|c: char| !c.is_ascii_alphanumeric());
        }
        false
    };
    has_sep(a, b) || has_sep(b, a)
}

pub fn match_spec_index(airm_name: &str, specs: &[Specimen]) -> Option<usize> {
    let want = norm_name(airm_name);
    if want.is_empty() {
        return None;
    }
    if let Some(i) = specs.iter().position(|s| norm_name(&s.name) == want) {
        return Some(i);
    }
    specs.iter().position(|s| same_tail_or_delimited(&want, &norm_name(&s.name)))
}

fn core_digits(ams_path: &Path) -> Option<String> {
    let stem = ams_path.file_stem()?.to_str()?;
    let first = stem.split(['_', '-', ' ', '.']).next().unwrap_or(stem);
    let digits: String = first.chars().rev().take_while(|c| c.is_ascii_digit()).collect::<String>().chars().rev().collect();
    if digits.len() >= 2 { Some(digits) } else { None }
}

fn is_jr6_ext(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map_or(false, |e| matches!(e.to_ascii_lowercase().as_str(), "jr6" | "jra"))
}

pub fn discover_jr6_files(ams_path: &Path) -> Vec<PathBuf> {
    const MAX_DIRS: usize = 400;
    const MAX_FILES: usize = 120;
    let Some(start_dir) = ams_path.parent() else {
        return vec![];
    };
    let mut visited_dirs: HashSet<PathBuf> = HashSet::new();
    let mut seen_files: HashSet<PathBuf> = HashSet::new();
    let mut raw_hits: Vec<(usize, PathBuf)> = vec![];
    let mut dirs_left = MAX_DIRS;

    let mut dir_opt = Some(start_dir);
    for depth in 0..=4 {
        let Some(root) = dir_opt else {
            break;
        };
        let mut stack = vec![root.to_path_buf()];
        while let Some(d) = stack.pop() {
            if dirs_left == 0 || raw_hits.len() >= MAX_FILES {
                break;
            }
            let canon = d.canonicalize().unwrap_or_else(|_| d.clone());
            if !visited_dirs.insert(canon) {
                continue;
            }
            dirs_left -= 1;
            let Ok(rd) = std::fs::read_dir(&d) else {
                continue;
            };
            let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|x| x.path())).collect();
            entries.sort();
            for p in entries {
                if p.is_dir() {
                    let hidden = p.file_name().and_then(|n| n.to_str()).map_or(false, |n| n.starts_with('.'));
                    if !hidden {
                        stack.push(p);
                    }
                } else if is_jr6_ext(&p) && seen_files.insert(p.clone()) {
                    raw_hits.push((depth, p));
                    if raw_hits.len() >= MAX_FILES {
                        break;
                    }
                }
            }
        }
        dir_opt = root.parent();
    }

    let digits = core_digits(ams_path);
    let in_raw = |p: &Path| {
        p.components()
            .any(|c| c.as_os_str().to_str().map_or(false, |s| s.to_ascii_lowercase().ends_with("_raw")))
    };
    let has_non_raw = raw_hits.iter().any(|(_, p)| !in_raw(p));
    if has_non_raw {
        raw_hits.retain(|(_, p)| !in_raw(p));
    }
    let is_use = |p: &Path| {
        p.file_stem()
            .and_then(|s| s.to_str())
            .map_or(false, |s| s.to_ascii_lowercase().ends_with("_use"))
    };
    // If `<stem>_use.jr6` sits alongside `<stem>.jr6`, keep only the `_use` file to avoid duplicate markers.
    let use_bases: HashSet<(PathBuf, String)> = raw_hits
        .iter()
        .filter(|(_, p)| is_use(p))
        .filter_map(|(_, p)| {
            let parent = p.parent()?.to_path_buf();
            let stem = p.file_stem()?.to_str()?;
            let base = stem[..stem.len() - 4].to_ascii_lowercase();
            Some((parent, base))
        })
        .collect();
    raw_hits.retain(|(_, p)| {
        if is_use(p) {
            return true;
        }
        let Some(parent) = p.parent() else { return true };
        let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else { return true };
        !use_bases.contains(&(parent.to_path_buf(), stem.to_ascii_lowercase()))
    });

    raw_hits.sort_by_key(|(depth, p)| {
        let s = p.to_string_lossy().to_ascii_lowercase();
        let core_match = digits.as_deref().map_or(false, |d| s.contains(d));
        let airm_name = s.contains("airm") || s.contains("aarm");
        (!core_match, !is_use(p), !airm_name, *depth, s)
    });
    if let Some(d) = digits.as_deref() {
        let matching: Vec<PathBuf> = raw_hits
            .iter()
            .filter(|(_, p)| p.to_string_lossy().contains(d))
            .map(|(_, p)| p.clone())
            .collect();
        if !matching.is_empty() {
            return matching;
        }
    }
    raw_hits.into_iter().map(|(_, p)| p).collect()
}

pub fn load_airm_from_files(paths: &[PathBuf]) -> Result<LoadedAirm, String> {
    let mut out = LoadedAirm::default();
    let mut name_counts: HashMap<String, usize> = HashMap::new();
    let mut raw_entries: Vec<(RemTensor, usize, Jr6Orient)> = vec![];

    for p in paths {
        let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let text = String::from_utf8_lossy(&bytes);
        let rows = parse_jr6_rows(&text)?;
        let aniso_names: HashSet<String> = anisotropy_specimens(&rows).into_iter().collect();
        if aniso_names.is_empty() {
            continue;
        }
        let filtered: Vec<Jr6Row> = rows.into_iter().filter(|r| aniso_names.contains(&r.name)).collect();
        let mut orient_by_name: HashMap<String, Jr6Orient> = HashMap::new();
        for r in &filtered {
            orient_by_name.entry(r.name.clone()).or_insert(Jr6Orient {
                az: r.az,
                dip: r.dip,
                bed: r.bed,
                fold: r.fold,
                params: r.params,
            });
        }
        let tensors = tensors_from_rows(&filtered);
        if tensors.is_empty() {
            continue;
        }
        let fi = out.files.len();
        out.files.push(p.clone());
        for t in tensors {
            *name_counts.entry(t.name.clone()).or_insert(0) += 1;
            let o = orient_by_name.get(&t.name).copied().unwrap_or(Jr6Orient {
                az: 0.0,
                dip: 0.0,
                bed: (0.0, 0.0),
                fold: (0.0, 0.0),
                params: None,
            });
            raw_entries.push((t, fi, o));
        }
    }

    for (t, fi, o) in raw_entries {
        let dup = name_counts.get(&t.name).copied().unwrap_or(0) > 1;
        let label = if dup {
            let fname = out.files[fi].file_stem().and_then(|s| s.to_str()).unwrap_or("file");
            format!("{} ({fname})", t.name)
        } else {
            t.name.clone()
        };
        out.labels.push(label);
        out.src.push(fi);
        out.row_orient.push(o);
        out.tensors.push(t);
    }
    Ok(out)
}

pub fn jr6_rotation(o: &Jr6Orient, cs: CoordSys, fallback: &Orientation) -> Mat3 {
    let has_local = o.az.abs() > 1e-9 || o.dip.abs() > 1e-9 || o.bed.0.abs() > 1e-9 || o.bed.1.abs() > 1e-9;
    if has_local {
        Orientation {
            azimuth: o.az,
            dip: o.dip,
            bed_strike: o.bed.0,
            bed_dip: o.bed.1,
            paleo_dec: fallback.paleo_dec,
        }
        .rotation(cs)
    } else {
        fallback.rotation(cs)
    }
}

pub fn tensor_di(t: &RemTensor, rot_end: &Mat3) -> [(f64, f64); 3] {
    [0, 1, 2].map(|k| dec_inc(mat_vec(rot_end, ned_to_ams_end(t.vecs[k]))))
}

pub fn meas_di(t: &RemTensor, rot_end: &Mat3) -> Vec<(f64, f64)> {
    t.measurements
        .iter()
        .filter(|m| m.used && norm(m.vector) > 0.0)
        .map(|m| dec_inc(mat_vec(rot_end, ned_to_ams_end(m.vector))))
        .collect()
}

fn cut(l: &[char], a: usize, b: usize) -> String {
    if a >= l.len() {
        return String::new();
    }
    l[a..b.min(l.len())].iter().collect::<String>().trim().to_string()
}

fn parse_f64_eu(s: &str) -> Option<f64> {
    s.trim().replace(',', ".").parse().ok()
}

pub fn parse_jr6_rows(text: &str) -> Result<Vec<Jr6Row>, String> {
    let mut rows = vec![];
    for (idx, raw) in text.lines().enumerate() {
        let line = raw.trim_end_matches(&['\r', '\n'][..]);
        if line.trim().is_empty() {
            continue;
        }
        let l: Vec<char> = line.chars().collect();
        let fixed = || -> Option<Jr6Row> {
            let name = cut(&l, 0, 10);
            let step = cut(&l, 10, 18);
            let x = parse_f64_eu(&cut(&l, 18, 24))? as f32 as f64;
            let y = parse_f64_eu(&cut(&l, 24, 30))? as f32 as f64;
            let z = parse_f64_eu(&cut(&l, 30, 36))? as f32 as f64;
            let exp = parse_f64_eu(&cut(&l, 36, 40))?;
            let k = 10f64.powf(exp);
            let g = |a, b| parse_f64_eu(&cut(&l, a, b)).unwrap_or(0.0);
            let params = if l.len() >= 76 {
                Some([
                    cut(&l, 64, 67).parse().ok()?,
                    cut(&l, 67, 70).parse().ok()?,
                    cut(&l, 70, 73).parse().ok()?,
                    cut(&l, 73, 76).parse().ok()?,
                ])
            } else {
                None
            };
            let prec = if l.len() > 76 { g(76, 80) } else { 0.0 };
            Some(Jr6Row {
                name,
                step,
                vector: [x * k, y * k, z * k],
                az: g(40, 44),
                dip: g(44, 48),
                bed: (g(48, 52), g(52, 56)),
                fold: (g(56, 60), g(60, 64)),
                params,
                prec,
            })
        };
        if let Some(r) = fixed().filter(|r| !r.name.is_empty()) {
            rows.push(r);
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let free = || -> Option<Jr6Row> {
            if parts.len() < 6 {
                return None;
            }
            let x = parse_f64_eu(parts[2])? as f32 as f64;
            let y = parse_f64_eu(parts[3])? as f32 as f64;
            let z = parse_f64_eu(parts[4])? as f32 as f64;
            let exp = parse_f64_eu(parts[5])?;
            let k = 10f64.powf(exp);
            let at = |i: usize| parts.get(i).and_then(|s| parse_f64_eu(s)).unwrap_or(0.0);
            Some(Jr6Row {
                name: parts[0].to_string(),
                step: parts[1].to_string(),
                vector: [x * k, y * k, z * k],
                az: at(6),
                dip: at(7),
                bed: (at(8), at(9)),
                fold: (at(10), at(11)),
                params: None,
                prec: 0.0,
            })
        };
        if let Some(r) = free() {
            rows.push(r);
        } else {
            return Err(format!("line {}: cannot read JR6 record", idx + 1));
        }
    }
    Ok(rows)
}

pub fn position_dir(n: u32) -> Option<Vec3> {
    let s = std::f64::consts::FRAC_1_SQRT_2;
    Some(match n {
        1 => [1.0, 0.0, 0.0],
        2 => [-1.0, 0.0, 0.0],
        3 => [0.0, 1.0, 0.0],
        4 => [0.0, -1.0, 0.0],
        5 => [0.0, 0.0, 1.0],
        6 => [0.0, 0.0, -1.0],
        7 => [s, s, 0.0],
        8 => [-s, -s, 0.0],
        9 => [s, -s, 0.0],
        10 => [-s, s, 0.0],
        11 => [0.0, s, s],
        12 => [0.0, -s, -s],
        13 => [0.0, s, -s],
        14 => [0.0, -s, s],
        15 => [s, 0.0, s],
        16 => [-s, 0.0, -s],
        17 => [-s, 0.0, s],
        18 => [s, 0.0, -s],
        _ => return None,
    })
}

pub fn position_of(label: &str) -> Option<u32> {
    let t = label.trim();
    let mut c = t.chars();
    let first = c.next()?.to_ascii_uppercase();
    let n: usize = c.as_str().trim().parse().ok()?;
    if n == 0 {
        return None;
    }
    const P: [u32; 15] = [10, 7, 1, 9, 8, 14, 11, 3, 13, 12, 18, 15, 5, 17, 16];
    const B: [u32; 6] = [7, 9, 11, 13, 15, 17];
    const D: [u32; 3] = [1, 3, 5];
    let u = match first {
        'U' if n <= 18 => n as u32,
        'A' if n <= 12 => n as u32 + 6,
        'B' if n <= 6 => B[n - 1],
        'C' if n <= 6 => n as u32,
        'D' if n <= 3 => D[n - 1],
        'P' if n <= 15 => P[n - 1],
        _ => return None,
    };
    Some(u)
}

fn vec_angle(a: Vec3, b: Vec3) -> f64 {
    let na = norm(a) * norm(b);
    if na == 0.0 {
        return 0.0;
    }
    (dot(a, b) / na).clamp(-1.0, 1.0).acos().to_degrees()
}

fn lower(v: Vec3) -> Vec3 {
    if v[2] < 0.0 { [-v[0], -v[1], -v[2]] } else { v }
}

pub fn pj(k: [f64; 3]) -> f64 {
    if k.iter().any(|&x| x <= 0.0) {
        return f64::NAN;
    }
    let n = [k[0].ln(), k[1].ln(), k[2].ln()];
    let m = (n[0] + n[1] + n[2]) / 3.0;
    (2.0 * ((n[0] - m).powi(2) + (n[1] - m).powi(2) + (n[2] - m).powi(2))).sqrt().exp()
}

pub fn shape_t(k: [f64; 3]) -> f64 {
    if k.iter().any(|&x| x <= 0.0) {
        return f64::NAN;
    }
    let (a, b, c) = (k[0].ln(), k[1].ln(), k[2].ln());
    if (a - c).abs() < 1e-15 {
        return 0.0;
    }
    (2.0 * b - a - c) / (a - c)
}

fn solve6(mut a: [[f64; 6]; 6], mut b: [f64; 6]) -> Option<[f64; 6]> {
    for c in 0..6 {
        let p = (c..6).max_by(|&i, &j| {
            a[i][c].abs().partial_cmp(&a[j][c].abs()).unwrap_or(std::cmp::Ordering::Equal)
        })?;
        if a[p][c].abs() < 1e-300 {
            return None;
        }
        a.swap(c, p);
        b.swap(c, p);
        for r in 0..6 {
            if r != c {
                let f = a[r][c] / a[c][c];
                for k in c..6 {
                    a[r][k] -= f * a[c][k];
                }
                b[r] -= f * b[c];
            }
        }
    }
    let mut x = [0.0; 6];
    for i in 0..6 {
        x[i] = b[i] / a[i][i];
    }
    Some(x)
}

pub fn fit_tensor(meas: &[(Vec3, Vec3)]) -> Option<(Mat3, f64)> {
    if meas.len() < 2 {
        return None;
    }
    let mut ata = [[0.0f64; 6]; 6];
    let mut atb = [0.0f64; 6];
    for &(h, m) in meas {
        let rows: [[f64; 6]; 3] = [
            [h[0], 0.0, 0.0, h[1], 0.0, h[2]],
            [0.0, h[1], 0.0, h[0], h[2], 0.0],
            [0.0, 0.0, h[2], 0.0, h[1], h[0]],
        ];
        for (r, row) in rows.iter().enumerate() {
            for i in 0..6 {
                atb[i] += row[i] * m[r];
                for j in 0..6 {
                    ata[i][j] += row[i] * row[j];
                }
            }
        }
    }
    let x = solve6(ata, atb)?;
    let t = [[x[0], x[3], x[5]], [x[3], x[1], x[4]], [x[5], x[4], x[2]]];
    let mut ss = 0.0;
    let mut mm = 0.0;
    for &(h, m) in meas {
        let p = mat_vec(&t, h);
        let d = [p[0] - m[0], p[1] - m[1], p[2] - m[2]];
        ss += norm(d).powi(2);
        mm += norm(m);
    }
    let mean_m = mm / meas.len() as f64;
    let misfit = if mean_m > 0.0 {
        (ss / meas.len() as f64).sqrt() / mean_m
    } else {
        f64::NAN
    };
    Some((t, misfit))
}

pub fn anisotropy_specimens(rows: &[Jr6Row]) -> Vec<String> {
    let mut names: Vec<&str> = vec![];
    for r in rows {
        if !names.contains(&r.name.as_str()) {
            names.push(&r.name);
        }
    }
    names
        .into_iter()
        .filter(|n| {
            let mine: Vec<&Jr6Row> = rows.iter().filter(|r| r.name == *n).collect();
            let mut pos = vec![];
            let mut off = vec![];
            for r in &mine {
                let Some(p) = position_of(&r.step) else {
                    return false;
                };
                if !pos.contains(&p) {
                    pos.push(p);
                }
                if norm(r.vector) > 0.0 {
                    if let Some(h) = position_dir(p) {
                        off.push(vec_angle(r.vector, h));
                    }
                }
            }
            if pos.len() < 6 || off.is_empty() {
                return false;
            }
            off.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            off[off.len() / 2] < 40.0
        })
        .map(|n| n.to_string())
        .collect()
}

pub fn tensors_from_rows(rows: &[Jr6Row]) -> Vec<RemTensor> {
    let mut order: Vec<String> = vec![];
    let mut by_name: HashMap<String, Vec<&Jr6Row>> = HashMap::new();
    for r in rows {
        if !by_name.contains_key(&r.name) {
            order.push(r.name.clone());
        }
        by_name.entry(r.name.clone()).or_default().push(r);
    }

    let mut out = vec![];
    for name in order {
        let Some(mine) = by_name.get(&name) else {
            continue;
        };
        let mut last_idx: HashMap<u32, usize> = HashMap::new();
        let mut parsed: Vec<(usize, u32, &Jr6Row)> = vec![];
        for (i, &r) in mine.iter().enumerate() {
            if let Some(p) = position_of(&r.step) {
                last_idx.insert(p, i);
                parsed.push((i, p, r));
            }
        }
        if last_idx.len() < 6 {
            continue;
        }
        let mut measurements = Vec::with_capacity(parsed.len());
        let mut fit_pairs = Vec::with_capacity(last_idx.len());
        for (i, p, r) in parsed {
            let Some(h) = position_dir(p) else {
                continue;
            };
            let used = last_idx.get(&p) == Some(&i);
            let off_angle = if norm(r.vector) > 0.0 {
                vec_angle(r.vector, h)
            } else {
                0.0
            };
            measurements.push(PosMeasurement {
                label: r.step.clone(),
                position: p,
                vector: r.vector,
                off_angle,
                used,
            });
            if used {
                fit_pairs.push((h, r.vector));
            }
        }
        let Some((tensor, misfit)) = fit_tensor(&fit_pairs) else {
            continue;
        };
        let (k, mut vecs) = eig_sym(&tensor);
        for v in &mut vecs {
            *v = lower(*v);
        }
        let mean = (k[0] + k[1] + k[2]) / 3.0;
        out.push(RemTensor {
            name,
            tensor,
            k,
            vecs,
            mean,
            measurements,
            misfit,
            n_positions: last_idx.len(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_jr6_rows_fixed_and_free() {
        let fixed = "B20       U1      +1.500+0.000+0.000  -3 120  45   0   0   0   0 12  0 12  0 1.2\n";
        let free = "B20 U2 0.0 2.0 0.0 -3 120 45\n";
        let rows = parse_jr6_rows(&format!("{fixed}{free}")).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "B20");
        assert_eq!(rows[0].step, "U1");
        assert!((rows[0].vector[0] - 1.5e-3).abs() < 1e-9);
        assert!((rows[0].az - 120.0).abs() < 1e-6);
        assert!((rows[0].dip - 45.0).abs() < 1e-6);
        assert_eq!(rows[0].params, Some([12, 0, 12, 0]));
        assert!((rows[0].prec - 1.2).abs() < 1e-6);
        assert_eq!(rows[1].step, "U2");
        assert!((rows[1].vector[1] - 2.0e-3).abs() < 1e-9);
    }

    #[test]
    fn tensors_from_rows_fits_known_anisotropic_tensor() {
        let k_true = [[3.0, 0.2, 0.0], [0.2, 2.0, 0.0], [0.0, 0.0, 1.0]];
        let mut rows = vec![];
        for pos in 1..=15u32 {
            let h = position_dir(pos).unwrap();
            let m = crate::tensor::mat_vec(&k_true, h);
            rows.push(Jr6Row {
                name: "DEMO1".to_string(),
                step: format!("U{pos}"),
                vector: m,
                az: 0.0,
                dip: 0.0,
                bed: (0.0, 0.0),
                fold: (0.0, 0.0),
                params: None,
                prec: 0.0,
            });
        }
        assert_eq!(anisotropy_specimens(&rows), vec!["DEMO1".to_string()]);
        let ts = tensors_from_rows(&rows);
        assert_eq!(ts.len(), 1);
        let t = &ts[0];
        assert!(t.misfit < 1e-9, "misfit={}", t.misfit);
        assert!((t.k[0] - 3.0385).abs() < 1e-3);
        assert!((t.k[2] - 1.0).abs() < 1e-6);
        assert!(t.pj() > 1.0);
        assert!(t.t().abs() <= 1.0);
    }

    #[test]
    fn tensors_from_rows_last_repeat_wins() {
        let k_true = [[2.0, 0.0, 0.0], [0.0, 1.5, 0.0], [0.0, 0.0, 1.0]];
        let mut rows = vec![];
        rows.push(Jr6Row {
            name: "REP".to_string(),
            step: "U1".to_string(),
            vector: [99.0, -50.0, 10.0],
            az: 0.0,
            dip: 0.0,
            bed: (0.0, 0.0),
            fold: (0.0, 0.0),
            params: None,
            prec: 0.0,
        });
        for pos in 1..=6u32 {
            let h = position_dir(pos).unwrap();
            rows.push(Jr6Row {
                name: "REP".to_string(),
                step: format!("U{pos}"),
                vector: crate::tensor::mat_vec(&k_true, h),
                az: 0.0,
                dip: 0.0,
                bed: (0.0, 0.0),
                fold: (0.0, 0.0),
                params: None,
                prec: 0.0,
            });
        }
        let ts = tensors_from_rows(&rows);
        assert_eq!(ts.len(), 1);
        assert_eq!(ts[0].measurements.len(), 7);
        assert!(!ts[0].measurements[0].used);
        assert!(ts[0].measurements[1].used);
        assert!(ts[0].misfit < 1e-9);
    }

    #[test]
    fn anisotropy_specimens_rejects_demag_runs() {
        let rows: Vec<Jr6Row> = (1..=10)
            .map(|k| Jr6Row {
                name: "AF1".to_string(),
                step: format!("A{k}"),
                vector: [0.0, 0.0, -1.0],
                az: 0.0,
                dip: 0.0,
                bed: (0.0, 0.0),
                fold: (0.0, 0.0),
                params: None,
                prec: 0.0,
            })
            .collect();
        assert!(anisotropy_specimens(&rows).is_empty());
    }

    fn dummy_spec(name: &str) -> Specimen {
        let ph = crate::ams::Phase {
            km: 1e-4,
            sd: [0.0; 3],
            tensor: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            ftest: [0.0; 3],
            conf: [0.0; 3],
        };
        Specimen {
            name: name.to_string(),
            field_am: 300.0,
            freq_hz: 976.0,
            instrument: "KLY5".to_string(),
            volume_cm3: 10.0,
            orient: None,
            georot: None,
            inphase: ph.clone(),
            outphase: ph,
        }
    }

    #[test]
    fn match_spec_index_handles_core_prefix_and_punctuation() {
        let specs = vec![dummy_spec("B2"), dummy_spec("B20"), dummy_spec("012_C4")];
        assert_eq!(match_spec_index("012_B20?", &specs), Some(1));
        assert_eq!(match_spec_index("B20", &specs), Some(1));
        assert_eq!(match_spec_index("C4", &specs), Some(2));
        assert_eq!(match_spec_index("B2", &specs), Some(0));
        assert_eq!(match_spec_index("A23", &specs), None);
    }

    #[test]
    fn discover_jr6_files_finds_core_folder_and_prefers_use() {
        let dir = tempfile::tempdir().unwrap();
        let ams_dir = dir.path().join("core_samples_AMS").join("012_AMS");
        let arm_dir = dir.path().join("core_samples_ARM").join("012_AIRM");
        let raw_dir = arm_dir.join("012_AIRM_raw");
        std::fs::create_dir_all(&ams_dir).unwrap();
        std::fs::create_dir_all(&raw_dir).unwrap();
        let ams_file = ams_dir.join("ER26PB012_use.ams");
        std::fs::write(&ams_file, b"").unwrap();
        let raw_jr6 = raw_dir.join("ER26PB012_AIRM.jr6");
        let use_jr6 = arm_dir.join("ER26PB012_AIRM_use.jr6");
        std::fs::write(&raw_jr6, "raw").unwrap();
        std::fs::write(&use_jr6, "use").unwrap();

        let found = discover_jr6_files(&ams_file);
        assert!(found.contains(&use_jr6), "found={found:?}");
        assert!(!found.contains(&raw_jr6), "should skip _raw when _use is present: {found:?}");
        assert_eq!(found[0], use_jr6);
    }

    #[test]
    fn load_airm_from_files_skips_demag_and_loads_aniso() {
        let dir = tempfile::tempdir().unwrap();
        let airm_path = dir.path().join("demo_airm.jr6");
        let demag_path = dir.path().join("demo_demag.jr6");
        let mut airm_txt = String::new();
        for pos in 1..=6u32 {
            let h = position_dir(pos).unwrap();
            let v = [h[0] * 2.0, h[1] * 1.5, h[2] * 1.0];
            airm_txt.push_str(&format!("B20 U{pos} {:.4} {:.4} {:.4} 0 120 45\n", v[0], v[1], v[2]));
        }
        let mut demag_txt = String::new();
        for k in 1..=8 {
            demag_txt.push_str(&format!("AF1 A{k} 0.0 0.0 -1.0 0 0 0\n"));
        }
        std::fs::write(&airm_path, airm_txt).unwrap();
        std::fs::write(&demag_path, demag_txt).unwrap();

        let loaded = load_airm_from_files(&[demag_path, airm_path.clone()]).unwrap();
        assert_eq!(loaded.files, vec![airm_path]);
        assert_eq!(loaded.tensors.len(), 1);
        assert_eq!(loaded.labels, vec!["B20".to_string()]);
        assert!((loaded.row_orient[0].az - 120.0).abs() < 1e-6);
    }

    #[test]
    fn tensor_di_rotates_consistently_with_ams_end() {
        let k_true = [[3.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 1.0]];
        let rot_ned = [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]; // arbitrary test? Wait: keep orthonormal!
        let _ = rot_ned;
        let rows: Vec<Jr6Row> = (1..=6u32)
            .map(|pos| {
                let h = position_dir(pos).unwrap();
                // Rotate K1 toward (dec=25, inc=15) in NED: wait, simple axial tensor has K1 along [1, 0, 0] = North (dec=0, inc=0)
                Jr6Row {
                    name: "AX".to_string(),
                    step: format!("U{pos}"),
                    vector: crate::tensor::mat_vec(&k_true, h),
                    az: 0.0,
                    dip: 0.0,
                    bed: (0.0, 0.0),
                    fold: (0.0, 0.0),
                    params: None,
                    prec: 0.0,
                }
            })
            .collect();
        let t = &tensors_from_rows(&rows)[0];
        let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let di = tensor_di(t, &id);
        assert!(di[0].0.abs() < 1e-6 || (di[0].0 - 360.0).abs() < 1e-6, "K1 dec={}", di[0].0);
        assert!(di[0].1.abs() < 1e-6, "K1 inc={}", di[0].1);
        assert!((di[1].0 - 90.0).abs() < 1e-6 || (di[1].0 - 270.0).abs() < 1e-6, "K2 dec={}", di[1].0);
        assert!((di[2].1 - 90.0).abs() < 1e-6, "K3 inc={}", di[2].1);
    }

    #[test]
    fn jr6_rotation_and_meas_di_rotate_cleanly() {
        let o = Jr6Orient { az: 90.0, dip: 0.0, bed: (0.0, 0.0), fold: (0.0, 0.0), params: None };
        let fb = Orientation::default();
        let r_spec = jr6_rotation(&o, CoordSys::Specimen, &fb);
        let r_geo = jr6_rotation(&o, CoordSys::Geographic, &fb);
        assert!((r_spec[0][0] - 1.0).abs() < 1e-9);

        let k_true = [[3.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 1.0]];
        let rows: Vec<Jr6Row> = (1..=6u32)
            .map(|pos| {
                let h = position_dir(pos).unwrap();
                Jr6Row {
                    name: "R1".to_string(),
                    step: format!("U{pos}"),
                    vector: crate::tensor::mat_vec(&k_true, h),
                    az: 90.0,
                    dip: 0.0,
                    bed: (0.0, 0.0),
                    fold: (0.0, 0.0),
                    params: None,
                    prec: 0.0,
                }
            })
            .collect();
        let t = &tensors_from_rows(&rows)[0];
        let di_geo = tensor_di(t, &r_geo);
        assert!((di_geo[0].0 - 90.0).abs() < 1e-6 || (di_geo[0].0 - 270.0).abs() < 1e-6, "rotated dec={}", di_geo[0].0);
        let m_di = meas_di(t, &r_spec);
        assert_eq!(m_di.len(), 6);
    }

    #[test]
    fn core_of_extracts_prefix() {
        assert_eq!(core_of("ER26PB002_AIRM_use"), "ER26PB002");
        assert_eq!(core_of("ER26PB012-AARM"), "ER26PB012");
        assert_eq!(core_of("SAMPLE1.ams"), "SAMPLE1");
        assert_eq!(core_of("AB01 02"), "AB01");
    }

    #[test]
    fn a_mode_tensor_drops_axial_positions() {
        let k_true = [[3.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 1.0]];
        let rows: Vec<Jr6Row> = (1..=18u32)
            .map(|pos| {
                let h = position_dir(pos).unwrap();
                let mut v = crate::tensor::mat_vec(&k_true, h);
                if pos <= 6 {
                    // Add a huge residual only on axial steps U1..U6.
                    v[0] += 5.0;
                }
                Jr6Row {
                    name: "C1".to_string(),
                    step: format!("U{pos}"),
                    vector: v,
                    az: 0.0,
                    dip: 0.0,
                    bed: (0.0, 0.0),
                    fold: (0.0, 0.0),
                    params: None,
                    prec: 0.0,
                }
            })
            .collect();
        let full = &tensors_from_rows(&rows)[0];
        assert!(full.has_axial_positions());
        assert!(full.has_a_mode());
        let am = full.a_mode_tensor().expect("a_mode_tensor");
        assert_eq!(am.n_positions, 12);
        assert!(am.misfit < 1e-9, "A-mode should cancel axial-only residual, misfit={}", am.misfit);
        assert!((am.k[0] - 3.0).abs() < 1e-6);
        assert!((am.k[2] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn rem_tensor_params_and_mean_principal_axes_match_conventions() {
        let k_true = [[3.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 1.0]];
        let rows: Vec<Jr6Row> = (1..=6u32)
            .map(|pos| {
                let h = position_dir(pos).unwrap();
                Jr6Row {
                    name: "P1".to_string(),
                    step: format!("U{pos}"),
                    vector: crate::tensor::mat_vec(&k_true, h),
                    az: 0.0,
                    dip: 0.0,
                    bed: (0.0, 0.0),
                    fold: (0.0, 0.0),
                    params: None,
                    prec: 0.0,
                }
            })
            .collect();
        let t = &tensors_from_rows(&rows)[0];
        let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let (vals, di) = rem_tensor_params(t, &id);
        assert!(vals[0].is_nan(), "Kmean must be NaN for JR-6 remanence");
        assert!(vals[28..31].iter().all(|v| v.is_nan()), "K1..K3_unnorm* must be NaN for JR-6 remanence");
        assert!((vals[1] - 1.5).abs() < 1e-6); // L = K1/K2
        assert!((vals[2] - 2.0).abs() < 1e-6); // F = K2/K3
        assert!((vals[3] - 3.0).abs() < 1e-6); // P = K1/K3
        assert!(vals[4] > 1.0 && vals[4].is_finite()); // Pj
        assert!((vals[12] - di[0].0).abs() < 1e-9);
        assert!(vals[18].is_nan()); // FTest undefined for remanence

        // Mean principal axes preserves K1 >= K2 >= K3 even for negative eigenvalues.
        let neg = [[-1.0, 0.0, 0.0], [0.0, -2.0, 0.0], [0.0, 0.0, -3.0]];
        let v = mean_principal_axes(&[neg]).expect("mean axes");
        assert!(dot(v[0], [1.0, 0.0, 0.0]).abs() > 0.999);
        assert!(dot(v[1], [0.0, 1.0, 0.0]).abs() > 0.999);
        assert!(dot(v[2], [0.0, 0.0, 1.0]).abs() > 0.999);
        let t_end = ned_tensor_to_end(&k_true);
        assert!((t_end[1][1] - 3.0).abs() < 1e-9);
        assert!((t_end[0][0] - 2.0).abs() < 1e-9);
    }
}
