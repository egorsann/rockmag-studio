//! Anisotropy of remanence (AIRM / AARM) from a JR6 file measured in one of the Rema6 multi-position modes, and a
//! small reader of AGICO `.ams` files so the remanence fabric can be compared with the AMS of the same cubes.
//!
//! Not part of Remasoft: this is an ARM Studio addition.
//!
//! Each step label is a magnetizing direction of Rema6 (REMA6W manual, section 12.5, Figure 13): `U1`..`U18` (User
//! mode, 18 directions, the numbering used here), `A1`..`A12`, `B1`..`B6`, `C1`..`C6`, `D1`..`D3` and `P1`..`P15`
//! (P-mode = the User-mode directions without -X, -Y, -Z). Every fit reports how far each measured remanence lies from
//! its field direction, so a mislabelled position shows up. The last measurement of a direction is used.
//!
//! The tensor is the least-squares solution of `M = K h` over all three components; for antipodal pairs (A-, C- and
//! User mode) this equals Rema6's `(M1 - M2) / 2` compensation of a constant residual remanence.

use crate::dir::*;
use crate::jr6::Jr6Row;

const S: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// Field direction of position `U<n>` (specimen coordinates, unit vector).
pub fn position_dir(n: u32) -> Option<V3> {
    Some(match n {
        1 => [1.0, 0.0, 0.0],
        2 => [-1.0, 0.0, 0.0],
        3 => [0.0, 1.0, 0.0],
        4 => [0.0, -1.0, 0.0],
        5 => [0.0, 0.0, 1.0],
        6 => [0.0, 0.0, -1.0],
        7 => [S, S, 0.0],
        8 => [-S, -S, 0.0],
        9 => [S, -S, 0.0],
        10 => [-S, S, 0.0],
        11 => [0.0, S, S],
        12 => [0.0, -S, -S],
        13 => [0.0, S, -S],
        14 => [0.0, -S, S],
        15 => [S, 0.0, S],
        16 => [-S, 0.0, -S],
        17 => [-S, 0.0, S],
        18 => [S, 0.0, -S],
        _ => return None,
    })
}

/// User-mode number (U1..U18) of a Rema6 direction label in any of its modes (Figure 13 of the REMA6W manual).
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

