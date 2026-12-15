//! The list of per-specimen quantities that can be plotted or used for colour-coding,
//! in the order of the original's "Data" drop-down lists.

use crate::ams::{Axes, Phase};

/// The first 24 are the original's, in the order of its lists. The ones from 24 on (marked with `*`) belong to the
/// M3ORE lab sheet and are not in Anisoft: volume-corrected mean susceptibility, Khan's L and F, Owens' H, the
/// unnormalised K1..K3, the lineation plunge and the foliation dip and dip direction.
pub const PARAM_LABELS: [&str; 38] = [
    "Kmean", "L", "F", "P", "Pj", "T", "U", "Q", "E", "K1", "K2", "K3", "K1_Dec", "K1_Inc", "K2_Dec", "K2_Inc", "K3_Dec", "K3_Inc",
    "FTest", "FTest_F12", "FTest_F23", "E12", "E23", "E13",
    "Kmean_vol*", "L_Khan*", "F_Khan*", "H_Owens*", "K1_unnorm*", "K2_unnorm*", "K3_unnorm*", "Lin_Plunge*", "Fol_Dip*", "Fol_DipDir*", "K_prime*",
    "K1_dev*", "K3_dev*", "Phase_Angle*",
];

/// First index of the lab-sheet parameters.
pub const FIRST_LAB: usize = 24;

pub fn is_lab(i: usize) -> bool {
    i >= FIRST_LAB
}

/// Reference (nominal) volume of the Kappabridge in cm3: V0 = 10 cm3 (Safyr7 manual, 3.2.1).
///
/// The instrument measures the total susceptibility k_TOT = moment / V0. Safyr7 reports
/// the volume susceptibility k_VOL = (V0 / V) * k_TOT, V = the actual volume typed in for
/// the specimen (the Act. vol. of the .asc header, byte 68 of an .ams record). All the
/// data of this project were measured with V = 10 (Safyr's factor is 1), so the stored Km
/// is k_TOT and AMS Studio applies k_VOL = (10 / V) * Km once, with the real cube volume.
/// A file whose recorded volume is not 10 would already be scaled by Safyr.
pub const REF_VOLUME: f64 = 10.0;

pub const N_PARAMS: usize = PARAM_LABELS.len();

/// Index of the deviation of K1 / K3 from the mean of the background cubes (degrees). They depend on the other cubes of the
/// specimen, so [`param_values_vol`] leaves them NaN and the program fills them in (see `alteration::deviations`).
pub const K1_DEV: usize = 35;
pub const K3_DEV: usize = 36;
/// Index of the out-of-phase angle `atan(Km_out / Km_in)` in degrees (needs both phases, filled in by the app).
pub const PHASE_ANGLE: usize = 37;

pub fn is_deviation(i: usize) -> bool {
    i == K1_DEV || i == K3_DEV
}

/// Out-of-phase (loss) angle `atan(Km_out / Km_in)` in degrees; `NaN` when `Km_in` is zero or non-finite.
pub fn phase_angle(km_in: f64, km_out: f64) -> f64 {
    if km_in.is_finite() && km_out.is_finite() && km_in.abs() > 1e-18 {
        (km_out / km_in).atan().to_degrees()
    } else {
        f64::NAN
    }
}

/// Background colour class in the original's lists: 0 none, 1 K1 (pink), 2 K2 (green), 3 K3 (lavender), 4 shape (cyan).
pub fn param_class(i: usize) -> u8 {
    match i {
        0 => 5,
        1..=8 => 4,
        9 | 12 | 13 | 28 | 31 | 35 => 1,
        10 | 14 | 15 | 29 => 2,
        11 | 16 | 17 | 30 | 32 | 33 | 36 => 3,
        24 | 34 | 37 => 5,
        25..=27 => 4,
        _ => 0,
    }
}

/// Value of every parameter for one specimen and phase; `NaN` where undefined.
/// `E12`, `E23`, `E13` are approximate confidence angles in degrees:
/// `atan(rms(sd_i, sd_j) / (k_i - k_j))` from the stored standard deviations (the original uses
/// the full covariance of the tensor, which is not stored; this matches it to about 5 %).
pub fn param_values(km: f64, ax: &Axes, ph: &Phase) -> [f64; N_PARAMS] {
    param_values_vol(km, ax, ph, REF_VOLUME)
}

