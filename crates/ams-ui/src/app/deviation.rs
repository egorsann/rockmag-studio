//! The K1 / K3 deviation parameters: the angle of a cube's axis to the mean of the same axis over the background cubes of
//! its specimen (the last two rows of the AMS dashboard). Background = outside the alteration intervals kept with the
//! specimen (`alteration` section of its dependency file); without intervals every cube whose axis passes its F-tests makes
//! the reference, as in the dashboard.

use super::*;
use ams_core::alteration::{self, AltIntervals, RefKind, F_CRITICAL, SUB_F_CRITICAL};

/// The deviations (K1, K3) of every record of `doc` in the phase and coordinate system `derived` was made for, and how the
/// two references came about.
pub(super) fn compute(doc: &Doc, derived: &[Derived], out_phase: bool, alt: Option<&AltIntervals>) -> (Vec<[f64; 2]>, [RefKind; 2]) {
    let n = doc.specs.len().min(derived.len());
    let background: Vec<Option<bool>> = (0..n).map(|i| alt.map_or(Some(false), |a| a.altered(&doc.specs[i].name).map(|x| !x))).collect();
    let mut out = vec![[f64::NAN; 2]; n];
    let mut kinds = [RefKind::None; 2];
    for (slot, (axis, sub)) in [(0usize, 1usize), (2, 2)].into_iter().enumerate() {
        let dirs: Vec<(f64, f64)> = (0..n).map(|i| derived[i].axes.dec_inc[axis]).collect();
        // the axis is resolved when the overall F-test and the test of its pair pass (K1: F12, K3: F23)
        let resolved: Vec<bool> = (0..n)
            .map(|i| {
                let ph = if out_phase { &doc.specs[i].outphase } else { &doc.specs[i].inphase };
                ph.ftest[0] >= F_CRITICAL && ph.ftest[sub] >= SUB_F_CRITICAL
            })
            .collect();
        let (d, kind) = alteration::deviations(&dirs, &resolved, &background);
        for i in 0..n {
            out[i][slot] = d[i];
        }
        kinds[slot] = kind;
    }
    (out, kinds)
}

/// K1 classes against the host fabric (cluster, turned within the foliation, off the foliation) of every record of `doc`, in
/// the phase and coordinate system `derived` was made for. K1 counts as resolved when the overall F-test and F12 pass.
pub(super) fn k1_classes(doc: &Doc, derived: &[Derived], out_phase: bool, alt: Option<&AltIntervals>) -> Option<alteration::K1Classes> {
    let n = doc.specs.len().min(derived.len());
    let background: Vec<Option<bool>> = (0..n).map(|i| alt.map_or(Some(false), |a| a.altered(&doc.specs[i].name).map(|x| !x))).collect();
    let k1: Vec<(f64, f64)> = (0..n).map(|i| derived[i].axes.dec_inc[0]).collect();
    let k3: Vec<(f64, f64)> = (0..n).map(|i| derived[i].axes.dec_inc[2]).collect();
    let resolved: Vec<bool> = (0..n)
        .map(|i| {
            let ph = if out_phase { &doc.specs[i].outphase } else { &doc.specs[i].inphase };
            ph.ftest[0] >= F_CRITICAL && ph.ftest[1] >= SUB_F_CRITICAL
        })
        .collect();
    alteration::classify_k1(&k1, &k3, &resolved, &background)
}

/// Non-magnetic SWIR 5-zone classification of every record of `doc` from the loaded spectral feature table `hy` and the
/// specimen's stored alteration intervals `alt`.
pub(super) fn swir5_zones(doc: &Doc, alt: Option<&AltIntervals>, hy: &crate::hyper::Hyper) -> Option<alteration::SwirClassification> {
    if doc.synthetic {
        return None;
    }
    let spec = super::core_pane::spec_id(&doc.path);
    let map = hy.swir_cube_metrics(&spec);
    if map.is_empty() {
        return None;
    }
    let metrics: Vec<Option<&alteration::SwirCubeMetrics>> = doc
        .specs
        .iter()
        .map(|s| alteration::cube_key(&s.name).and_then(|k| map.get(&k)))
        .collect();
    let background: Vec<Option<bool>> = doc
        .specs
        .iter()
        .map(|s| alt.map_or(Some(false), |a| a.altered(&s.name).map(|x| !x)))
        .collect();
    alteration::classify_swir5(&metrics, &background)
}

