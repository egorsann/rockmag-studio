// no console window on Windows release builds
#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

mod aniso_ui;
mod app;
mod crash;
mod fdialog;
mod group;
mod icon;
mod plots;
mod prefs;
mod script;
mod collection;
mod selftest;
mod trees;
mod shot;
mod tools;
mod util;
mod update;

fn main() -> eframe::Result {
    crash::install();
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|a| a == "--write-icons").unwrap_or(false) {
        let dir = std::path::PathBuf::from(args.get(2).cloned().unwrap_or_else(|| "assets".into()));
        std::fs::create_dir_all(&dir).expect("create dir");
        image::save_buffer(dir.join("icon.png"), &icon::rgba(256), 256, 256, image::ColorType::Rgba8).expect("png");
        std::fs::write(dir.join("icon.ico"), icon::ico_bytes(&[256, 64, 48, 32, 16])).expect("ico");
        return Ok(());
    }
    // `--stereo-png OUT.png FILE [CUBE] [--coord spec|geo|tilt|full] [--dark|--light] [--bare]`: renders just
    // the stereonet pane of one specimen headlessly and writes the PNG; AMS Studio imports it (see shot.rs).
    if args.get(1).map(|a| a == "--stereo-png").unwrap_or(false) {
        let mut rest = args.iter().skip(2);
        let out = rest.next().cloned();
        let file = rest.next().cloned();
        let (out, file) = match (out, file) {
            (Some(o), Some(f)) => (std::path::PathBuf::from(o), std::path::PathBuf::from(f)),
            _ => {
                eprintln!("usage: arm-studio --stereo-png OUT.png FILE [CUBE] [--coord spec|geo|tilt|full] [--dark|--light] [--bare]");
                return Ok(());
            }
        };
        let mut cube: Option<String> = None;
        let mut coord: Option<String> = None;
        let mut dark: Option<bool> = None;
        let mut bare = false;
        let mut it = rest.peekable();
        while let Some(a) = it.next() {
            if a == "--coord" {
                coord = it.next().cloned();
            } else if let Some(v) = a.strip_prefix("--coord=") {
                coord = Some(v.to_string());
            } else if a == "--dark" {
                dark = Some(true);
            } else if a == "--light" {
                dark = Some(false);
            } else if a == "--bare" {
                bare = true;
            } else {
                cube = Some(a.clone());
            }
        }
        let coord = coord.as_deref().and_then(|c| {
            [arm_core::orient::Coord::Spec, arm_core::orient::Coord::Geo, arm_core::orient::Coord::Tilt, arm_core::orient::Coord::Full]
                .into_iter()
                .find(|k| k.label().eq_ignore_ascii_case(&c) || format!("{k:?}").eq_ignore_ascii_case(&c))
        });
        let r = shot::render_stereo_png(&out, &file, cube.as_deref(), coord, dark, bare);
        match r {
            Ok(()) => println!("wrote {}", out.display()),
            Err(e) => {
                eprintln!("stereo png: {e}");
                std::process::exit(2);
            }
        }
        return Ok(());
    }
    // `--selftest <report file>`: walks through every page and window without opening one (see selftest.rs); runs on
    // a thread with the 1 MB stack of a Windows main thread, so a stack overflow shows up on every system.
    {
        let a: Vec<String> = std::env::args().collect();
        if let Some(i) = a.iter().position(|x| x == "--selftest") {
            let out = std::path::PathBuf::from(a.get(i + 1).cloned().unwrap_or_else(|| "arm-studio-selftest.txt".into()));
            let stack: usize = std::env::var("ARM_STUDIO_SELFTEST_STACK").ok().and_then(|v| v.parse().ok()).unwrap_or(1 << 20);
            let o2 = out.clone();
            let fails = std::thread::Builder::new().stack_size(stack).spawn(move || selftest::run(&o2)).ok().and_then(|h| h.join().ok());
            match fails {
                Some(0) => std::process::exit(0),
                Some(_) => std::process::exit(1),
                None => {
                    let _ = std::fs::write(&out, "the self-test itself stopped on an error (see crash.log)\n");
                    std::process::exit(2);
                }
            }
        }
    }
    let open: Vec<std::path::PathBuf> = std::env::args().skip(1).map(std::path::PathBuf::from).filter(|p| p.exists()).collect();
    let size = prefs::Prefs::load().win.unwrap_or([1320.0, 860.0]);
    let viewport = egui::ViewportBuilder::default().with_inner_size(size).with_min_inner_size([900.0, 560.0]).with_icon(std::sync::Arc::new(egui::IconData { rgba: icon::rgba(256), width: 256, height: 256 })).with_title(format!("ARM Studio {}", env!("CARGO_PKG_VERSION"))).with_app_id("arm-studio");
    let opts = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("ARM Studio", opts, Box::new(move |cc| Ok(Box::new(app::App::new(cc, open.clone())))))
}