/// Like [`param_values`] with the specimen volume (cm3) for the lab-sheet parameters.
pub fn param_values_vol(km: f64, ax: &Axes, ph: &Phase, vol_cm3: f64) -> [f64; N_PARAMS] {
    let nan = f64::NAN;
    let mut v = [nan; N_PARAMS];
    v[0] = km;
    if let Some(s) = ax.shape {
        v[1..9].copy_from_slice(&[s.l, s.f, s.p, s.pj, s.t, s.u, s.q, s.e]);
    }
    for a in 0..3 {
        v[9 + a] = ax.k_norm[a];
        v[12 + 2 * a] = ax.dec_inc[a].0;
        v[13 + 2 * a] = ax.dec_inc[a].1;
    }
    v[18] = ph.ftest[0];
    v[19] = ph.ftest[1];
    v[20] = ph.ftest[2];
    let ang = |i: usize, j: usize| {
        let d = ax.k_norm[i] - ax.k_norm[j];
        if d.abs() < 1e-12 {
            return nan;
        }
        (((ph.sd[i].powi(2) + ph.sd[j].powi(2)) / 2.0).sqrt() / d.abs()).atan().to_degrees()
    };
    v[21] = ang(0, 1);
    v[22] = ang(1, 2);
    v[23] = ang(0, 2);
    // lab sheet
    let l = crate::lab::lab(km, ax.k_norm, ph.sd, vol_cm3, 0.0);
    v[24] = l.km_vol;
    v[25] = l.l_khan.v;
    v[26] = l.f_khan.v;
    v[27] = l.h_owens.v;
    v[28..31].copy_from_slice(&l.k_un);
    v[31] = ax.dec_inc[0].1;
    v[32] = 90.0 - ax.dec_inc[2].1;
    v[33] = if ax.dec_inc[2].0 > 180.0 { ax.dec_inc[2].0 - 180.0 } else { ax.dec_inc[2].0 + 180.0 };
    // K' needs the axes normalised to a mean of 1, which they are not when the mean is <= 0 (see `Axes::from_tensor`)
    v[34] = if ax.k_raw.iter().sum::<f64>() > 0.0 { k_prime(l.km_vol, ax.k_norm) } else { nan };
    v
}

/// Deviatoric susceptibility K' (Jelinek 1984), in SI: `sqrt(((K1 - Km)^2 + (K2 - Km)^2 + (K3 - Km)^2) / 3)` with
/// the unnormalised axes, i.e. `Km * sqrt(sum (kn_i - 1)^2 / 3)` for the normalised `kn` (mean 1). It is the size of
/// the departure of the susceptibility ellipsoid from a sphere of diameter Km, so unlike Pj it keeps the absolute
/// magnitude and can be compared with the K' of a pure mineral ([`MINERAL_KPRIME`]).
pub fn k_prime(km: f64, k_norm: [f64; 3]) -> f64 {
    km.abs() * (k_norm.iter().map(|k| (k - 1.0).powi(2)).sum::<f64>() / 3.0).sqrt()
}

/// K' of the pure (single-crystal) minerals, in SI, smallest first. Olivine, biotite, hornblende, pyroxene and
/// feldspar are the values of Koopmans (2022) / Latimer (2024) as given by the lab; muscovite and chlorite are the
/// means of the room-temperature values of the single crystals in Biedermann et al. (2014), Table 4 (chlorite
/// varies about nine-fold with its Fe content). They are not scaled by how much of the mineral a rock holds.
pub const MINERAL_KPRIME: [(&str, f64); 7] = [
    ("Feldspar", 1.60e-9),
    ("Olivine", 3.10e-9),
    ("Muscovite", 5.10e-9),
    ("Hornblende", 1.19e-8),
    ("Chlorite", 3.01e-8),
    ("Biotite", 4.96e-8),
    ("Pyroxene", 1.21e-7),
];

