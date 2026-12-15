// Embeds the application icon into the Windows executable (does nothing on other platforms).
fn main() {
    println!("cargo:rerun-if-changed=assets/arm-studio.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let _ = embed_resource::compile("assets/arm-studio.rc", embed_resource::NONE);
        // Windows gives the main thread 1 MB of stack; the interface is built from nested closures, so ask for 16 MB.
        match std::env::var("CARGO_CFG_TARGET_ENV").as_deref() {
            Ok("msvc") => println!("cargo:rustc-link-arg-bins=/STACK:16777216"),
            _ => println!("cargo:rustc-link-arg-bins=-Wl,--stack,16777216"),
        }
    }
}
