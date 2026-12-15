//! The made-up demonstration files, shared by the `make_demo` example and the headless self-test of the app.
//! No real measurement is used: invented specimens (DEMO1A ...), an invented remanence anisotropy run in Rema6
//! P-mode with User-mode labels and an invented AMS file of the same specimens.

use super::aniso::position_dir;
use super::dir::*;
use super::jr6::{write_row, Jr6Row};
use std::path::Path;

/// A small deterministic pseudo-random sequence (no dependency).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
    }
    fn jitter(&mut self, v: V3, s: f64) -> V3 {
        let n = norm(v);
        [v[0] + self.next() * s * n, v[1] + self.next() * s * n, v[2] + self.next() * s * n]
    }
}

fn row(name: &str, step: &str, v: V3, az: f64, dip: f64, bed: (f64, f64)) -> String {
    write_row(&Jr6Row { name: name.into(), step: step.into(), vector: v, az, dip, bed, fold: (0.0, 0.0), params: Some([12, 0, 12, 90]), prec: 1.0 })
}

/// Writes `demo_AF.jr6`, `demo_TH.jr6`, `demo_AIRM.jr6`, `demo_AMS.ams` and a `demo_specimen.rs3` specimen file (the first DEMO1A, so the Browser page has something to open) into `dir`.
pub fn write_all(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut rng = Rng(20261208);

    // two-component demagnetization: a soft overprint along the present field removed first, then a stable component
    // decaying to the origin; components given in specimen coordinates
    let mut af = String::new();
    let mut th = String::new();
    for (k, (az, dip)) in [(120.0, 40.0), (135.0, 35.0), (128.0, 52.0), (110.0, 45.0)].iter().enumerate() {
        let name = format!("DEMO{}A", k + 1);
        let hard = scale(from_di(200.0 + 9.0 * k as f64, 30.0 - 4.0 * k as f64), 4.0e-3);
        let soft = scale(from_di(20.0 + 6.0 * k as f64, -10.0), 2.0e-3);
        for (i, f) in [0.0, 5.0, 10.0, 15.0, 20.0, 30.0, 40.0, 50.0, 60.0, 80.0, 100.0].iter().enumerate() {
            let s_left = (-*f / 9.0f64).exp();
            let h_left = 1.0 / (1.0 + (f / 45.0f64).powi(3));
            let v = rng.jitter(add(scale(soft, s_left), scale(hard, h_left)), 0.01);
            let step = if i == 0 { "NRM".to_string() } else { format!("A{f:.0}") };
            af += &row(&name, &step, v, *az, *dip, (140.0, 20.0));
            af += "\r\n";
        }
        let name = format!("DEMO{}B", k + 1);
        for (i, t) in [20.0, 150.0, 200.0, 250.0, 300.0, 350.0, 400.0, 450.0, 500.0, 530.0, 560.0, 580.0].iter().enumerate() {
            let s_left = 1.0 / (1.0 + ((t - 20.0) / 220.0f64).powi(4));
            let h_left = if *t >= 585.0 { 0.0 } else { (1.0 - ((t - 20.0) / 565.0f64).max(0.0)).powf(0.35) };
            let v = rng.jitter(add(scale(soft, s_left), scale(hard, h_left)), 0.01);
            let step = if i == 0 { "NRM".to_string() } else { format!("T{t:.0}") };
            th += &row(&name, &step, v, *az + 3.0, *dip - 2.0, (140.0, 20.0));
            th += "\r\n";
        }
    }
    std::fs::write(dir.join("demo_AF.jr6"), af.clone())?;
    std::fs::write(dir.join("demo_TH.jr6"), th)?;

    // a specimen file of the first AF run, so the Browser page (Overview / Module plots / ...) has data to show
    let sym = super::jr6::Symbols::default();
    let rows = super::jr6::parse_rows(&af).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    if let Some(sp) = super::jr6::make_specimens(&rows, &sym).into_iter().next() {
        super::rs3::write_file(&dir.join("demo_specimen.rs3"), &sp)?;
    }

    // remanence anisotropy, Rema6 P-mode measured with User-mode labels (U2, U4, U6 not used), one repeated position
    let mut airm = String::new();
    let mut ams = vec![];
    for k in 0..3 {
        let name = format!("DEMO{}C", k + 1);
        // principal axes in specimen coordinates
        let r = mat_mul(&rz(25.0 + 40.0 * k as f64), &ry(15.0 + 10.0 * k as f64));
        let d: M3 = [[1.18, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.84]];
        let t = mat_mul(&mat_mul(&r, &d), &transpose(&r));
        let resid = [0.04, -0.03, 0.02];
        let positions = [10u32, 7, 1, 9, 8, 14, 11, 3, 13, 12, 18, 15, 5, 17, 16];
        for (i, p) in positions.iter().enumerate() {
            let h = position_dir(*p).unwrap();
            if k == 1 && i == 4 {
                // a mislabelled first try of this position (magnetized along +Z), measured again right after
                airm += &row(&name, &format!("U{p}"), rng.jitter(scale(mat_vec(&t, position_dir(5).unwrap()), 8.0), 0.01), 0.0, 90.0, (0.0, 0.0));
                airm += "\r\n";
            }
            let m = rng.jitter(add(scale(mat_vec(&t, h), 8.0), resid), 0.015);
            airm += &row(&name, &format!("U{p}"), m, 0.0, 90.0, (0.0, 0.0));
            airm += "\r\n";
        }
        // AMS of the same invented specimen: axes turned by a few degrees, weaker anisotropy
        let ra = mat_mul(&r, &rz(8.0 + 4.0 * k as f64));
        let da: M3 = [[1.04, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.96]];
        let ta = mat_mul(&mat_mul(&ra, &da), &transpose(&ra));
        let mut rec = vec![0u8; 640];
        rec[..name.len()].copy_from_slice(name.as_bytes());
        rec[180..184].copy_from_slice(&(2.5e-4f32).to_le_bytes());
        let comps = [ta[0][0], ta[1][1], ta[2][2], ta[0][1], ta[1][2], ta[0][2]];
        for (j, c) in comps.iter().enumerate() {
            rec[212 + 4 * j..216 + 4 * j].copy_from_slice(&(*c as f32).to_le_bytes());
        }
        // out-of-phase part: about 1 % of Km, axes turned by another 20 degrees
        let ro = mat_mul(&ra, &rz(20.0));
        let dout: M3 = [[1.25, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.75]];
        let to = mat_mul(&mat_mul(&ro, &dout), &transpose(&ro));
        rec[324..328].copy_from_slice(&(2.5e-6f32).to_le_bytes());
        let comps = [to[0][0], to[1][1], to[2][2], to[0][1], to[1][2], to[0][2]];
        for (j, c) in comps.iter().enumerate() {
            rec[356 + 4 * j..360 + 4 * j].copy_from_slice(&(*c as f32).to_le_bytes());
        }
        ams.extend(rec);
    }
    std::fs::write(dir.join("demo_AIRM.jr6"), airm)?;
    std::fs::write(dir.join("demo_AMS.ams"), ams)?;
    Ok(())
}
