//! Specimen-level analyses: the line-find principal component analysis (Kirschvink 1980) and great circles
//! (remagnetization circles, Halls 1976), plus the Fisher mean of selected steps.

use crate::dir::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineFit {
    /// Unit direction of the component, pointing from the higher steps back to the lower ones (the direction of
    /// the magnetization that was removed). `reverse()` gives the opposite.
    pub dir: V3,
    pub mad: f64,
    /// Length of the fitted segment: the spread of the points along the line (the component's intensity).
    pub intensity: f64,
    /// Centre of mass used (the mean, the origin or the last point).
    pub centre: V3,
    pub n: usize,
}

impl LineFit {
    pub fn reverse(&self) -> LineFit {
        LineFit { dir: scale(self.dir, -1.0), ..*self }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Anchor {
    /// Free line through the centre of mass of the points.
    Free,
    /// "Include ORIGIN": the origin is added to the points as one more point.
    IncludeOrigin,
    /// "Anchor to last point": the line passes through the last selected point.
    LastPoint,
    /// Both boxes ticked: the line passes through the origin.
    Origin,
}

impl Anchor {
    pub fn from_boxes(include_origin: bool, anchor_last: bool) -> Anchor {
        match (include_origin, anchor_last) {
            (false, false) => Anchor::Free,
            (true, false) => Anchor::IncludeOrigin,
            (false, true) => Anchor::LastPoint,
            (true, true) => Anchor::Origin,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Anchor::Free => "",
            Anchor::IncludeOrigin => "Origin",
            Anchor::LastPoint => "Anchored",
            Anchor::Origin => "Origin",
        }
    }
}

fn scatter(points: &[V3], c: V3) -> M3 {
    let mut t = [[0.0; 3]; 3];
    for p in points {
        let d = sub(*p, c);
        for i in 0..3 {
            for j in 0..3 {
                t[i][j] += d[i] * d[j];
            }
        }
    }
    t
}

/// Best-fit line through `points` (vectors in the order of demagnetization; at least two).
pub fn line_fit(points: &[V3], anchor: Anchor) -> Option<LineFit> {
    if points.len() < 2 && !matches!(anchor, Anchor::Origin | Anchor::IncludeOrigin) || points.is_empty() {
        return None;
    }
    let mut pts: Vec<V3> = points.to_vec();
    if anchor == Anchor::IncludeOrigin {
        pts.push([0.0; 3]);
    }
    let centre = match anchor {
        Anchor::Free | Anchor::IncludeOrigin => {
            let mut c = [0.0; 3];
            for p in &pts {
                c = add(c, *p);
            }
            scale(c, 1.0 / pts.len() as f64)
        }
        Anchor::LastPoint => *points.last().unwrap(),
        Anchor::Origin => [0.0; 3],
    };
    let t = scatter(&pts, centre);
    let (w, v) = eigen_sym(&t);
    if w[0] <= 0.0 {
        return None;
    }
    let mut d = v[0];
    // orientation: from the last point towards the first (the removed magnetization)
    let span = sub(points[0], *points.last().unwrap());
    let reference = if norm(span) > 0.0 { span } else { points[0] };
    if dot(d, reference) < 0.0 {
        d = scale(d, -1.0);
    }
    let mad = ((w[1].max(0.0) + w[2].max(0.0)) / w[0]).sqrt().atan().to_degrees();
    let proj: Vec<f64> = pts.iter().map(|p| dot(sub(*p, centre), d)).collect();
    let lo = proj.iter().cloned().fold(f64::INFINITY, f64::min);
    let hi = proj.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    Some(LineFit { dir: d, mad, intensity: hi - lo, centre, n: points.len() })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaneFit {
    /// Pole to the great circle (lower hemisphere).
    pub pole: V3,
    pub mad: f64,
    pub n: usize,
}

/// Best-fit great circle through the directions of `points`. By default the points are weighted by their
/// intensity (`normalized = false`); with `normalized` every point has the same weight. The plane passes through
/// the origin.
pub fn plane_fit(points: &[V3], normalized: bool) -> Option<PlaneFit> {
    if points.len() < 2 {
        return None;
    }
    let pts: Vec<V3> = points.iter().map(|p| if normalized { unit(*p) } else { *p }).collect();
    let t = scatter(&pts, [0.0; 3]);
    let (w, v) = eigen_sym(&t);
    if w[1] <= 0.0 {
        return None;
    }
    let mad = (w[2].max(0.0) / w[1] + w[2].max(0.0) / w[0]).sqrt().atan().to_degrees();
    Some(PlaneFit { pole: lower(v[2]), mad, n: points.len() })
}

/// Points of a great circle with pole `pole`, `n` steps around.
pub fn great_circle_points(pole: V3, n: usize) -> Vec<V3> {
    let p = unit(pole);
    let a = if p[2].abs() < 0.9 { unit(cross(p, [0.0, 0.0, 1.0])) } else { unit(cross(p, [1.0, 0.0, 0.0])) };
    let b = cross(p, a);
    (0..=n)
        .map(|k| {
            let t = k as f64 / n as f64 * std::f64::consts::TAU;
            add(scale(a, t.cos()), scale(b, t.sin()))
        })
        .collect()
}

/// Small circle of angular radius `r` degrees around `c`.
pub fn small_circle_points(c: V3, r: f64, n: usize) -> Vec<V3> {
    let p = unit(c);
    let a = if p[2].abs() < 0.9 { unit(cross(p, [0.0, 0.0, 1.0])) } else { unit(cross(p, [1.0, 0.0, 0.0])) };
    let b = cross(p, a);
    let (s, co) = r.to_radians().sin_cos();
    (0..=n)
        .map(|k| {
            let t = k as f64 / n as f64 * std::f64::consts::TAU;
            add(scale(p, co), add(scale(a, s * t.cos()), scale(b, s * t.sin())))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remasoft_example_component() {
        // JR109/2A of Remasoft's examples, steps 120..440 (spec coordinates); the example file holds the
        // component written by Remasoft: Dsp 184.0, Isp -21.3, MAD 2.1
        let raw = [
            [-3.08, -0.23, -1.29, 1.0],
            [-3.06, -0.24, -1.23, 1.0],
            [-3.12, -0.25, -1.24, 1.0],
            [-2.8, -0.22, -1.14, 1.0],
            [-2.57, -0.2, -1.04, 1.0],
            [-2.37, -0.17, -0.96, 1.0],
            [-2.18, -0.18, -0.86, 1.0],
            [-16.19, -1.29, -6.91, 0.0],
            [-15.51, -1.44, -6.57, 0.0],
        ];
        let pts: Vec<V3> = raw.iter().map(|r| scale([r[0], r[1], r[2]], 10f64.powf(r[3]))).collect();
        let f = line_fit(&pts, Anchor::Free).unwrap();
        let (d, i) = to_di(f.dir);
        assert!((d - 184.0).abs() < 0.05 && (i + 21.3).abs() < 0.05, "{d} {i}");
        assert!((f.mad - 2.05).abs() < 0.06, "{}", f.mad);
    }

    #[test]
    fn plane_through_two_axes() {
        let pts = vec![[1.0, 0.0, 0.0], [0.7, 0.7, 0.0], [0.0, 1.0, 0.0]];
        let p = plane_fit(&pts, true).unwrap();
        assert!(angle(p.pole, [0.0, 0.0, 1.0]) < 1e-9);
        assert!(p.mad < 1e-6);
    }
}
