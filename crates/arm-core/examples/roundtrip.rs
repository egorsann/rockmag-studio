//! `cargo run -p arm-core --example roundtrip -- file.rs3...`: read each specimen file and write it again; prints
//! whether the bytes are identical.
fn main() {
    let mut bad = 0;
    for a in std::env::args().skip(1) {
        let p = std::path::Path::new(&a);
        let b = std::fs::read(p).unwrap();
        let sp = arm_core::rs3::parse(&arm_core::rs3::decode_text(&b)).unwrap();
        let out = arm_core::rs3::encode_text(&arm_core::rs3::write(&sp));
        if out == b {
            println!("identical  {a}");
        } else {
            bad += 1;
            println!("DIFFERENT  {a}");
            let (t1, t2) = (String::from_utf8_lossy(&b), String::from_utf8_lossy(&out));
            for (x, y) in t1.split("\r\n").zip(t2.split("\r\n")) {
                if x != y {
                    println!("  orig: [{x}]\n  ours: [{y}]");
                }
            }
        }
    }
    std::process::exit(bad);
}
