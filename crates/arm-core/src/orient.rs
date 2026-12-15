//! Specimen orientation: AGICO orientation parameters P1..P4, bedding and fold axis, and the rotations from the
//! specimen system to the geographic (Geo), tilt-corrected (Tilt) and fully corrected (Full) systems.
//!
//! The geographic rule is the one recovered from AGICO Anisoft 6 (same orientation parameters) and it reproduces the
//! geographic directions stored in Remasoft's own example `.rs3` files to their 0.1 degree print precision.

use crate::dir::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Coord {
    Spec,
    Geo,
    Tilt,
    Full,
}

impl Coord {
    pub const ALL: [Coord; 4] = [Coord::Spec, Coord::Geo, Coord::Tilt, Coord::Full];
    pub fn label(self) -> &'static str {
        match self {
            Coord::Spec => "Spec",
            Coord::Geo => "Geo",
            Coord::Tilt => "Tilt",
            Coord::Full => "Full",
        }
    }
    /// The heading Remasoft writes in the corner of its plots.
    pub fn plot_title(self) -> &'static str {
        match self {
            Coord::Spec => "SPEC",
            Coord::Geo => "GEO",
            Coord::Tilt => "TILT CORR",
            Coord::Full => "FULL CORR",
        }
    }
    pub fn long(self) -> &'static str {
        match self {
            Coord::Spec => "Specimen coordinate system",
            Coord::Geo => "In-situ coordinate system",
            Coord::Tilt => "Tilt-correction coordinate system",
            Coord::Full => "Tilt-correction coordinate system (including fold axis)",
        }
    }
    pub fn index(self) -> usize {
        self as usize
    }
}

/// AGICO orientation parameters.
///
/// * P1: clock value of the arrow drawn on the frontal side of the specimen (its X axis): 3, 6, 9, 12.
/// * P2: 0 = the dip of the frontal side is measured, 90 = the plunge of the cylinder axis is measured.
/// * P3: clock value of the direction measured in the field: 3, 6, 9, 12.
/// * P4: 0 = planes are given as dip direction and dip, 90 = as strike (right-hand rule) and dip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrientParams {
    pub p: [i32; 4],
}

impl Default for OrientParams {
    fn default() -> Self {
        OrientParams { p: [6, 0, 6, 0] }
    }
}

pub const P1_HELP: &str = "Clock value of orientation of the arrow drawn on the frontal side of specimen (X axis of the specimen)";
pub const P2_HELP: &str = "0 - Dip of the frontal side is measured; 90 - Plunge of the cylinder axis is measured";
pub const P3_HELP: &str = "Clock value of the direction which is measured in the field (depending on the construction of the orientation device and compass, P3 may, or may not, be the same as P1)";
pub const P4_HELP: &str = "0 - Dip direction and Dip; 90 - Strike (right-hand rule) and Dip";

/// Everything needed to rotate a specimen's vectors. `None` means the value is not known (an empty field), which
/// makes the coordinate systems that need it unavailable.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Orientation {
    pub params: OrientParams,
    /// Specimen azimuth and plunge (or dip, see P2), degrees.
    pub spec: Option<(f64, f64)>,
    /// Bedding: dip direction (P4 = 0) or strike (P4 = 90), and dip.
    pub bedding: Option<(f64, f64)>,
    /// Fold axis: trend and plunge.
    pub fold: Option<(f64, f64)>,
}

impl Orientation {
    pub fn available(&self, c: Coord) -> bool {
        match c {
            Coord::Spec => true,
            Coord::Geo => self.spec.is_some(),
            Coord::Tilt => self.spec.is_some() && self.bedding.is_some(),
            Coord::Full => self.spec.is_some() && self.bedding.is_some() && self.fold.is_some(),
        }
    }

    /// Rotation specimen -> geographic.
    /// `R = Rz((6 - P3) 30) Rz(azimuth) Ry(g) Rz((P1 - 6) 30)`, `g = plunge` for P2 = 0 and `90 - plunge` for P2 = 90.
    pub fn geo_matrix(&self) -> Option<M3> {
        let (az, pl) = self.spec?;
        let p = self.params.p;
        let g = if p[1] == 90 { 90.0 - pl } else { pl };
        let m = mat_mul(&rz((6 - p[2]) as f64 * 30.0), &rz(az));
        let m = mat_mul(&m, &ry(g));
        Some(mat_mul(&m, &rz((p[0] - 6) as f64 * 30.0)))
    }

