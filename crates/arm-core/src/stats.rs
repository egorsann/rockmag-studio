//! Group statistics (Fisher 1953 mean, orientation matrix, virtual geomagnetic pole) and the demagnetization
//! parameters of the Module plots.

use crate::dir::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fisher {
    pub n: usize,
    pub dir: V3,
    pub r: f64,
    pub k: f64,
    pub a95: f64,
    /// The approximation 140 / sqrt(k N).
    pub a95_approx: f64,
    pub resultant: V3,
}

/// Fisher mean of unit vectors. `k` and `a95` are infinite / zero for identical directions and NaN for N < 2.
pub fn fisher(dirs: &[V3]) -> Option<Fisher> {
    if dirs.is_empty() {
        return None;
    }
    let mut s = [0.0; 3];
    for d in dirs {
        s = add(s, unit(*d));
    }
    let n = dirs.len() as f64;
    let r = norm(s);
    if r == 0.0 {
        return None;
    }
    let (k, a95) = if dirs.len() < 2 {
        (f64::NAN, f64::NAN)
    } else if n - r < 1e-12 {
        (f64::INFINITY, 0.0)
    } else {
        let k = (n - 1.0) / (n - r);
        let c = 1.0 - (n - r) / r * ((1.0f64 / 0.05).powf(1.0 / (n - 1.0)) - 1.0);
        let a = if c < -1.0 { 180.0 } else { c.clamp(-1.0, 1.0).acos().to_degrees() };
        (k, a)
    };
    Some(Fisher { n: dirs.len(), dir: unit(s), r, k, a95, a95_approx: 140.0 / (k * n).sqrt(), resultant: s })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrientMatrix {
    /// Eigenvalues (sum 1), descending.
    pub e: [f64; 3],
    /// Eigenvectors, lower hemisphere.
    pub v: [V3; 3],
    pub n: usize,
}

/// Orientation matrix `O = (1/N) sum l l^T` of unit vectors and its eigen decomposition.
pub fn orientation_matrix(dirs: &[V3]) -> Option<OrientMatrix> {
    if dirs.is_empty() {
        return None;
    }
    let mut t = [[0.0; 3]; 3];
    for d in dirs {
        let u = unit(*d);
        for i in 0..3 {
            for j in 0..3 {
                t[i][j] += u[i] * u[j];
            }
        }
    }
    let n = dirs.len() as f64;
    for row in &mut t {
        for x in row.iter_mut() {
            *x /= n;
        }
    }
    let (e, v) = eigen_sym(&t);
    Some(OrientMatrix { e, v: [lower(v[0]), lower(v[1]), lower(v[2])], n: dirs.len() })
}

/// Intersection of great circles given by their poles: the third eigenvector of the orientation matrix of the
/// poles, with a MAD-like spread `atan(sqrt(E3/E2 + E3/E1))`.
pub fn gc_intersection(poles: &[V3]) -> Option<(V3, f64)> {
    if poles.len() < 2 {
        return None;
    }
    let o = orientation_matrix(poles)?;
    let mad = if o.e[1] > 0.0 { (o.e[2].max(0.0) / o.e[1] + o.e[2].max(0.0) / o.e[0]).sqrt().atan().to_degrees() } else { f64::NAN };
    Some((o.v[2], mad))
}

/// Split into "normal" (within 90 degrees of the first eigenvector) and "reversed".
pub fn is_normal(d: V3, e1: V3) -> bool {
    dot(unit(d), e1) >= 0.0
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vgp {
    pub pole_lat: f64,
    pub pole_lon: f64,
    pub paleolat: f64,
    pub dp: f64,
    pub dm: f64,
}

impl Vgp {
    /// The antipodal pole (the second line Remasoft prints).
    pub fn antipode(&self) -> Vgp {
        Vgp { pole_lat: -self.pole_lat, pole_lon: lon180(self.pole_lon + 180.0), paleolat: -self.paleolat, ..*self }
    }
}

pub fn lon180(l: f64) -> f64 {
    let mut x = (l + 180.0) % 360.0;
    if x < 0.0 {
        x += 360.0;
    }
    x - 180.0
}

/// Virtual geomagnetic pole of the direction (dec, inc) at a site (lat, lon); `a95` gives dp and dm.
pub fn vgp(dec: f64, inc: f64, a95: f64, site_lat: f64, site_lon: f64) -> Vgp {
    let i = inc.to_radians();
    let lm = (i.tan() / 2.0).atan();
    let p = std::f64::consts::FRAC_PI_2 - lm;
    let ls = site_lat.to_radians();
    let d = dec.to_radians();
    let slp = (ls.sin() * p.cos() + ls.cos() * p.sin() * d.cos()).clamp(-1.0, 1.0);
    let lp = slp.asin();
    let beta = if lp.cos().abs() < 1e-12 { 0.0 } else { (p.sin() * d.sin() / lp.cos()).clamp(-1.0, 1.0).asin() };
    let lon = if p.cos() >= ls.sin() * slp { site_lon + beta.to_degrees() } else { site_lon + 180.0 - beta.to_degrees() };
    let dp = a95 * (1.0 + 3.0 * p.cos().powi(2)) / 2.0;
    let dm = a95 * p.sin() / i.cos();
    Vgp { pole_lat: lp.to_degrees(), pole_lon: lon180(lon), paleolat: lm.to_degrees(), dp, dm }
}

/// Angular standard deviation of the individual VGPs about their mean: sqrt(sum delta^2 / (N - 1)).
pub fn asd(poles: &[(f64, f64)]) -> Option<f64> {
    if poles.len() < 2 {
        return None;
    }
    let v: Vec<V3> = poles.iter().map(|&(la, lo)| from_di(lo, -la)).collect();
    let f = fisher(&v)?;
    let s: f64 = v.iter().map(|x| angle(*x, f.dir).powi(2)).sum();
    Some((s / (poles.len() as f64 - 1.0)).sqrt())
}

/// Geographic latitude <-> magnetic inclination of a dipole field: tan I = 2 tan(lat).
pub fn inc_from_lat(lat: f64) -> f64 {
    (2.0 * lat.to_radians().tan()).atan().to_degrees()
}
pub fn lat_from_inc(inc: f64) -> f64 {
    (inc.to_radians().tan() / 2.0).atan().to_degrees()
}

/// The demagnetization parameters printed under the Module plot.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DemagParams {
    pub mo: f64,
    pub mmax: f64,
    pub mmin: f64,
    pub mx: f64,
    pub last_state: String,
    pub m50: Option<f64>,
    pub m10: Option<f64>,
    pub mx0: Option<f64>,
    pub ko: Option<f64>,
    pub kmax: Option<f64>,
}

/// `steps`: (demagnetization value, intensity, x component in the current system, susceptibility) in step order.
pub fn demag_params(steps: &[(f64, f64, f64, Option<f64>)], last_state: &str) -> Option<DemagParams> {
    let first = steps.first()?;
    let mo = first.1;
    let mmax = steps.iter().map(|s| s.1).fold(f64::NEG_INFINITY, f64::max);
    let mmin = steps.iter().map(|s| s.1).fold(f64::INFINITY, f64::min);
    let cross = |level: f64| -> Option<f64> {
        for w in steps.windows(2) {
            let (a, b) = (w[0], w[1]);
            if a.1 >= level && b.1 < level {
                let t = (a.1 - level) / (a.1 - b.1);
                return Some(a.0 + t * (b.0 - a.0));
            }
        }
        None
    };
    let mut mx0 = None;
    for w in steps.windows(2) {
        let (a, b) = (w[0], w[1]);
        if a.2 == 0.0 {
            mx0 = Some(a.0);
            break;
        }
        if (a.2 > 0.0) != (b.2 > 0.0) {
            let t = a.2 / (a.2 - b.2);
            mx0 = Some(a.0 + t * (b.0 - a.0));
            break;
        }
    }
    let ks: Vec<f64> = steps.iter().filter_map(|s| s.3).collect();
    Some(DemagParams {
        mo,
        mmax,
        mmin,
        mx: steps.last()?.1,
        last_state: last_state.to_string(),
        m50: cross(0.5 * mo),
        m10: cross(0.1 * mo),
        mx0,
        ko: first.3,
        kmax: if ks.is_empty() { None } else { Some(ks.iter().cloned().fold(f64::NEG_INFINITY, f64::max)) },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vgp_matches_manual() {
        // Remasoft manual, Group statistics figure: site 50 / 14, Dec 307.2, Inc 63.7, A95 38.9
        // -> Pole Lat 54.9, Pole Lon -62.7, PaleoLat 45.4, dp 49.0, dm 61.8
        // (the figure prints Dec / Inc rounded to 0.1 degree; Inc 63.74 gives PaleoLat 45.4 exactly, so allow 0.1)
        let v = vgp(307.2, 63.7, 38.9, 50.0, 14.0);
        assert!((v.pole_lat - 54.9).abs() < 0.1, "{v:?}");
        assert!((v.pole_lon + 62.7).abs() < 0.1, "{v:?}");
        assert!((v.paleolat - 45.4).abs() < 0.1);
        assert!((v.dp - 49.0).abs() < 0.1);
        assert!((v.dm - 61.8).abs() < 0.3, "{}", v.dm);
        let a = v.antipode();
        assert!((a.pole_lon - 117.3).abs() < 0.1);
    }

    #[test]
    fn fisher_k_from_manual() {
        // N 74, R 11.74 -> k 1.17 (manual figure); test the formula on a constructed set instead
        let d = vec![from_di(10.0, 40.0), from_di(20.0, 45.0), from_di(15.0, 35.0)];
        let f = fisher(&d).unwrap();
        assert!((f.k - 2.0 / (3.0 - f.r)).abs() < 1e-12);
        assert!(f.a95 > 0.0 && f.a95 < 20.0);
    }

    #[test]
    fn half_crossing() {
        let s = vec![(0.0, 10.0, 1.0, None), (10.0, 8.0, 0.5, None), (20.0, 4.0, -0.5, None)];
        let p = demag_params(&s, "20").unwrap();
        assert!((p.m50.unwrap() - 17.5).abs() < 1e-12);
        assert!((p.mx0.unwrap() - 15.0).abs() < 1e-12);
        assert_eq!(p.m10, None);
    }
}
