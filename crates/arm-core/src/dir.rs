//! Directions and rotations.
//!
//! Axes everywhere are north-east-down (x = north or the specimen's fiducial X, y = east or Y, z = down), the
//! convention of the JR6 files and of Remasoft: declination is measured from +x towards +y, inclination is
//! positive downwards.

pub type V3 = [f64; 3];
pub type M3 = [[f64; 3]; 3];

pub const I3: M3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}

pub fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn unit(a: V3) -> V3 {
    let n = norm(a);
    if n > 0.0 {
        scale(a, 1.0 / n)
    } else {
        [0.0, 0.0, 0.0]
    }
}

/// Unit vector of a declination / inclination pair (degrees).
pub fn from_di(dec: f64, inc: f64) -> V3 {
    let (d, i) = (dec.to_radians(), inc.to_radians());
    [i.cos() * d.cos(), i.cos() * d.sin(), i.sin()]
}

/// Declination 0..360 and inclination -90..90 of a vector (degrees). A zero vector gives (0, 0).
pub fn to_di(v: V3) -> (f64, f64) {
    let n = norm(v);
    if n == 0.0 {
        return (0.0, 0.0);
    }
    let mut d = v[1].atan2(v[0]).to_degrees();
    if d < 0.0 {
        d += 360.0;
    }
    if d >= 360.0 {
        d -= 360.0;
    }
    let i = (v[2] / n).clamp(-1.0, 1.0).asin().to_degrees();
    (d, i)
}

/// Angle between two vectors in degrees (0..180).
pub fn angle(a: V3, b: V3) -> f64 {
    let na = norm(a) * norm(b);
    if na == 0.0 {
        return 0.0;
    }
    (dot(a, b) / na).clamp(-1.0, 1.0).acos().to_degrees()
}

pub fn mat_vec(m: &M3, v: V3) -> V3 {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}

pub fn mat_mul(a: &M3, b: &M3) -> M3 {
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
        }
    }
    r
}

pub fn transpose(a: &M3) -> M3 {
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = a[j][i];
        }
    }
    r
}

/// Rotation about the vertical (z, down) axis that adds `deg` to the declination.
pub fn rz(deg: f64) -> M3 {
    let (s, c) = deg.to_radians().sin_cos();
    [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]]
}

/// Rotation about the y axis that tilts +x downwards (towards +z) by `deg`.
pub fn ry(deg: f64) -> M3 {
    let (s, c) = deg.to_radians().sin_cos();
    [[c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c]]
}

/// Rotation by `deg` about the unit axis `a` (right hand rule).
pub fn rot_axis(a: V3, deg: f64) -> M3 {
    let a = unit(a);
    let (s, c) = deg.to_radians().sin_cos();
    let t = 1.0 - c;
    [
        [c + a[0] * a[0] * t, a[0] * a[1] * t - a[2] * s, a[0] * a[2] * t + a[1] * s],
        [a[1] * a[0] * t + a[2] * s, c + a[1] * a[1] * t, a[1] * a[2] * t - a[0] * s],
        [a[2] * a[0] * t - a[1] * s, a[2] * a[1] * t + a[0] * s, c + a[2] * a[2] * t],
    ]
}

/// Eigen decomposition of a symmetric 3x3 matrix (Jacobi). Returns eigenvalues in descending order and the
/// matching unit eigenvectors.
pub fn eigen_sym(m: &M3) -> ([f64; 3], [V3; 3]) {
    let mut a = *m;
    let mut v = I3;
    for _ in 0..60 {
        let off = a[0][1].abs() + a[0][2].abs() + a[1][2].abs();
        if off < 1e-300 {
            break;
        }
        for (p, q) in [(0usize, 1usize), (0, 2), (1, 2)] {
            if a[p][q].abs() < 1e-300 {
                continue;
            }
            let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
            let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
            let t = if theta == 0.0 { 1.0 } else { t };
            let c = 1.0 / (t * t + 1.0).sqrt();
            let s = t * c;
            for k in 0..3 {
                let akp = a[k][p];
                let akq = a[k][q];
                a[k][p] = c * akp - s * akq;
                a[k][q] = s * akp + c * akq;
            }
            for k in 0..3 {
                let apk = a[p][k];
                let aqk = a[q][k];
                a[p][k] = c * apk - s * aqk;
                a[q][k] = s * apk + c * aqk;
            }
            for k in 0..3 {
                let vkp = v[k][p];
                let vkq = v[k][q];
                v[k][p] = c * vkp - s * vkq;
                v[k][q] = s * vkp + c * vkq;
            }
        }
    }
    let mut idx = [0usize, 1, 2];
    idx.sort_by(|&i, &j| a[j][j].partial_cmp(&a[i][i]).unwrap_or(std::cmp::Ordering::Equal));
    let vals = [a[idx[0]][idx[0]], a[idx[1]][idx[1]], a[idx[2]][idx[2]]];
    let vecs = [
        [v[0][idx[0]], v[1][idx[0]], v[2][idx[0]]],
        [v[0][idx[1]], v[1][idx[1]], v[2][idx[1]]],
        [v[0][idx[2]], v[1][idx[2]], v[2][idx[2]]],
    ];
    (vals, vecs)
}

/// The same direction pointing into the lower hemisphere (inclination >= 0).
pub fn lower(v: V3) -> V3 {
    if v[2] < 0.0 {
        scale(v, -1.0)
    } else {
        v
    }
}

/// Normalise a declination to 0..360.
pub fn wrap360(d: f64) -> f64 {
    let r = d % 360.0;
    if r < 0.0 {
        r + 360.0
    } else {
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn di_roundtrip() {
        for (d, i) in [(0.0, 0.0), (45.0, 30.0), (200.0, -60.0), (359.0, 89.0)] {
            let (d2, i2) = to_di(from_di(d, i));
            assert!((d2 - d).abs() < 1e-9 && (i2 - i).abs() < 1e-9);
        }
    }

    #[test]
    fn eigen_diag() {
        let m = [[1.0, 0.2, 0.0], [0.2, 3.0, 0.1], [0.0, 0.1, 2.0]];
        let (w, v) = eigen_sym(&m);
        assert!(w[0] >= w[1] && w[1] >= w[2]);
        for k in 0..3 {
            let mv = mat_vec(&m, v[k]);
            for j in 0..3 {
                assert!((mv[j] - w[k] * v[k][j]).abs() < 1e-10);
            }
        }
    }
}