    /// Dip direction of the bedding (converts a strike when P4 = 90).
    pub fn bedding_dipdir(&self) -> Option<(f64, f64)> {
        let (a, d) = self.bedding?;
        Some(if self.params.p[3] == 90 { (wrap360(a + 90.0), d) } else { (a, d) })
    }

    /// Rotation geographic -> tilt corrected: the bedding is rotated about its strike until it is horizontal.
    pub fn tilt_from_geo(&self) -> Option<M3> {
        let (dd, dip) = self.bedding_dipdir()?;
        Some(untilt(dd, dip))
    }

    /// Rotation geographic -> fully corrected: first the fold axis is rotated to the horizontal (about the
    /// horizontal axis normal to its trend), then the bedding, as moved by that first rotation, is restored to the
    /// horizontal about its strike.
    pub fn full_from_geo(&self) -> Option<M3> {
        let (dd, dip) = self.bedding_dipdir()?;
        let (ft, fp) = self.fold?;
        // plunge correction: rotation about the horizontal axis at ft + 90 bringing the fold axis up to horizontal
        let axis = from_di(ft + 90.0, 0.0);
        let r1 = rot_axis(axis, fp);
        // bedding pole after the plunge correction
        let pole = mat_vec(&r1, pole_of(dd, dip));
        let (pd, pi) = to_di(lower(pole));
        let (dd2, dip2) = (wrap360(pd + 180.0), 90.0 - pi);
        Some(mat_mul(&untilt(dd2, dip2), &r1))
    }

    /// Full rotation from the specimen system into `c`, if it is available.
    pub fn matrix(&self, c: Coord) -> Option<M3> {
        match c {
            Coord::Spec => Some(I3),
            Coord::Geo => self.geo_matrix(),
            Coord::Tilt => Some(mat_mul(&self.tilt_from_geo()?, &self.geo_matrix()?)),
            Coord::Full => Some(mat_mul(&self.full_from_geo()?, &self.geo_matrix()?)),
        }
    }
}

/// Downward pole of a plane given by dip direction and dip.
pub fn pole_of(dipdir: f64, dip: f64) -> V3 {
    from_di(dipdir + 180.0, 90.0 - dip)
}

/// Rotation about the strike that brings a plane (dip direction, dip) to the horizontal.
pub fn untilt(dipdir: f64, dip: f64) -> M3 {
    // strike direction with the plane dipping to its right; rotating by -dip about it lifts the dip direction up
    let strike = from_di(dipdir - 90.0, 0.0);
    rot_axis(strike, -dip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untilt_makes_bedding_horizontal() {
        for (dd, dip) in [(30.0, 40.0), (200.0, 75.0), (359.0, 10.0)] {
            let m = untilt(dd, dip);
            let p = mat_vec(&m, pole_of(dd, dip));
            assert!((p[2] - 1.0).abs() < 1e-12, "{p:?}");
            // a vector along the strike does not move
            let s = from_di(dd + 90.0, 0.0);
            assert!(angle(mat_vec(&m, s), s) < 1e-9);
            // the dip line goes to horizontal at the dip direction
            let d = to_di(mat_vec(&m, from_di(dd, dip)));
            assert!((d.1).abs() < 1e-9 && (d.0 - dd).abs() < 1e-9);
        }
    }

    #[test]
    fn geo_matches_remasoft_example() {
        // JR109/2A of Remasoft's examples: P = 6 0 6 0, azimuth 180, plunge 50; NRM Dsp 184.9 Isp -21.6 -> Dge 14.1 Ige -71.1
        let o = Orientation { params: OrientParams { p: [6, 0, 6, 0] }, spec: Some((180.0, 50.0)), bedding: None, fold: None };
        let v = mat_vec(&o.geo_matrix().unwrap(), from_di(184.9, -21.6));
        let (d, i) = to_di(v);
        assert!((d - 14.1).abs() < 0.15 && (i + 71.1).abs() < 0.15, "{d} {i}");
    }

    #[test]
    fn full_without_plunge_equals_tilt() {
        let o = Orientation { params: OrientParams::default(), spec: Some((10.0, 30.0)), bedding: Some((120.0, 35.0)), fold: Some((30.0, 0.0)) };
        let a = o.matrix(Coord::Tilt).unwrap();
        let b = o.matrix(Coord::Full).unwrap();
        for i in 0..3 {
            for j in 0..3 {
                assert!((a[i][j] - b[i][j]).abs() < 1e-9);
            }
        }
    }
}