/// The minerals to show next to a set of K' values spanning `lo..=hi`: every mineral whose K' lies inside, and the
/// `below` nearest ones under `lo` (so it is clear how far above the expected silicate floor a magnetite-bearing
/// rock sits). Nothing above `hi`. Empty when the range is not positive.
pub fn minerals_near(lo: f64, hi: f64, below: usize) -> Vec<(&'static str, f64)> {
    if !(lo.is_finite() && hi.is_finite() && lo > 0.0 && hi >= lo) {
        return vec![];
    }
    let under: Vec<_> = MINERAL_KPRIME.iter().copied().filter(|m| m.1 < lo).collect();
    let mut out: Vec<_> = under[under.len().saturating_sub(below)..].to_vec();
    out.extend(MINERAL_KPRIME.iter().copied().filter(|m| m.1 >= lo && m.1 <= hi));
    out
}

/// Standard deviation of a parameter where the file stores one (K1..K3), else `NaN`.
pub fn param_sd(i: usize, ph: &Phase) -> f64 {
    match i {
        9..=11 => ph.sd[i - 9],
        _ => f64::NAN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tensor::sym;

    #[test]
    fn values_follow_the_label_order() {
        let ph = Phase { km: 2e-3, sd: [1e-3; 3], tensor: sym(1.2, 1.0, 0.8, 0.0, 0.0, 0.0), ftest: [11.0, 22.0, 33.0] };
        let ax = Axes::from_tensor(&ph.tensor);
        let v = param_values(ph.km, &ax, &ph);
        assert_eq!(PARAM_LABELS[0], "Kmean");
        assert_eq!(v[0], 2e-3);
        assert!((v[3] - 1.5).abs() < 1e-9, "P = {}", v[3]); // index of "P"
        assert_eq!(PARAM_LABELS[3], "P");
        assert!((v[9] - 1.2).abs() < 1e-9 && (v[11] - 0.8).abs() < 1e-9);
        assert_eq!((v[18], v[19], v[20]), (11.0, 22.0, 33.0));
        assert!(v[21] > 0.0 && v[21] < 1.0);
        assert!(param_sd(10, &ph) == 1e-3 && param_sd(3, &ph).is_nan());
    }

    #[test]
    fn lab_parameters_sit_after_the_original_ones() {
        let ph = Phase { km: 2e-3, sd: [0.0; 3], tensor: sym(1.2, 1.0, 0.8, 0.0, 0.0, 0.0), ftest: [0.0; 3] };
        let ax = Axes::from_tensor(&ph.tensor);
        let v = param_values_vol(ph.km, &ax, &ph, 5.0);
        assert!(PARAM_LABELS[FIRST_LAB..].iter().all(|l| l.ends_with('*')) && PARAM_LABELS[..FIRST_LAB].iter().all(|l| !l.ends_with('*')));
        assert!((v[24] - 2e-3 * 2.0).abs() < 1e-12, "volume 5 cm3 doubles Km");
        assert!((v[25] - 0.2).abs() < 1e-9 && (v[26] - 0.2).abs() < 1e-9 && (v[27] - 0.4).abs() < 1e-9);
        assert!((v[28] - 1.2 * 4e-3).abs() < 1e-12);
        // K3 is vertical here: foliation dip 0, lineation plunge as K1's inclination
        assert!(v[32].abs() < 1e-6 && (v[31] - v[13]).abs() < 1e-12);
        // with the reference volume the corrected mean is the stored one
        assert_eq!(param_values(2e-3, &ax, &ph)[24], 2e-3);
        assert!(is_lab(30) && !is_lab(23));
    }

    #[test]
    fn k_prime_is_the_rms_deviation_of_the_axes_from_their_mean() {
        let ph = Phase { km: 2e-3, sd: [0.0; 3], tensor: sym(1.2, 1.0, 0.8, 0.0, 0.0, 0.0), ftest: [0.0; 3] };
        let ax = Axes::from_tensor(&ph.tensor);
        let v = param_values(ph.km, &ax, &ph);
        // axes 2.4e-3, 2.0e-3, 1.6e-3: deviations +-4e-4 and 0
        let want = (2.0 * (4e-4f64).powi(2) / 3.0).sqrt();
        assert_eq!(PARAM_LABELS[34], "K_prime*");
        assert!((v[34] - want).abs() < 1e-12, "K' = {}", v[34]);
        // it follows the volume-corrected mean: 5 cm3 doubles it
        assert!((param_values_vol(ph.km, &ax, &ph, 5.0)[34] - 2.0 * want).abs() < 1e-12);
        // an isotropic specimen has none
        let iso = Axes::from_tensor(&sym(1.0, 1.0, 1.0, 0.0, 0.0, 0.0));
        assert!(k_prime(1e-3, iso.k_norm).abs() < 1e-15);
    }

    #[test]
    fn the_minerals_shown_are_those_in_range_and_the_two_below() {
        fn names(v: Vec<(&'static str, f64)>) -> Vec<&'static str> { v.into_iter().map(|m| m.0).collect() }
        // a magnetite-bearing rock far above every silicate: only the two nearest below
        assert_eq!(names(minerals_near(1e-5, 4e-5, 2)), vec!["Biotite", "Pyroxene"]);
        // data that spans biotite: the two below it (chlorite, hornblende) and the one inside
        assert_eq!(names(minerals_near(4e-8, 6e-8, 2)), vec!["Hornblende", "Chlorite", "Biotite"]);
        // nothing above the data
        assert!(!names(minerals_near(1e-9, 2e-9, 2)).contains(&"Olivine"));
        assert!(minerals_near(0.0, 1.0, 2).is_empty() && minerals_near(f64::NAN, 1.0, 2).is_empty());
    }

    #[test]
    fn undefined_shape_gives_nan() {
        let ph = Phase { km: 1.0, sd: [0.0; 3], tensor: sym(1.0, 1.0, 1.0, 0.0, 0.0, 0.0), ftest: [0.0; 3] };
        let ax = Axes::from_tensor(&ph.tensor);
        let v = param_values(1.0, &ax, &ph);
        assert!(v[3].is_nan() && v[21].is_nan());
    }

    /// A tensor with a negative mean (an out-of-phase Km <= 0 with mixed signs, as in the real files): the axes keep their
    /// stored values and order instead of flipping, and every shape parameter and K' stay blank.
    #[test]
    fn a_negative_mean_leaves_the_shape_blank_and_does_not_flip_the_axes() {
        let ph = Phase { km: -4.2e-6, sd: [0.0; 3], tensor: sym(0.95, -0.40, -1.65, 0.0, 0.0, 0.0), ftest: [5.0, 2.0, 2.0] };
        let ax = Axes::from_tensor(&ph.tensor);
        assert!(ax.shape.is_none());
        assert!(ax.k_norm[0] > ax.k_norm[1] && ax.k_norm[1] > ax.k_norm[2]);
        assert!((ax.k_norm[0] - 0.95).abs() < 1e-12);
        let v = param_values(ph.km, &ax, &ph);
        for (i, name) in PARAM_LABELS.iter().enumerate().take(9).skip(1) {
            assert!(v[i].is_nan(), "{name} = {}", v[i]);
        }
        for i in [25, 26, 27, 34] {
            assert!(v[i].is_nan(), "{} = {}", PARAM_LABELS[i], v[i]);
        }
        // the directions and the F-tests are still there
        assert!(v[12].is_finite() && v[19] == 2.0);
        // the same for an all-negative (diamagnetic) tensor, whose order a negative mean would reverse
        let dia = Axes::from_tensor(&sym(-1.0, -2.0, -3.0, 0.0, 0.0, 0.0));
        assert!(dia.shape.is_none() && dia.k_norm[0] == -1.0);
    }

    #[test]
    fn phase_angle_formula_and_edge_cases() {
        assert_eq!(PARAM_LABELS[PHASE_ANGLE], "Phase_Angle*");
        assert!((phase_angle(1e-3, 1e-3) - 45.0).abs() < 1e-12);
        assert!((phase_angle(2.173688e-4, 1.939357e-6) - 0.5112).abs() < 1e-3);
        assert!(phase_angle(1e-3, -1e-5) < 0.0);
        assert!(phase_angle(0.0, 1e-5).is_nan() && phase_angle(f64::NAN, 1e-5).is_nan());
    }
}
