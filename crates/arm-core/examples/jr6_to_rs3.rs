//! `cargo run -p arm-core --example jr6_to_rs3 -- file.jr6 out_dir [unit]`: Make specimen files, as the Preview window
//! does with the default symbols (unit overrides the step unit, e.g. an empty string).
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let text = arm_core::rs3::decode_text(&std::fs::read(&a[1]).unwrap());
    let rows = arm_core::jr6::parse_rows(&text).unwrap();
    let sym = arm_core::jr6::Symbols::default();
    let out = std::path::Path::new(&a[2]);
    std::fs::create_dir_all(out).unwrap();
    for mut sp in arm_core::jr6::make_specimens(&rows, &sym) {
        if let Some(u) = a.get(3) {
            sp.step_unit = u.clone();
        }
        let p = out.join(format!("{}.rs3", arm_core::model::file_stem_for(&sp.header.name)));
        arm_core::rs3::write_file(&p, &sp).unwrap();
        println!("{}", p.display());
    }
}
