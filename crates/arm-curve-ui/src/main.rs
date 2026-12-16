#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

mod app;
mod icon;
mod plot;
mod prefs;
mod tree;
mod update;

use std::path::PathBuf;
use std::sync::Arc;

fn main() -> eframe::Result {
    update::clean_leftovers();
    let prefs = prefs::Prefs::load();
    let initial_file: Option<PathBuf> = std::env::args().skip(1).map(PathBuf::from).find(|p| p.exists());
    let win_size = prefs.win.unwrap_or([1540.0, 920.0]);
    let title = format!("ARM Curve Studio v{}", env!("CARGO_PKG_VERSION"));

    let viewport = egui::ViewportBuilder::default()
        .with_inner_size(win_size)
        .with_min_inner_size([1000.0, 620.0])
        .with_icon(Arc::new(egui::IconData {
            rgba: icon::rgba(256),
            width: 256,
            height: 256,
        }))
        .with_title(title)
        .with_app_id("arm-curve-studio");

    let opts = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "ARM Curve Studio",
        opts,
        Box::new(move |cc| Ok(Box::new(app::ArmCurveApp::new(cc, initial_file.clone(), prefs.clone())))),
    )
}