#[derive(Debug, Clone, PartialEq)]
pub struct PosMeasurement {
    pub label: String,
    pub position: u32,
    pub vector: V3,
    pub prec: f64,
    /// Angle between the measured remanence and the field direction of its position.
    pub off_angle: f64,
    /// Used in the fit (the last measurement of a position is used; earlier repeats are kept for display).
    pub used: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RemTensor {
    pub name: String,
    pub tensor: M3,
    /// Eigenvalues (descending), raw.
    pub k: [f64; 3],
    pub vecs: [V3; 3],
    pub mean: f64,
    pub measurements: Vec<PosMeasurement>,
    /// Root mean square misfit of the used vectors relative to the mean intensity.
    pub misfit: f64,
    pub n_positions: usize,
}

impl RemTensor {
    pub fn k_norm(&self) -> [f64; 3] {
        let m = self.mean;
        [self.k[0] / m, self.k[1] / m, self.k[2] / m]
    }
    pub fn p(&self) -> f64 {
        self.k[0] / self.k[2]
    }
    pub fn l(&self) -> f64 {
        self.k[0] / self.k[1]
    }
    pub fn f(&self) -> f64 {
        self.k[1] / self.k[2]
    }
    pub fn pj(&self) -> f64 {
        pj(self.k)
    }
    pub fn t(&self) -> f64 {
        shape_t(self.k)
    }
    /// True if at least one used measurement is an axial direction (`U1..U6`, e.g. `+X, +Y, +Z` in P-mode).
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
        let (k, v) = eigen_sym(&t);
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

/// Fit `m = K h` (K symmetric) by least squares over the three components of every used measurement.
pub fn fit_tensor(meas: &[(V3, V3)]) -> Option<(M3, f64)> {
    if meas.len() < 2 {
        return None;
    }
    // unknowns: K11 K22 K33 K12 K23 K13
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
        ss += norm(sub(p, m)).powi(2);
        mm += norm(m);
    }
    let mean_m = mm / meas.len() as f64;
    let misfit = if mean_m > 0.0 { (ss / meas.len() as f64).sqrt() / mean_m } else { f64::NAN };
    Some((t, misfit))
}

fn solve6(mut a: [[f64; 6]; 6], mut b: [f64; 6]) -> Option<[f64; 6]> {
    for c in 0..6 {
        let p = (c..6).max_by(|&i, &j| a[i][c].abs().partial_cmp(&a[j][c].abs()).unwrap_or(std::cmp::Ordering::Equal))?;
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

/// Remanence tensors of every specimen in the rows whose steps are positions (`U1`..`U18`). Specimens with fewer
/// than 6 distinct positions are skipped.
pub fn tensors_from_rows(rows: &[Jr6Row]) -> Vec<RemTensor> {
    let mut names: Vec<String> = vec![];
    for r in rows {
        if !names.contains(&r.name) {
            names.push(r.name.clone());
        }
    }
    let mut out = vec![];
    for name in names {
        let mut meas: Vec<PosMeasurement> = rows
            .iter()
            .filter(|r| r.name == name)
            .filter_map(|r| {
                let p = position_of(&r.step)?;
                let h = position_dir(p)?;
                Some(PosMeasurement { label: r.step.clone(), position: p, vector: r.vector, prec: r.prec, off_angle: angle(r.vector, h), used: false })
            })
            .collect();
        // the last measurement of each position is used
        for i in 0..meas.len() {
            let later = meas[i + 1..].iter().any(|m| m.position == meas[i].position);
            meas[i].used = !later;
        }
        let used: Vec<(V3, V3)> = meas.iter().filter(|m| m.used).map(|m| (position_dir(m.position).unwrap(), m.vector)).collect();
        if used.len() < 6 {
            continue;
        }
        let Some((t, misfit)) = fit_tensor(&used) else { continue };
        let (k, v) = eigen_sym(&t);
        out.push(RemTensor {
            name,
            tensor: t,
            k,
            vecs: [lower(v[0]), lower(v[1]), lower(v[2])],
            mean: (k[0] + k[1] + k[2]) / 3.0,
            n_positions: used.len(),
            measurements: meas,
            misfit,
        });
    }
    out
}

/// One specimen of an AGICO `.ams` file: name, and for the in-phase and the out-of-phase part Km and the tensor in
/// specimen coordinates (north-east-down axes as used here: X, Y, Z of the specimen), plus an optional
/// specimen-to-geographic rotation (`georot`) from AMS Studio's `AMSG` block or `_geo_dependancy.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct AmsSpecimen {
    pub name: String,
    pub km: f64,
    pub tensor: M3,
    pub km_out: f64,
    pub tensor_out: M3,
    pub georot: Option<M3>,
}

impl AmsSpecimen {
    /// In-phase principal values (descending) and axes.
    pub fn axes(&self) -> ([f64; 3], [V3; 3]) {
        self.axes_of(false)
    }
    pub fn axes_of(&self, out_phase: bool) -> ([f64; 3], [V3; 3]) {
        let (k, v) = eigen_sym(if out_phase { &self.tensor_out } else { &self.tensor });
        (k, [lower(v[0]), lower(v[1]), lower(v[2])])
    }
    pub fn km_of(&self, out_phase: bool) -> f64 {
        if out_phase {
            self.km_out
        } else {
            self.km
        }
    }
    /// The file holds an out-of-phase tensor for this specimen (instruments without it leave zeros).
    pub fn has_out_phase(&self) -> bool {
        self.tensor_out.iter().flatten().any(|x| *x != 0.0 && x.is_finite())
    }
}

/// Drill-core cube face / arrow orientation to core frame (matching AMS Studio's `core.rs`).
fn cube_to_core(face: &str, arrow: &str) -> Option<M3> {
    let n: V3 = match face {
        "Up-hole facing" => [0.0, 0.0, -1.0],
        "Down-hole facing" => [0.0, 0.0, 1.0],
        "Left side (looking down the hole)" => [-1.0, 0.0, 0.0],
        "Right side (looking down the hole)" => [1.0, 0.0, 0.0],
        "Top (away from the bottom-of-hole line)" => [0.0, -1.0, 0.0],
        "Bottom (towards the bottom-of-hole line)" => [0.0, 1.0, 0.0],
        _ => return None,
    };
    let view = [-n[0], -n[1], -n[2]];
    let up: V3 = if face == "Up-hole facing" || face == "Down-hole facing" { [0.0, -1.0, 0.0] } else { [0.0, 0.0, -1.0] };
    let down = [-up[0], -up[1], -up[2]];
    let right = cross(down, view);
    let x_s = match arrow {
        "Up" => up,
        "Right" => right,
        "Down" => down,
        "Left" => [-right[0], -right[1], -right[2]],
        _ => return None,
    };
    let z_s = view;
    let y_s = cross(z_s, x_s);
    Some([[x_s[0], y_s[0], z_s[0]], [x_s[1], y_s[1], z_s[1]], [x_s[2], y_s[2], z_s[2]]])
}

fn rx_ned(deg: f64) -> M3 {
    let (s, c) = deg.to_radians().sin_cos();
    [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]]
}

/// Specimen-to-geographic rotation in north-east-down axes for a drill core cube (matching AMS Studio's `core.rs`).
pub fn core_rotation_ned(dip_dir: f64, plunge: f64, offset: f64, face: &str, arrow: &str) -> Option<M3> {
    let strike = (dip_dir + 90.0).rem_euclid(360.0);
    let dip = 90.0 - plunge;
    let m = cube_to_core(face, arrow)?;
    let mut r = rz(strike);
    for step in [rx_ned(dip), rz(offset), m] {
        r = mat_mul(&r, &step);
    }
    Some(r)
}

/// Specimen-to-geographic rotation in north-east-down axes for Owens' method (matching AMS Studio's `coords.rs`).
pub fn owens_rotation_ned(fs: f64, fd: f64, ds: f64, dd: f64) -> M3 {
    let ds_r = ds.to_radians();
    let ds_p = (ds_r.sin() * dd.to_radians().cos()).atan2(ds_r.cos()).to_degrees();
    let mut r = rz(fs);
    for step in [rx_ned(fd), rz(-ds), rx_ned(-dd), rz(ds_p)] {
        r = mat_mul(&r, &step);
    }
    r
}

fn read_amsg_block(r: &[u8]) -> Option<M3> {
    const OFF: usize = 616;
    const FACES: [&str; 6] = [
        "Up-hole facing",
        "Down-hole facing",
        "Left side (looking down the hole)",
        "Right side (looking down the hole)",
        "Top (away from the bottom-of-hole line)",
        "Bottom (towards the bottom-of-hole line)",
    ];
    const ARROWS: [&str; 4] = ["Up", "Right", "Down", "Left"];
    if r.len() < OFF + 24 || &r[OFF..OFF + 4] != b"AMSG" || r[OFF + 4] != 1 {
        return None;
    }
    let f = |o: usize| f32::from_le_bytes([r[o], r[o + 1], r[o + 2], r[o + 3]]) as f64;
    let p = [f(OFF + 8), f(OFF + 12), f(OFF + 16), f(OFF + 20)];
    if !p.iter().all(|v| v.is_finite()) {
        return None;
    }
    match r[OFF + 5] {
        1 => core_rotation_ned(p[0], p[1], p[2], FACES.get(r[OFF + 6] as usize)?, ARROWS.get(r[OFF + 7] as usize)?),
        2 => Some(owens_rotation_ned(p[0], p[1], p[2], p[3])),
        _ => None,
    }
}

/// Read an `.ams` file: 640-byte records, name at 0; two 144-byte blocks, in-phase at 180 and out-of-phase at 324,
/// each with Km at +0 and the tensor at +32 as float32 in the order XX, YY, ZZ, XY, YZ, XZ of the specimen axes (the
/// same values AMS Studio reads as Tyy, Txx, Tzz, Txy, Txz, Tyz with its X and Y swapped).
pub fn read_ams(bytes: &[u8]) -> Result<Vec<AmsSpecimen>, String> {
    if bytes.is_empty() || bytes.len() % 640 != 0 {
        return Err(format!("not an .ams file ({} bytes is not a multiple of 640)", bytes.len()));
    }
    let f = |r: &[u8], o: usize| f32::from_le_bytes([r[o], r[o + 1], r[o + 2], r[o + 3]]) as f64;
    let block = |r: &[u8], b: usize| -> (f64, M3) {
        let t = b + 32;
        let (k11, k22, k33, k12, k23, k13) = (f(r, t), f(r, t + 4), f(r, t + 8), f(r, t + 12), f(r, t + 16), f(r, t + 20));
        (f(r, b), [[k11, k12, k13], [k12, k22, k23], [k13, k23, k33]])
    };
    Ok(bytes
        .chunks_exact(640)
        .map(|r| {
            let raw = &r[0..24];
            let end = raw.iter().position(|&c| c == 0).unwrap_or(24);
            let name = String::from_utf8_lossy(&raw[..end]).trim().to_string();
            let (km, tensor) = block(r, 180);
            let (km_out, tensor_out) = block(r, 324);
            AmsSpecimen { name, km, tensor, km_out, tensor_out, georot: read_amsg_block(r) }
        })
        .collect())
}

/// Reads an `.ams` file from disk and attaches any drill-core / Owens `georot` reorientation found in a sibling `_geo`
/// folder (`<dir>_geo/<dir>_geo_dependancy.json` or `<stem>_geo.ams`, matching AMS Studio). Only reads.
pub fn read_ams_file(path: &std::path::Path) -> Result<Vec<AmsSpecimen>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut recs = read_ams(&bytes)?;
    let Some(dir) = path.parent() else { return Ok(recs) };
    let file_name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let stem = path.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let dir_name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let in_geo = dir_name.to_lowercase().ends_with("_geo");
    let geo_dir = if in_geo { dir.to_path_buf() } else { dir.join(format!("{dir_name}_geo")) };

