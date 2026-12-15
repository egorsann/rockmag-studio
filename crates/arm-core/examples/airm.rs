//! `cargo run -p arm-core --example airm -- file.jr6 [file.ams]`: remanence anisotropy per specimen from Rema6
//! position steps (U1..U18), with the AMS axes of the same cubes when an .ams file is given.
use arm_core::{aniso, dir::*, jr6, rs3};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let rows = jr6::parse_rows(&rs3::decode_text(&std::fs::read(&a[1]).unwrap())).unwrap();
    let ams = a.get(2).map(|p| aniso::read_ams(&std::fs::read(p).unwrap()).unwrap()).unwrap_or_default();
    for t in aniso::tensors_from_rows(&rows) {
        println!("== {}  positions {}  misfit {:.2}%  P {:.3} T {:.3}", t.name, t.n_positions, t.misfit * 100.0, t.p(), t.t());
        for m in &t.measurements {
            println!("   {:<4} off {:5.1} deg  prec {:4.0}  {}", m.label, m.off_angle, m.prec, if m.used { "used" } else { "replaced by a later measurement" });
        }
        let kn = t.k_norm();
        for i in 0..3 {
            let (d, inc) = to_di(t.vecs[i]);
            println!("   K{} {:.4}  {:5.1} / {:4.1}", i + 1, kn[i], d, inc);
        }
        if let Some(s) = aniso::match_ams(&t.name, &ams) {
            let (k, v) = s.axes();
            let m = (k[0] + k[1] + k[2]) / 3.0;
            print!("   AMS {}:", s.name);
            for i in 0..3 {
                let (d, inc) = to_di(v[i]);
                print!("  K{} {:.4} {:5.1}/{:4.1} (angle to AIRM K{}: {:4.1})", i + 1, k[i] / m, d, inc, i + 1, angle(v[i], t.vecs[i]).min(180.0 - angle(v[i], t.vecs[i])));
            }
            println!();
        }
    }
}