/// Static + live criteria summary shown behind the circled (i) when SWIR 5-zone alteration is toggled on.
pub(super) fn swir5_note(
    cls: Option<&alteration::SwirClassification>,
    pts: &[crate::plots::Pt],
    has_intervals: bool,
    spec_id: &str,
    hy_ready: bool,
    hy_err: &str,
) -> (Vec<(alteration::SwirZone, usize)>, String) {
    use alteration::SwirZone;
    let mut counts = [0usize; SwirZone::ALL.len()];
    let mut missing = 0usize;
    if let Some(c) = cls {
        for p in pts {
            match c.zones.get(p.idx).copied().flatten() {
                Some(z) => {
                    if let Some(pos) = SwirZone::ALL.iter().position(|x| *x == z) {
                        counts[pos] += 1;
                    }
                }
                None => missing += 1,
            }
        }
    }
    let items: Vec<(SwirZone, usize)> = SwirZone::ALL.into_iter().zip(counts).collect();
    let fmt = |v: f64, d: usize| if v.is_finite() { format!("{v:.d$}") } else { "--".to_string() };
    let mut s = String::from("SWIR 6-zone alteration (non-magnetic, cube medians across measured faces):");
    if let Some(c) = cls {
        let cu = &c.cutoffs;
        let base_note = match cu.kind {
            RefKind::Background(n) => format!("baseline: (n={n}) background cubes outside alteration intervals"),
            RefKind::AllCubes(n) if has_intervals => format!("baseline: all (n={n}) SWIR cubes (no background SWIR cubes in intervals)"),
            RefKind::AllCubes(n) => format!("baseline: all (n={n}) SWIR cubes (no alteration intervals stored)"),
            RefKind::None => String::new(),
        };
        s += &format!(
            "\n{base_note}\nbg D1900 = {}   bg W2200 = {} nm   bg D2200 q75 = {}\ncutoffs: ISM_cut = {}   0.5*ISM_cut = {}   W2200_la = {} nm   D2200_la = {}",
            fmt(cu.bg_d19, 3), fmt(cu.bg_w22, 1), fmt(cu.bg_d22_q75, 3), fmt(cu.ism_cut, 2), fmt(0.5 * cu.ism_cut, 2), fmt(cu.w22_la, 1), fmt(cu.d22_la, 3)
        );
        let bg_plus = fmt(cu.bg_w22 + 0.4, 1);
        s += &format!(
            "\n\n1. Pyrite + quartz core (n={}): n_pq_faces >= 1 (D2200 < 0.065, D1900 < 0.085, D2250 < 0.015) with D2200 < 0.40, OR D1900 < 0.08, D2200 < 0.25, D2250 < 0.01\
             \n2. Muscovite-rich (n={}): W2200 >= 2201.4 nm and dry ISM >= {}\
             \n3. Illite-rich (n={}): phyllic halo AND (W2200 >= 2201.4 nm OR (W2200 >= 2200.0 nm and dry ISM >= {}))\
             \n4. Weak phyllic (n={}): remaining phyllic halo ((W2200 >= 2199.0 nm and D2200 >= 0.14) OR (D2200 >= 0.15 and D2250 < 0.01))\
             \n5. Least altered (n={}): (W2200 >= {} nm and D2200 >= 0.065) OR (D2200 >= {} and W2200 >= {bg_plus} nm)\
             \n6. Unaltered rock (n={}): remaining cubes",
            counts[5], counts[4], fmt(cu.ism_cut, 2), counts[3], fmt(0.5 * cu.ism_cut, 2), counts[2], counts[1], fmt(cu.w22_la, 1), fmt(cu.d22_la, 3), counts[0]
        );
        if missing > 0 {
            s += &format!("\nNo SWIR data in table: (n={missing})");
        }
        s += &format!("\n\nSelect by zone: hold 1..={} (legend order) while dragging a rectangle or clicking.", items.len());
    } else {
        let status = if !hy_err.is_empty() {
            hy_err.to_string()
        } else if !hy_ready {
            "Reading ER26PB_spectral_features.csv...".to_string()
        } else if spec_id.is_empty() {
            "Open a specimen file to classify its cubes.".to_string()
        } else {
            format!("No SWIR rows found for {spec_id} in ER26PB_spectral_features.csv.")
        };
        s += &format!(
            "\n{status}\n\n1. Pyrite + quartz core: n_pq_faces >= 1 (D2200 < 0.065, D1900 < 0.085, D2250 < 0.015) with D2200 < 0.40, OR D1900 < 0.08, D2200 < 0.25, D2250 < 0.01\
             \n2. Muscovite-rich: W2200 >= 2201.4 nm and dry ISM >= min(3.0, 3.0 * 0.20 / max(0.20, bg_D1900))\
             \n3. Illite-rich: phyllic halo AND (W2200 >= 2201.4 nm OR (W2200 >= 2200.0 nm and dry ISM >= 0.5 * ISM_cut))\
             \n4. Weak phyllic: remaining phyllic halo ((W2200 >= 2199.0 nm and D2200 >= 0.14) OR (D2200 >= 0.15 and D2250 < 0.01))\
             \n5. Least altered: (W2200 >= max(2197.0, bg_W2200 + 0.8) and D2200 >= 0.065) OR (D2200 >= max(0.075, bg_D2200_q75) and W2200 >= bg_W2200 + 0.4)\
             \n6. Unaltered rock: remaining cubes"
        );
    }
    (items, s)
}