    if !in_geo {
        let partner = geo_dir.join(format!("{stem}_geo.ams"));
        if let Ok(pb) = std::fs::read(&partner) {
            if let Ok(precs) = read_ams(&pb) {
                for (i, r) in recs.iter_mut().enumerate() {
                    if r.georot.is_none() {
                        r.georot = precs.get(i).filter(|p| p.name == r.name).or_else(|| precs.iter().find(|p| p.name == r.name)).and_then(|p| p.georot);
                    }
                }
            }
        }
    }

    let geo_name = geo_dir.file_name().unwrap_or_default().to_string_lossy();
    let mut json_candidates = vec![
        geo_dir.join(format!("{geo_name}_rockmag_dependancy.json")),
        geo_dir.join(format!("{geo_name}_dependancy.json")),
    ];
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() && p.file_name().map_or(false, |n| n.to_string_lossy().ends_with("_dependancy.json")) {
                json_candidates.push(p);
            }
        }
    }
    for jp in json_candidates {
        let Ok(txt) = std::fs::read_to_string(&jp) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) else { continue };
        let Some(files) = v.get("files").and_then(|f| f.as_object()) else { continue };
        let geo_name = format!("{}_geo.ams", stem.strip_suffix("_geo").unwrap_or(&stem));
        let entry = files
            .get(&file_name)
            .or_else(|| files.get(&geo_name))
            .or_else(|| files.values().find(|f| f.get("records").and_then(|r| r.as_array()).map_or(false, |a| a.len() == recs.len())));
        let Some(arr) = entry.and_then(|e| e.get("records")).and_then(|r| r.as_array()) else { continue };
        for (i, item) in arr.iter().enumerate() {
            let Some(obj) = item.as_object() else { continue };
            let (Some(dd), Some(pl), Some(off), Some(face), Some(arrow)) = (
                obj.get("dip_direction").and_then(|x| x.as_f64()),
                obj.get("plunge").and_then(|x| x.as_f64()),
                obj.get("offset").and_then(|x| x.as_f64()),
                obj.get("face").and_then(|x| x.as_str()),
                obj.get("arrow").and_then(|x| x.as_str()),
            ) else {
                continue;
            };
            let Some(rot) = core_rotation_ned(dd, pl, off, face, arrow) else { continue };
            let target = recs.get_mut(i).filter(|r| obj.get("name").and_then(|n| n.as_str()).map_or(true, |n| r.name == n));
            if let Some(r) = target {
                r.georot = Some(rot);
            } else if let Some(n) = obj.get("name").and_then(|n| n.as_str()) {
                for r in recs.iter_mut().filter(|r| r.name == n) {
                    r.georot = Some(rot);
                }
            }
        }
        break;
    }
    Ok(recs)
}

