#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod crash;
mod icon;
mod prefs;
mod update;

use ams_ui::AmsApp;
use arm_curve_ui::ArmCurveApp;
use arm_ui::ArmApp;
use eframe::egui;
use prefs::{Prefs, StudioTab};
use std::path::PathBuf;
use std::sync::Arc;
use tx_ui::TxApp;
use update::{State as UpdateState, Updater};

fn tab_from_path(path: &std::path::Path) -> StudioTab {
    if path.is_dir() {
        let has_ext = |exts: &[&str]| {
            std::fs::read_dir(path)
                .map(|rd| {
                    rd.filter_map(Result::ok).any(|e| {
                        e.path()
                            .extension()
                            .and_then(|x| x.to_str())
                            .is_some_and(|x| exts.iter().any(|k| x.eq_ignore_ascii_case(k)))
                    })
                })
                .unwrap_or(false)
        };
        if has_ext(&["cur", "clw"]) {
            return StudioTab::Tx;
        }
        if has_ext(&["rmg", "rsy"]) {
            return StudioTab::ArmCurve;
        }
        return StudioTab::Arm;
    }
    match path
        .extension()
        .and_then(|x| x.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("ams") => StudioTab::Ams,
        Some("cur" | "clw") => StudioTab::Tx,
        Some("rmg" | "rsy") => StudioTab::ArmCurve,
        _ => StudioTab::Arm,
    }
}

struct RockMagStudio {
    prefs: Prefs,
    ams: Option<AmsApp>,
    arm: Option<ArmApp>,
    curve: Option<ArmCurveApp>,
    tx: Option<TxApp>,
    updater: Updater,
    close_pending: bool,
    close_confirmed: bool,
    startup_path: Option<PathBuf>,
    startup_target: Option<StudioTab>,
    about_open: bool,
    last_crash: Option<String>,
    ams_render_init: bool,
}

impl RockMagStudio {
    fn new(cc: &eframe::CreationContext<'_>, startup_path: Option<PathBuf>, tab_arg: Option<StudioTab>) -> Self {
        cc.egui_ctx
            .add_font_provider(Arc::new(egui_system_font_provider::SystemFontProvider::new()));
        let prefs = Prefs::load();
        let startup_target = tab_arg.or_else(|| startup_path.as_deref().map(tab_from_path));
        let tab = startup_target.unwrap_or(prefs.active_tab);

        let mut s = Self {
            prefs,
            ams: None,
            arm: None,
            curve: None,
            tx: None,
            updater: Updater::default(),
            close_pending: false,
            close_confirmed: false,
            startup_path,
            startup_target,
            about_open: false,
            last_crash: crash::take_last(),
            ams_render_init: false,
        };

        s.prefs.active_tab = tab;
        s.init_tab(&cc.egui_ctx, tab);
        if tab_arg.is_some() || startup_target.is_some() {
            s.prefs.save();
        }

        if std::env::var_os("ROCKMAG_STUDIO_NO_UPDATE_CHECK").is_none() && s.prefs.update_check {
            s.updater.check(&cc.egui_ctx, false);
        }

        s
    }

    fn startup_for(&self, tab: StudioTab) -> Option<PathBuf> {
        if self.startup_target == Some(tab) {
            self.startup_path.clone()
        } else {
            None
        }
    }