impl App {
    /// The stereonet option that colours K1 by class, with the counts and the selection keys behind a circled (i).
    pub(super) fn k1_class_ui(&mut self, ui: &mut Ui) {
        let has_iv = self.alt.as_ref().map_or(false, |a| a.1.is_some());
        let counts = self.k1cls.as_ref().map(|c| {
            let n = |k: alteration::K1Class| c.class.iter().filter(|&&x| x == k).count();
            (n(alteration::K1Class::Cluster), n(alteration::K1Class::InPlane), n(alteration::K1Class::OffPlane), n(alteration::K1Class::Unresolved))
        });
        let reference = self.k1cls.as_ref().map(|c| match c.kind {
            alteration::RefKind::Background(n) => format!("reference: {n} background cubes with a resolved K1"),
            alteration::RefKind::AllCubes(n) if has_iv => format!("reference: all {n} cubes with a resolved K1 (fewer than {} background cubes)", alteration::MIN_BACKGROUND),
            alteration::RefKind::AllCubes(n) => format!("reference: all {n} cubes with a resolved K1 (no alteration intervals stored for this specimen)"),
            alteration::RefKind::None => String::new(),
        });
        let tip = format!(
            "Colours each K1 by where it lies against the host fabric of the specimen, measured on the cubes outside the alteration intervals (the background):\n\n\
             - pale: in the cluster of the host lineation (the cone around the mean background K1 that holds 95 % of the background K1)\n\
             - full, dark outline: outside the cluster but still in the host foliation plane (turned within the foliation; the plane is the one perpendicular to the mean background K3, and the band around it holds 95 % of the background K1)\n\
             - dark, cyan outline: outside the cluster and off the foliation plane (a different orientation altogether)\n\
             - K1 that is not resolved (F-test or F12 fails) keeps its usual colour\n\n\
             Select one kind only: hold 1 (cluster), 2 (within the foliation) or 3 (off the foliation) while you drag a rectangle or click; together they select both kinds. Only K1 markers of that kind are taken.\n\n{}",
            match (&self.k1cls, &reference) {
                (Some(c), Some(r)) => format!("{r}; cluster radius {:.1} deg, plane band {:.1} deg.", c.cone95, c.plane95),
                _ => format!("No classes for this file: fewer than {} cubes with a resolved K1.", alteration::MIN_K1_REFERENCE),
            }
        );
        ui.horizontal(|ui| {
            ui.add_enabled_ui(self.k1cls.is_some() || self.st_k1c, |ui| {
                ui.checkbox(&mut self.st_k1c, "K1 against the host fabric");
            });
            super::info_icon(ui, &tip);
        });
        if let (true, Some((a, b, c, u))) = (self.st_k1c, counts) {
            ui.indent("k1c", |ui| {
                ui.label(RichText::new(format!("cluster (n={a}), within the foliation (n={b}), off the foliation (n={c}), not resolved (n={u})")).small().weak());
                ui.label(RichText::new("hold 1 / 2 / 3 while selecting to take one kind only").small().weak());
            });
        }
    }
}