/// The AMS specimen that belongs to a remanence specimen name: same name, or a name that ends with it after a
/// separator (`SITE01_C7` for `C7`), or the other way round.
pub fn match_ams<'a>(name: &str, ams: &'a [AmsSpecimen]) -> Option<&'a AmsSpecimen> {
    // marks at the ends of a name (`B20?` for a doubtful cube, `*`) are not part of it
    let clean = |x: &str| x.trim().trim_matches(|c: char| !c.is_ascii_alphanumeric()).to_uppercase();
    let n = clean(name);
    if n.is_empty() {
        return None;
    }
    let sep = |c: char| !c.is_ascii_alphanumeric();
    ams.iter().find(|a| clean(&a.name) == n).or_else(|| {
        ams.iter().find(|a| {
            let an = clean(&a.name);
            !an.is_empty() && ((an.ends_with(&n) && an[..an.len() - n.len()].ends_with(sep)) || (n.ends_with(&an) && n[..n.len() - an.len()].ends_with(sep)))
        })
    })
}

/// Names of the specimens in `rows` that are remanence anisotropy runs: every line of the specimen carries a Rema6
/// direction label, at least 6 different directions are present, and the remanences follow their field directions
/// (median angle below 40°). The last test keeps AF demagnetization steps out (`A5`, `A10` are also A-mode labels):
/// a demagnetized remanence does not turn with the label.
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
                let Some(p) = position_of(&r.step) else { return false };
                if !pos.contains(&p) {
                    pos.push(p);
                }
                if norm(r.vector) > 0.0 {
                    off.push(angle(r.vector, position_dir(p).unwrap()));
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

/// Result of looking for the AMS file that belongs to a remanence anisotropy file.
#[derive(Debug, Clone, PartialEq)]
pub enum AmsFind {
    /// The file and how it was found (shown to the user).
    Found(std::path::PathBuf, &'static str),
    /// Several files fit equally well: the user has to choose.
    Ambiguous(Vec<std::path::PathBuf>),
    None,
}

/// The core name a file name starts with: the text before the first `_`, `-`, space or `.` (`DC26AB012` of
/// `DC26AB012_AIRM_use.jr6`).
pub fn core_of(stem: &str) -> &str {
    stem.split(|c: char| c == '_' || c == '-' || c == ' ' || c == '.').next().unwrap_or("")
}

fn ams_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut v: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .map(|r| r.flatten().map(|e| e.path()).filter(|p| p.is_file() && p.extension().map_or(false, |e| e.eq_ignore_ascii_case("ams"))).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn is_use(p: &std::path::Path) -> bool {
    p.file_stem().map_or(false, |s| s.to_string_lossy().to_lowercase().ends_with("_use"))
}

/// One of several AMS files of a core: the `_use` file, or the only one.
fn choose(c: Vec<std::path::PathBuf>, how: &'static str) -> AmsFind {
    let uses: Vec<std::path::PathBuf> = c.iter().filter(|p| is_use(p)).cloned().collect();
    match (uses.len(), c.len()) {
        (1, _) => AmsFind::Found(uses[0].clone(), how),
        (0, 1) => AmsFind::Found(c[0].clone(), how),
        (0, 0) => AmsFind::None,
        (0, _) => AmsFind::Ambiguous(c),
        _ => AmsFind::Ambiguous(uses),
    }
}

/// Finds the AMS file of the same core as the remanence anisotropy file `jr6` (only reads):
/// 1. an `.ams` file next to it whose name starts with the same core (all measurement files in one folder);
/// 2. a folder `<core>_AMS` up to five folders above it, or one level below one of those (one folder per core,
///    e.g. `core_samples_AMS/DC26AB012_AMS`);
/// 3. the one `.ams` file next to it whose records carry the most of the given specimen names.
/// Among several files of a core the `_use` file is taken; when that does not decide, the candidates are returned.
pub fn find_ams(jr6: &std::path::Path, names: &[String]) -> AmsFind {
    let Some(dir) = jr6.parent() else { return AmsFind::None };
    let stem = jr6.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let core = core_of(&stem).to_lowercase();
    let starts_with_core = |p: &std::path::Path| {
        let s = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        s.starts_with(&core) && s[core.len()..].chars().next().map_or(true, |c| !c.is_ascii_alphanumeric())
    };
    let here = ams_files(dir);
    if core.len() >= 2 {
        let same: Vec<std::path::PathBuf> = here.iter().filter(|p| starts_with_core(p)).cloned().collect();
        let r = choose(same, "next to the JR6 file, same core name");
        if r != AmsFind::None {
            return r;
        }
        let want = format!("{core}_ams");
        let is_core_dir = |p: &std::path::Path| p.is_dir() && p.file_name().map_or(false, |n| n.to_string_lossy().to_lowercase() == want);
        let subdirs = |d: &std::path::Path| -> Vec<std::path::PathBuf> {
            let mut v: Vec<std::path::PathBuf> = std::fs::read_dir(d).map(|r| r.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default();
            v.sort();
            v
        };
        let mut up = Some(dir);
        for _ in 0..5 {
            let Some(d) = up else { break };
            for sub in subdirs(d) {
                let hit = if is_core_dir(&sub) { Some(sub.clone()) } else { subdirs(&sub).into_iter().find(|s| is_core_dir(s)) };
                if let Some(h) = hit {
                    let r = choose(ams_files(&h), "in the core's AMS folder");
                    if r != AmsFind::None {
                        return r;
                    }
                }
            }
            up = d.parent();
        }
    }
    // by specimen names, among the .ams files next to the JR6 file (at most 300, none above 64 MB)
    let mut best: Vec<(usize, std::path::PathBuf)> = vec![];
    for p in here.iter().take(300) {
        if std::fs::metadata(p).map_or(true, |m| m.len() > 64 << 20) {
            continue;
        }
        let Ok(recs) = std::fs::read(p).map_err(|e| e.to_string()).and_then(|b| read_ams(&b)) else { continue };
        let n = names.iter().filter(|n| match_ams(n, &recs).is_some()).count();
        if n > 0 {
            best.push((n, p.clone()));
        }
    }
    let top = best.iter().map(|b| b.0).max().unwrap_or(0);
    if top == 0 || top * 2 < names.len() {
        return AmsFind::None;
    }
    let tops: Vec<std::path::PathBuf> = best.into_iter().filter(|b| b.0 == top).map(|b| b.1).collect();
    if tops.len() == 1 {
        AmsFind::Found(tops[0].clone(), "next to the JR6 file, by specimen names")
    } else {
        choose(tops, "next to the JR6 file, by specimen names")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cylinder_axis_from_jr6_frontal_plane_dip_direction() {
        use crate::orient::{Orientation, OrientParams};
        let mut text = String::new();
        for (tag, [x, y, z]) in [
            ("C1", [1.2, 0., 0.]), ("C2", [-1.2, 0., 0.]),
            ("C3", [0., 1., 0.]), ("C4", [0., -1., 0.]),
            ("C5", [0., 0., 1.5]), ("C6", [0., 0., -1.5]),
        ] {
            text += &format!("CYL01     {tag:<8}{x:6.2}{y:6.2}{z:6.2}   0  35  25   0   0   0   0  6 90  6  0   0\n");
        }
        let rows = crate::jr6::parse_rows(&text).unwrap();
        assert_eq!(anisotropy_specimens(&rows), vec!["CYL01"]);
        let t = &tensors_from_rows(&rows)[0];
        let r = &rows[0];
        let p = r.params.unwrap();
        assert_eq!(p, [6, 90, 6, 0]);
        let o = Orientation {
            params: OrientParams { p },
            spec: Some((r.az, r.dip)),
            ..Default::default()
        };
        let axis = mat_vec(&o.geo_matrix().unwrap(), t.vecs[0]);
        let expected = from_di(215., 25.);
        assert!((0..3).all(|i| (axis[i] - expected[i]).abs() < 1e-7));
    }

    #[test]
    fn recovers_a_known_tensor() {
        let k: M3 = [[1.2, 0.05, -0.02], [0.05, 1.0, 0.03], [-0.02, 0.03, 0.8]];
        let mut rows = vec![];
        for p in [1u32, 3, 5, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18] {
            let h = position_dir(p).unwrap();
            rows.push(Jr6Row {
                name: "ZZ1".into(),
                step: format!("U{p}"),
                vector: mat_vec(&k, h),
                az: 0.0,
                dip: 0.0,
                bed: (0.0, 0.0),
                fold: (0.0, 0.0),
                params: None,
                prec: 0.0,
            });
        }
        // a wrong first measurement of U5, measured again afterwards
        rows.insert(2, Jr6Row { step: "U5".into(), vector: [5.0, 0.0, 5.0], ..rows[0].clone() });
        let t = &tensors_from_rows(&rows)[0];
        assert_eq!(t.n_positions, 15);
        for i in 0..3 {
            for j in 0..3 {
                assert!((t.tensor[i][j] - k[i][j]).abs() < 1e-12);
            }
        }
        assert!(t.misfit < 1e-12);
        assert!(!t.measurements[2].used && t.measurements[3].used);
    }

    #[test]
    fn a_mode_subset_drops_axial_residual_bias() {
        let k = [[2.0, 0.2, 0.0], [0.2, 1.5, 0.1], [0.0, 0.1, 1.0]];
        let m0 = [0.25, -0.15, 0.30]; // un-demagnetized constant residual offset
        let p_positions = [1u32, 3, 5, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18];
        let rows: Vec<Jr6Row> = p_positions
            .iter()
            .map(|&p| {
                let h = position_dir(p).unwrap();
                Jr6Row {
                    name: "P15".into(),
                    step: format!("U{p}"),
                    vector: add(mat_vec(&k, h), m0),
                    az: 0.0,
                    dip: 0.0,
                    bed: (0.0, 0.0),
                    fold: (0.0, 0.0),
                    params: None,
                    prec: 0.0,
                }
            })
            .collect();
        let p_tensor = &tensors_from_rows(&rows)[0];
        assert_eq!(p_tensor.n_positions, 15);
        assert!(p_tensor.has_axial_positions());
        assert!(p_tensor.has_a_mode());
        // Unpaired +X, +Y, +Z shift the P-mode tensor off the exact k
        assert!((p_tensor.tensor[0][0] - k[0][0]).abs() > 0.01);

        let a_tensor = p_tensor.a_mode_tensor().unwrap();
        assert_eq!(a_tensor.n_positions, 12);
        assert!(!a_tensor.has_axial_positions());
        // Antipodal U7..U18 pairs cancel m0 identically
        for i in 0..3 {
            for j in 0..3 {
                assert!((a_tensor.tensor[i][j] - k[i][j]).abs() < 1e-12);
            }
        }
        assert!(a_tensor.measurements.iter().filter(|m| m.position < 7).all(|m| !m.used));
        assert_eq!(a_tensor.measurements.iter().filter(|m| m.used).count(), 12);
    }

    #[test]
    fn mode_labels() {
        // REMA6W manual, Figure 13
        assert_eq!(position_of("P3"), Some(1));
        assert_eq!(position_of("P1"), Some(10));
        assert_eq!(position_of("P15"), Some(16));
        assert_eq!(position_of("A12"), Some(18));
        assert_eq!(position_of("B4"), Some(13));
        assert_eq!(position_of("C6"), Some(6));
        assert_eq!(position_of("D2"), Some(3));
        assert_eq!(position_of("U19"), None);
        // directions of the manual's table (dec/inc in specimen coordinates)
        for (u, d, i) in [(9u32, 315.0, 0.0), (11, 90.0, 45.0), (12, 270.0, -45.0), (16, 180.0, -45.0), (18, 0.0, -45.0)] {
            assert!(angle(position_dir(u).unwrap(), from_di(d, i)) < 1e-9, "U{u}");
        }
    }

    #[test]
    fn af_steps_are_not_anisotropy() {
        // AF demagnetization of one remanence, steps named like A-mode labels: not an anisotropy run
        let d = from_di(200.0, 30.0);
        let mut rows = vec![];
        for (k, s) in ["A2", "A4", "A6", "A8", "A10", "A12"].iter().enumerate() {
            rows.push(crate::jr6::Jr6Row { name: "X1".into(), step: s.to_string(), vector: scale(d, 1.0 - 0.1 * k as f64), az: 0.0, dip: 0.0, bed: (0.0, 0.0), fold: (0.0, 0.0), params: None, prec: 0.0 });
        }
        assert!(anisotropy_specimens(&rows).is_empty());
        // an anisotropy run of another specimen in the same rows is found; NRM rows keep a specimen out
        for p in [1u32, 3, 5, 7, 9, 11, 13] {
            rows.push(crate::jr6::Jr6Row { name: "Y1".into(), step: format!("U{p}"), vector: scale(position_dir(p).unwrap(), 2.0), az: 0.0, dip: 0.0, bed: (0.0, 0.0), fold: (0.0, 0.0), params: None, prec: 0.0 });
        }
        rows.push(crate::jr6::Jr6Row { name: "Z1".into(), step: "NRM".into(), vector: d, az: 0.0, dip: 0.0, bed: (0.0, 0.0), fold: (0.0, 0.0), params: None, prec: 0.0 });
        assert_eq!(anisotropy_specimens(&rows), vec!["Y1".to_string()]);
        assert_eq!(core_of("DC26AB012_AIRM_use"), "DC26AB012");
        assert_eq!(core_of("SITE7-AIRM"), "SITE7");
    }

    #[test]
    fn marked_names_match() {
        let a = vec![AmsSpecimen { name: "B20?".into(), km: 1.0, tensor: I3, km_out: 0.0, tensor_out: [[0.0; 3]; 3], georot: None }];
        assert!(match_ams("B20", &a).is_some());
        assert!(match_ams("B2", &a).is_none());
    }

    #[test]
    fn names_match() {
        let a = vec![AmsSpecimen { name: "SITE01_C7".into(), km: 1.0, tensor: I3, km_out: 0.0, tensor_out: [[0.0; 3]; 3], georot: None }];
        assert!(match_ams("C7", &a).is_some());
        assert!(match_ams("B2", &a).is_none());
    }

    #[test]
    fn core_rotation_matches_ams_studio_dashboard() {
        let cases = [
            (118.8, 50.9, 356.0, 316.135, 67.0, 185.906759, 69.727154),
            (10.0, 20.0, 0.0, 305.0, 69.0, 36.842454, 22.196259),
            (250.0, -30.0, 45.0, 305.0, 69.0, 158.471077, 48.423302),
            (77.0, 5.0, 320.0, 313.635, 66.7, 76.609213, 18.492908),
            (300.0, 80.0, 334.0, 305.0, 69.0, 306.348314, 59.016868),
        ];
        for (d, i, boh, dd, p, dg, ig) in cases {
            let r = core_rotation_ned(dd, p, boh, "Up-hole facing", "Right").unwrap();
            let (gd, gi) = to_di(lower(mat_vec(&r, from_di(d, i))));
            assert!((gd - dg).abs() < 1e-4 && (gi - ig).abs() < 1e-4, "{d} {i}: {gd} {gi} vs {dg} {ig}");
        }
    }

    #[test]
    fn read_ams_file_loads_geo_dependency_json() {
        let dir = std::env::temp_dir().join(format!("arm-aniso-geo-{}", std::process::id())).join("SITE1_AMS");
        let geo = dir.join("SITE1_AMS_geo");
        std::fs::create_dir_all(&geo).unwrap();
        let mut rec = vec![0u8; 640];
        rec[..3].copy_from_slice(b"B28");
        for (k, v) in [1.0f32, 1.0, 1.0, 0.0, 0.0, 0.0].iter().enumerate() {
            rec[212 + 4 * k..216 + 4 * k].copy_from_slice(&v.to_le_bytes());
        }
        let ams = dir.join("SITE1_use.ams");
        std::fs::write(&ams, &rec).unwrap();
        std::fs::write(
            geo.join("SITE1_AMS_geo_dependancy.json"),
            r#"{"files":{"SITE1_use_geo.ams":{"records":[{"index":0,"name":"B28","dip_direction":305.0,"plunge":69.0,"offset":45.0,"face":"Up-hole facing","arrow":"Right"}]}}}"#,
        )
        .unwrap();
        let specs = read_ams_file(&ams).unwrap();
        assert!(specs[0].georot.is_some());
        std::fs::remove_dir_all(dir.parent().unwrap()).ok();
    }
}