    fn init_tab(&mut self, ctx: &egui::Context, tab: StudioTab) {
        match tab {
            StudioTab::Ams => {
                if self.ams.is_none() {
                    let app = AmsApp::new_embedded(ctx, self.startup_for(StudioTab::Ams));
                    self.ams = Some(app);
                }
                if let Some(a) = &self.ams {
                    a.apply_tab_style(ctx);
                }
            }
            StudioTab::Arm => {
                if self.arm.is_none() {
                    let path = self.startup_for(StudioTab::Arm).into_iter().collect();
                    let app = ArmApp::new_embedded(ctx, path);
                    self.arm = Some(app);
                }
                if let Some(a) = &self.arm {
                    a.apply_tab_style(ctx);
                }
            }
            StudioTab::ArmCurve => {
                if self.curve.is_none() {
                    let app = ArmCurveApp::new_embedded(ctx, self.startup_for(StudioTab::ArmCurve));
                    self.curve = Some(app);
                }
                if let Some(a) = &self.curve {
                    a.apply_tab_style(ctx);
                }
            }
            StudioTab::Tx => {
                if self.tx.is_none() {
                    let app = TxApp::new_embedded(ctx, self.startup_for(StudioTab::Tx));
                    self.tx = Some(app);
                }
                if let Some(a) = &self.tx {
                    a.apply_tab_style(ctx);
                }
            }
        }
    }

    fn switch_tab(&mut self, ctx: &egui::Context, tab: StudioTab) {
        self.prefs.active_tab = tab;
        self.prefs.save();
        self.init_tab(ctx, tab);
    }
}

impl eframe::App for RockMagStudio {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        if !self.ams_render_init {
            if let Some(ref mut a) = self.ams {
                a.set_render_info(frame);
                self.ams_render_init = true;
            }
        }

