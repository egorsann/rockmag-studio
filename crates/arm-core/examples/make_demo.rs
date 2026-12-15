//! Writes the made-up demonstration files of `examples/`: AF and thermal demagnetization of invented specimens,
//! a remanence anisotropy run in Rema6 P-mode (User-mode labels) and an AMS file of the same invented specimens.
//! No real measurement is used. `cargo run -p arm-core --example make_demo -- examples`

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "examples".into()));
    arm_core::demo::write_all(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    println!("written to {}", dir.display());
}