/// One line saying what the reference of a deviation was (for the hover text of the parameter and the self-test).
pub(super) fn describe(kind: RefKind, has_intervals: bool) -> String {
    match kind {
        RefKind::Background(n) => format!("reference: mean of {n} background cubes"),
        RefKind::AllCubes(n) if has_intervals => format!("reference: mean of all {n} cubes with a resolved axis (fewer than {} background cubes)", alteration::MIN_BACKGROUND),
        RefKind::AllCubes(n) => format!("reference: mean of all {n} cubes with a resolved axis (no alteration intervals stored for this specimen)"),
        RefKind::None => "no reference (no direction)".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Not a test of its own: writes the directions, F-tests and deviations of a real file for a comparison with the Python
    /// dashboard code. `AMS_DEV_FILE=<file> AMS_DEV_OUT=<csv> cargo test -p ams-studio dev_dump -- --ignored`
    #[test]
    #[ignore]
    fn dev_dump() {
        let (Ok(f), Ok(out)) = (std::env::var("AMS_DEV_FILE"), std::env::var("AMS_DEV_OUT")) else { return };
        let mut doc = Doc::open(std::path::Path::new(&f)).unwrap();
        // the reorientation of the _geo file next to it, as opening the file in the program does
        let partner = super::export_ui::geo_path(&doc.path);
        if let Ok(mut theirs) = std::fs::read(&partner).map_err(|e| e.to_string()).and_then(|b| ams_core::ams::parse(&b).map_err(|e| e.to_string())) {
            crate::doc::load_dependency(&mut theirs, &partner);
            eprintln!("geo partner: {} records reoriented", doc.apply_partner(&theirs));
        }
        let alt = ams_core::alteration::read_alteration(&doc.path);
        // AMS_DEV_COORD=geo: geographic directions (the way opening the file shows them), else specimen
        let cs = if std::env::var("AMS_DEV_COORD").map_or(false, |v| v == "geo") { ams_core::coords::CoordSys::Geographic } else { ams_core::coords::CoordSys::Specimen };
        let mut csv = String::from("name,phase,k1dec,k1inc,k3dec,k3inc,f,f12,f23,dev1,dev3,altered,k1class\n");
        for ph in [false, true] {
            let der = doc.derive(ph, cs, &Default::default());
            let (dev, kinds) = compute(&doc, &der, ph, alt.as_ref());
            let cls = k1_classes(&doc, &der, ph, alt.as_ref());
            eprintln!("phase {ph}: {kinds:?}");
            for (i, s) in doc.specs.iter().enumerate() {
                let p = if ph { &s.outphase } else { &s.inphase };
                let a = &der[i].axes.dec_inc;
                csv += &format!("{},{},{},{},{},{},{},{},{},{},{},{:?},{:?}\n", s.name, ph as u8, a[0].0, a[0].1, a[2].0, a[2].1, p.ftest[0], p.ftest[1], p.ftest[2], dev[i][0], dev[i][1], alt.as_ref().and_then(|x| x.altered(&s.name)), cls.as_ref().map(|c| c.class[i]));
            }
        }
        std::fs::write(out, csv).unwrap();
    }

    #[test]
    fn swir5_note_lists_criteria_cutoffs_and_counts() {
        let cls = alteration::SwirClassification {
            zones: vec![
                Some(alteration::SwirZone::Unaltered),
                Some(alteration::SwirZone::LeastAltered),
                Some(alteration::SwirZone::WeakPhyllic),
                Some(alteration::SwirZone::IlliteRich),
                Some(alteration::SwirZone::MuscoviteRich),
                Some(alteration::SwirZone::PyriteQuartzCore),
                None,
            ],
            cutoffs: alteration::SwirCutoffs {
                bg_d19: 0.25,
                bg_w22: 2196.2,
                bg_d22_q75: 0.06,
                ism_cut: 1.60,
                w22_la: 2197.0,
                d22_la: 0.075,
                kind: RefKind::AllCubes(6),
            },
        };
        let pts: Vec<crate::plots::Pt> = (0..7)
            .map(|i| crate::plots::Pt {
                idx: i,
                name: format!("A{i}"),
                di: [(0.0, 0.0); 3],
                vals: [0.0; ams_core::params::N_PARAMS],
                sds: [0.0; 3],
                selected: false,
                color: None,
            })
            .collect();
        let (items, note) = swir5_note(Some(&cls), &pts, false, "ZZ01", true, "");
        assert_eq!(items.len(), 6);
        assert!(items.iter().all(|(_, n)| *n == 1));
        assert!(note.contains("no alteration intervals stored"));
        assert!(note.contains("ISM_cut = 1.60"));
        assert!(note.contains("0.5*ISM_cut = 0.80"));
        assert!(note.contains("Pyrite + quartz core (n=1)"));
        assert!(note.contains("Muscovite-rich (n=1)"));
        assert!(note.contains("Illite-rich (n=1)"));
        assert!(note.contains("Weak phyllic (n=1)"));
        assert!(note.contains("Least altered (n=1)"));
        assert!(note.contains("Unaltered rock (n=1)"));
        assert!(note.contains("No SWIR data in table: (n=1)"));
    }
}