        // Ctrl+1..4 sheet switching shortcuts
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Num1)) {
            self.switch_tab(&ctx, StudioTab::Ams);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Num2)) {
            self.switch_tab(&ctx, StudioTab::Arm);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Num3)) {
            self.switch_tab(&ctx, StudioTab::ArmCurve);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Num4)) {
            self.switch_tab(&ctx, StudioTab::Tx);
        }

        self.updater.poll();

        let active = self.prefs.active_tab;
        let visuals = ctx.global_style().visuals.clone();
        let bar_bg = if visuals.dark_mode {
            egui::Color32::from_rgb(0x13, 0x16, 0x1b)
        } else {
            egui::Color32::from_rgb(0xeb, 0xee, 0xf2)
        };
        let sheet_bg = visuals.panel_fill;
        let accent = visuals.selection.stroke.color;
        let muted = visuals.weak_text_color();

        egui::Panel::top("rockmag_sheet_bar")
            .frame(
                egui::Frame::NONE
                    .fill(bar_bg)
                    .inner_margin(egui::Margin::symmetric(8, 2)),
            )
            .exact_size(34.0)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(egui::RichText::new("RockMag Studio").strong().size(13.0));
                    ui.separator();

                    for tab in StudioTab::ALL {
                        let is_active = tab == active;
                        let fill = if is_active { sheet_bg } else { egui::Color32::TRANSPARENT };
                        let text_col = if is_active { visuals.text_color() } else { muted };
                        let btn = egui::Button::new(
                            egui::RichText::new(tab.label()).strong().color(text_col),
                        )
                        .fill(fill)
                        .corner_radius(egui::CornerRadius {
                            nw: 5,
                            ne: 5,
                            sw: 0,
                            se: 0,
                        });
                        let resp = ui.add(btn).on_hover_text(tab.subtitle());
                        if resp.clicked() && !is_active {
                            self.switch_tab(&ctx, tab);
                        }
                        if is_active {
                            let r = resp.rect;
                            ui.painter().line_segment(
                                [egui::pos2(r.left(), r.bottom()), egui::pos2(r.right(), r.bottom())],
                                egui::Stroke::new(2.5, accent),
                            );
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.menu_button("Settings", |ui| {
                            if ui
                                .checkbox(&mut self.prefs.update_check, "Look for a new version at start")
                                .changed()
                            {
                                self.prefs.save();
                            }
                            if ui.button("Check for updates now").clicked() {
                                self.updater.check(&ctx, true);
                                self.updater.window = true;
                                ui.close();
                            }
                            ui.separator();
                            if ui.button("About RockMag Studio").clicked() {
                                self.about_open = true;
                                ui.close();
                            }
                        });

                        match &self.updater.state {
                            UpdateState::Available(rel) => {
                                if ui
                                    .link(format!("Update v{}", rel.version))
                                    .on_hover_text("Open update installer")
                                    .clicked()
                                {
                                    self.updater.window = true;
                                }
                            }
                            UpdateState::UpToDate if self.updater.manual => {
                                ui.label(
                                    egui::RichText::new("Up to date")
                                        .small()
                                        .color(egui::Color32::from_rgb(0x22, 0xc5, 0x5e)),
                                );
                            }
                            _ => {}
                        }

                        if let Some(ref info) = self.last_crash {
                            let short: String = info.lines().next().unwrap_or("").chars().take(60).collect();
                            if ui
                                .colored_label(
                                    egui::Color32::from_rgb(0xf5, 0x9e, 0x0b),
                                    format!("Recovered from crash: {short}"),
                                )
                                .on_hover_text(format!("{info}\n\nLog: {}", crash::log_path().display()))
                                .clicked()
                            {
                                self.last_crash = None;
                            }
                        }
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| match self.prefs.active_tab {
                StudioTab::Ams => {
                    if let Some(ref mut a) = self.ams {
                        if !self.ams_render_init {
                            a.set_render_info(frame);
                            self.ams_render_init = true;
                        }
                        a.ui_tab(ui);
                    }
                }
                StudioTab::Arm => {
                    if let Some(ref mut a) = self.arm {
                        a.ui_tab(ui);
                    }
                }
                StudioTab::ArmCurve => {
                    if let Some(ref mut a) = self.curve {
                        a.ui_tab(ui);
                    }
                }
                StudioTab::Tx => {
                    if let Some(ref mut a) = self.tx {
                        a.ui_tab(ui);
                    }
                }
            });

        if self.updater.window {
            let mut open = self.updater.window;
            egui::Window::new("RockMag Studio Updates")
                .open(&mut open)
                .resizable(false)
                .collapsible(false)
                .show(&ctx, |ui| {
                    let st = self.updater.state.clone();
                    match st {
                        UpdateState::Idle => {
                            ui.label("Click below to check for updates.");
                            if ui.button("Check now").clicked() {
                                self.updater.check(&ctx, true);
                            }
                        }
                        UpdateState::Checking => {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Checking for updates...");
                            });
                        }
                        UpdateState::UpToDate => {
                            ui.colored_label(
                                egui::Color32::from_rgb(0x22, 0xc5, 0x5e),
                                format!("You are running the latest version (v{}).", update::CURRENT),
                            );
                        }
                        UpdateState::Available(rel) => {
                            ui.label(format!("New version available: v{}", rel.version));
                            if !rel.notes.is_empty() {
                                egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
                                    ui.label(&rel.notes);
                                });
                            }
                            ui.horizontal(|ui| {
                                if ui.button("Download & Install").clicked() {
                                    self.updater.install(&ctx, rel.clone());
                                }
                                if ui.link("Release page").clicked() {
                                    ctx.open_url(egui::OpenUrl::new_tab(&rel.page));
                                }
                            });
                        }
                        UpdateState::Downloading => {
                            let d = self.updater.done.load(std::sync::atomic::Ordering::Relaxed);
                            let t = self.updater.total.load(std::sync::atomic::Ordering::Relaxed);
                            ui.label("Downloading update...");
                            ui.add(
                                egui::ProgressBar::new(if t > 0 { d as f32 / t as f32 } else { 0.0 })
                                    .text(format!("{} / {}", update::mb(d), update::mb(t))),
                            );
                        }
                        UpdateState::Ready(v) => {
                            ui.colored_label(
                                egui::Color32::from_rgb(0x22, 0xc5, 0x5e),
                                format!("v{v} installed!"),
                            );
                            if ui.button("Restart now").clicked() {
                                self.updater.restart_on_exit = true;
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        }
                        UpdateState::Offline(e) => {
                            ui.colored_label(egui::Color32::from_rgb(0xf5, 0x9e, 0x0b), e);
                        }
                        UpdateState::Failed(e) => {
                            ui.colored_label(
                                egui::Color32::from_rgb(0xef, 0x44, 0x44),
                                format!("Update failed: {e}"),
                            );
                        }
                    }
                });
            self.updater.window = open;
        }

        if self.about_open {
            let mut open = true;
            egui::Window::new("About RockMag Studio")
                .open(&mut open)
                .resizable(false)
                .collapsible(false)
                .show(&ctx, |ui| {
                    ui.strong(format!("RockMag Studio v{}", update::CURRENT));
                    ui.label(format!("Repository: github.com/{}", update::REPO));
                    ui.separator();
                    ui.label("Modules (Ctrl+1..4):");
                    for (idx, tab) in StudioTab::ALL.iter().enumerate() {
                        ui.label(format!("  {} — {} (Ctrl+{})", tab.label(), tab.subtitle(), idx + 1));
                    }
                });
            self.about_open = open;
        }

        if ctx.input(|i| i.viewport().close_requested()) {
            let has_unsaved = self.ams.as_ref().is_some_and(|a| a.has_unsaved());
            if has_unsaved && !self.close_confirmed {
                self.close_pending = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
        }

        if self.close_pending {
            egui::Window::new("Unsaved Changes")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.label("The AMS tab has unsaved changes. Quit anyway?");
                    ui.horizontal(|ui| {
                        if ui.button("Quit without saving").clicked() {
                            self.close_pending = false;
                            self.close_confirmed = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if ui.button("Cancel").clicked() {
                            self.close_pending = false;
                        }
                    });
                });
        }

        if let Some(sz) = ctx
            .input(|i| i.viewport().inner_rect)
            .map(|r| [r.width(), r.height()])
        {
            if sz[0] > 500.0 && sz[1] > 350.0 {
                self.prefs.win = Some(sz);
            }
        }
    }

    fn on_exit(&mut self) {
        self.prefs.save();
        if let Some(ref mut a) = self.ams {
            a.save_on_exit();
        }
        if let Some(ref mut a) = self.arm {
            a.save_on_exit();
        }
        if let Some(ref mut a) = self.curve {
            a.save_on_exit();
        }
        if let Some(ref mut a) = self.tx {
            a.save_on_exit();
        }
        if self.updater.restart_on_exit {
            update::spawn_new();
        }
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--write-icons") {
        let out_dir = PathBuf::from("crates/rockmag-studio/assets");
        if let Err(e) = std::fs::create_dir_all(&out_dir) {
            eprintln!("Failed to create assets dir: {e}");
            std::process::exit(1);
        }
        let ico = icon::ico_bytes(&[16, 32, 48, 256]);
        if let Err(e) = std::fs::write(out_dir.join("icon.ico"), &ico) {
            eprintln!("Failed to write icon.ico: {e}");
            std::process::exit(1);
        }
        eprintln!("Wrote {}", out_dir.join("icon.ico").display());
        return Ok(());
    }

    crash::install();
    update::clean_leftovers();

    let startup_path = args
        .iter()
        .skip(1)
        .filter(|a| !a.starts_with('-'))
        .find(|a| args.windows(2).all(|w| w[1] != **a || w[0] != "--tab"))
        .map(PathBuf::from);
    let tab_arg = args
        .windows(2)
        .find(|w| w[0] == "--tab")
        .and_then(|w| StudioTab::from_token(&w[1]));

    let prefs = Prefs::load();
    let win_size = prefs.win.unwrap_or([1480.0, 900.0]);

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RockMag Studio")
            .with_app_id("rockmag-studio")
            .with_inner_size(win_size)
            .with_min_inner_size([900.0, 560.0])
            .with_icon(Arc::new(egui::IconData {
                rgba: icon::rgba(256),
                width: 256,
                height: 256,
            })),
        ..Default::default()
    };

    eframe::run_native(
        "RockMag Studio",
        native_options,
        Box::new(move |cc| Ok(Box::new(RockMagStudio::new(cc, startup_path.clone(), tab_arg)))),
    )
}
