#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod crash;
mod icon;
mod prefs;
mod tab_shortcut;
mod update;

use ams_ui::AmsApp;
use arm_ui::ArmApp;
use eframe::egui;
use prefs::{GlobalTheme, Prefs, StudioTab};
use std::path::PathBuf;
use std::sync::Arc;
use tx_ui::TxApp;
use update::{State as UpdateState, Updater};

fn is_aniso_project_file(path: &std::path::Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.to_ascii_lowercase().ends_with("_anisotropy_rockmag_dependancy.json"))
}

fn tab_from_path(path: &std::path::Path) -> StudioTab {
    if is_aniso_project_file(path) {
        return StudioTab::Ams;
    }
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
        // a folder of specimens (.ams, .ran, .are, .asc) belongs to the AMS tab, not to ARM behind it
        if has_ext(&["ams", "ran", "are", "asc"]) {
            return StudioTab::Ams;
        }
        return StudioTab::Arm;
    }
    match path
        .extension()
        .and_then(|x| x.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("ams") | Some("ran") | Some("are") | Some("asc") => StudioTab::Ams,
        Some("cur" | "clw") => StudioTab::Tx,
        _ => StudioTab::Arm,
    }
}

/// The tab a single dropped file belongs to when its extension names one unambiguously. Folders are not routed from
/// here: the tabs in front know more about what a folder may hold (a GIS project, an empty folder, ...).
fn route_for_file(path: &std::path::Path) -> Option<StudioTab> {
    if is_aniso_project_file(path) {
        return Some(StudioTab::Ams);
    }
    if arm_curve_core::project::project_filename(path) {
        return Some(StudioTab::Arm);
    }
    match path
        .extension()
        .and_then(|x| x.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("ams") | Some("ran") | Some("are") | Some("asc") => Some(StudioTab::Ams),
        Some("cur") | Some("clw") => Some(StudioTab::Tx),
        Some("jr6") | Some("jra") | Some("rs3") | Some("rmg") | Some("rsy") => Some(StudioTab::Arm),
        _ => None,
    }
}

fn is_gis_ext(path: &std::path::Path) -> bool {
    matches!(
        path.extension()
            .and_then(|x| x.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("qgs" | "qgz" | "aprx" | "gpkg" | "shp" | "geojson" | "kml" | "kmz")
    )
}

#[derive(Debug, PartialEq, Eq)]
struct StartupArgs {
    paths: Vec<PathBuf>,
    tab: Option<StudioTab>,
    shot: Option<PathBuf>,
    theme: Option<GlobalTheme>,
}

fn parse_startup_args(args: &[String]) -> StartupArgs {
    let mut paths = Vec::new();
    let mut i = 1;
    while i < args.len() {
        let a = &args[i];
        if matches!(a.as_str(), "--tab" | "--shot" | "--theme") {
            i += 2;
            continue;
        }
        if !a.starts_with('-') {
            paths.push(PathBuf::from(a));
        }
        i += 1;
    }
    let tab = args
        .windows(2)
        .find(|w| w[0] == "--tab")
        .and_then(|w| StudioTab::from_token(&w[1]));
    let shot = args
        .windows(2)
        .find(|w| w[0] == "--shot")
        .map(|w| PathBuf::from(&w[1]));
    let theme = args
        .windows(2)
        .find(|w| w[0] == "--theme")
        .and_then(|w| GlobalTheme::from_token(&w[1]));
    StartupArgs { paths, tab, shot, theme }
}

struct RockMagStudio {
    prefs: Prefs,
    ams: Option<Arc<std::sync::Mutex<AmsApp>>>,
    arm: Option<ArmApp>,
    tx: Option<TxApp>,
    updater: Updater,
    close_prompt: Option<String>,
    close_confirmed: bool,
    startup_paths: Vec<PathBuf>,
    startup_target: Option<StudioTab>,
    about_open: bool,
    frames: u32,
    shot_path: Option<PathBuf>,
    last_crash: Option<String>,
    drop_notice: Option<(String, std::time::Instant)>,
    ams_render_init: bool,
}

impl RockMagStudio {
    fn new(
        cc: &eframe::CreationContext<'_>,
        startup_paths: Vec<PathBuf>,
        tab_arg: Option<StudioTab>,
        theme_arg: Option<GlobalTheme>,
        shot_path: Option<PathBuf>,
    ) -> Self {
        cc.egui_ctx
            .add_font_provider(Arc::new(egui_system_font_provider::SystemFontProvider::new()));
        Self::build(&cc.egui_ctx, startup_paths, tab_arg, theme_arg, shot_path)
    }

    /// Everything except the font provider, so headless tests can build the window on a plain [`egui::Context`].
    fn build(
        ctx: &egui::Context,
        startup_paths: Vec<PathBuf>,
        tab_arg: Option<StudioTab>,
        theme_arg: Option<GlobalTheme>,
        shot_path: Option<PathBuf>,
    ) -> Self {
        let prefs = Prefs::load();
        let startup_target = tab_arg.or_else(|| startup_paths.first().map(|p| tab_from_path(p)));
        let tab = startup_target.unwrap_or(prefs.active_tab);

        let mut s = Self {
            prefs,
            ams: None,
            arm: None,
            tx: None,
            updater: Updater::default(),
            close_prompt: None,
            close_confirmed: false,
            startup_paths,
            startup_target,
            about_open: false,
            last_crash: crash::take_unread(),
            drop_notice: None,
            ams_render_init: false,
            frames: 0,
            shot_path,
        };

        if let Some(th) = theme_arg {
            s.prefs.theme = Some(th);
        }
        if std::env::var_os("ROCKMAG_ARGV_DEBUG").is_some() {
            eprintln!("THEME prefs.theme={:?} dark_mode_before_build=see_frame0", s.prefs.theme);
        }
        s.prefs.active_tab = tab;
        // The window title names the tab in front, so several RockMag Studio windows stay tellable apart.
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
            "RockMag Studio \u{2014} {}",
            tab.label()
        )));
        s.init_tab(ctx, tab);
        if tab_arg.is_some() || startup_target.is_some() || theme_arg.is_some() {
            s.prefs.save();
        }

        if std::env::var_os("ROCKMAG_STUDIO_NO_UPDATE_CHECK").is_none() && s.prefs.update_check {
            s.updater.check(ctx, false);
        }

        s
    }

    fn startup_for(&self, tab: StudioTab) -> Option<PathBuf> {
        if self.startup_target == Some(tab) {
            self.startup_paths.first().cloned()
        } else {
            None
        }
    }

    fn startup_paths_for(&self, tab: StudioTab) -> Vec<PathBuf> {
        if self.startup_target == Some(tab) {
            self.startup_paths.clone()
        } else {
            Vec::new()
        }
    }

    fn init_tab(&mut self, ctx: &egui::Context, tab: StudioTab) {
        match tab {
            StudioTab::Ams => {
                if self.ams.is_none() {
                    let mut app = AmsApp::new_embedded(ctx, self.startup_for(StudioTab::Ams));
                    if let Some(th) = self.prefs.theme {
                        app.set_global_theme(ctx, th.is_dark());
                    }
                    self.ams = Some(Arc::new(std::sync::Mutex::new(app)));
                }
                if let Some(a) = &self.ams {
                    a.lock().unwrap_or_else(|e| e.into_inner()).apply_tab_style(ctx);
                }
            }
            StudioTab::Arm => {
                if self.arm.is_none() {
                    let paths = self.startup_paths_for(StudioTab::Arm);
                    let app = ArmApp::new_embedded(ctx, paths);
                    self.arm = Some(app);
                    if let Some(th) = self.prefs.theme {
                        if let Some(a) = self.arm.as_mut() {
                            a.set_global_theme(ctx, th.is_dark());
                        }
                    }
                }
                if let (Some(ams), Some(arm)) = (&self.ams, self.arm.as_mut()) {
                    let shared = ams.lock().unwrap_or_else(|e| e.into_inner()).aniso_project_path();
                    arm.set_shared_aniso_project(shared);
                }
                if let Some(a) = &self.arm {
                    a.apply_tab_style(ctx);
                }
            }
            StudioTab::Tx => {
                if self.tx.is_none() {
                    let app = TxApp::new_embedded(ctx, self.startup_for(StudioTab::Tx));
                    self.tx = Some(app);
                    if let Some(th) = self.prefs.theme {
                        if let Some(t) = self.tx.as_mut() {
                            t.set_global_theme(ctx, th.is_dark());
                        }
                    }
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
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
            "RockMag Studio \u{2014} {}",
            tab.label()
        )));
    }

    /// A file dropped on the window belongs to one tab; when another tab is in front it is routed there and opened
    /// instead of being ignored. Everything else (folders, unknown types, drops for the tab already in front) stays
    /// with that tab, which handles its own drops with all its extra knowledge.
    fn route_dropped_files(&mut self, ctx: &egui::Context) {
        let drops: Vec<PathBuf> = ctx
            .input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .map(|f| f.path().to_path_buf())
                    .collect()
            });
        if drops.is_empty() {
            return;
        }
        let mut routed: Vec<PathBuf> = vec![];
        let mut unsupported: Option<String> = None;
        for p in &drops {
            let Some(target) = route_for_file(p).filter(|_| p.exists()) else {
                if p.exists()
                    && !p.is_dir()
                    && !(self.prefs.active_tab == StudioTab::Ams && is_gis_ext(p))
                {
                    let name = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("file")
                        .to_string();
                    unsupported = Some(format!("Unsupported file type: {name}"));
                }
                continue;
            };
            if target == self.prefs.active_tab {
                continue; // the tab in front handles its own drops
            }
            routed.push(p.clone());
            if self.prefs.active_tab != target {
                self.switch_tab(ctx, target);
            }
            match target {
                StudioTab::Ams => {
                    if let Some(a) = &self.ams {
                        a.lock().unwrap_or_else(|e| e.into_inner()).open_dropped(ctx, p.clone());
                    }
                }
                StudioTab::Arm => {
                    if let Some(a) = self.arm.as_mut() {
                        a.open_paths(vec![p.clone()]);
                    }
                }
                StudioTab::Tx => {
                    if let Some(a) = self.tx.as_mut() {
                        a.open_dropped(p.clone());
                    }
                }
            }
        }
        if !routed.is_empty() {
            self.drop_notice = None;
            ctx.input_mut(|i| {
                i.raw
                    .dropped_files
                    .retain(|f| !routed.contains(&f.path().to_path_buf()))
            });
        } else if let Some(msg) = unsupported {
            self.drop_notice = Some((msg, std::time::Instant::now() + std::time::Duration::from_secs(4)));
        }
    }
}

impl eframe::App for RockMagStudio {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if !self.ams_render_init {
            if let Some(ref a) = self.ams {
                a.lock().unwrap_or_else(|e| e.into_inner()).set_render_info(frame);
                self.ams_render_init = true;
            }
        }
        self.frame_body(ui, Some(frame));
    }

    fn on_exit(&mut self) {
        self.prefs.save();
        if let Some(ref a) = self.ams {
            a.lock().unwrap_or_else(|e| e.into_inner()).save_on_exit();
        }
        if let Some(ref mut a) = self.arm {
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

impl RockMagStudio {
    /// One frame of the whole window. `frame` is `None` in headless tests, which then simply get no GPU summary.
    /// The Theme menu action: remember the choice and push it into every tab that exists now. Tabs created
    /// later pick it up in init_tab; each tab's own toggle keeps working for single-tab changes.
    fn apply_global_theme(&mut self, ctx: &egui::Context, dark: bool) {
        self.prefs.theme = Some(if dark { GlobalTheme::Dark } else { GlobalTheme::Light });
        self.prefs.save();
        if let Some(a) = &self.ams {
            a.lock().unwrap_or_else(|e| e.into_inner()).set_global_theme(ctx, dark);
        }
        if let Some(r) = self.arm.as_mut() {
            r.set_global_theme(ctx, dark);
        }
        if let Some(t) = self.tx.as_mut() {
            t.set_global_theme(ctx, dark);
        }
    }

    fn frame_body(&mut self, ui: &mut egui::Ui, frame: Option<&mut eframe::Frame>) {
        let ctx = ui.ctx().clone();

        // --shot <file.png>: after a few settled frames, write the window picture out and close.
        if self.shot_path.is_some() {
            // Keep painting until the shot frame lands; an idle window may not repaint on its own.
            ctx.request_repaint();
        }
        self.frames += 1;
        if self.frames == 2 {
            if let Some(w) = std::env::var("ROCKMAG_QA_WINDOW").ok().filter(|w| !w.is_empty()) {
                if let Some(a) = &self.ams { a.lock().unwrap_or_else(|e| e.into_inner()).qa_open(&w); }
            }
        }

        // Tooltips (the circled-i explanations) appear the moment the pointer is over their target,
        // also while it still moves. egui's default is a 0.5 s delay with "only when still", which
        // under event-driven repaints reads as *never*: a parked pointer generates no frames, so the
        // delay never elapses on one. AMS forced this from its own frame_body; make it app-wide so
        // every tab behaves the same way from the very first frame.
        if ctx.global_style().interaction.tooltip_delay != 0.0
            || ctx.global_style().interaction.show_tooltips_only_when_still
        {
            ctx.all_styles_mut(|st| {
                st.interaction.tooltip_delay = 0.0;
                st.interaction.show_tooltips_only_when_still = false;
            });
        }
        // The first frames run before winit reports the monitor scale, which leaves the opening
        // layout (and the stashed info-button rects) mis-scaled on hidpi desktops. Keep repainting
        // for the first ~24 frames so the geometry settles while the window is still alive instead
        // of freezing into idle with a stale interaction layer.
        if self.frames < 24 {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
        let shot_at = std::env::var("ROCKMAG_SHOT_AT").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(3).max(1);
        if self.frames == shot_at.max(1) {
            if let Some(p) = self.shot_path.take() {
                let c = ctx.clone();
                ctx.request_screenshot(move |img| {
                    match save_shot_png(&p, &img) {
                        Ok(()) => eprintln!("Wrote shot: {}", p.display()),
                        Err(e) => eprintln!("Shot failed: {e}"),
                    }
                    c.send_viewport_cmd(egui::ViewportCommand::Close);
                });
            }
        }

        if let Some(reverse) = tab_shortcut::consume(&ctx) {
            let index = StudioTab::ALL.iter().position(|tab| *tab == self.prefs.active_tab).unwrap_or(0);
            let next = if reverse { (index + StudioTab::ALL.len() - 1) % StudioTab::ALL.len() } else { (index + 1) % StudioTab::ALL.len() };
            self.switch_tab(&ctx, StudioTab::ALL[next]);
        }
        // Ctrl+1..3 are held back while a widget has keyboard focus.
        if !ctx.egui_wants_keyboard_input() {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Num1)) {
                self.switch_tab(&ctx, StudioTab::Ams);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Num2)) {
                self.switch_tab(&ctx, StudioTab::Arm);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Num3)) {
                self.switch_tab(&ctx, StudioTab::Tx);
            }
        }

        // A dropped file that belongs to another tab is routed there instead of being ignored.
        self.route_dropped_files(&ctx);

        self.updater.poll(&ctx, self.prefs.update_check);

        let active = self.prefs.active_tab;
        let visuals = ctx.global_style().visuals.clone();
        let bar_bg = if visuals.dark_mode {
            egui::Color32::from_rgb(0x13, 0x16, 0x1b)
        } else {
            egui::Color32::from_rgb(0xeb, 0xee, 0xf2)
        };
        let sheet_bg = visuals.panel_fill;
        // Chrome accent: the suite's own blue in whichever theme the window is in. It used to be the front
        // tab's selection colour, so the sheet-bar underline jumped between three blues when switching tabs.
        let accent = if visuals.dark_mode {
            egui::Color32::from_rgb(106, 160, 255)
        } else {
            egui::Color32::from_rgb(59, 130, 246)
        };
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
                                .checkbox(&mut self.prefs.update_check, "Install updates automatically at startup")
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

                        ui.menu_button("Theme", |ui| {
                            ui.label("Apply this theme to every tab at once:");
                            ui.separator();
                            if ui
                                .button("Light")
                                .on_hover_text("Light colours in the AMS, ARM, ARM Curve and TX tabs. The choice is remembered; tabs opened later start in it. Each tab keeps its own light/dark toggle for single-tab changes.")
                                .clicked()
                            {
                                self.apply_global_theme(&ctx, false);
                                ui.close();
                            }
                            if ui
                                .button("Dark")
                                .on_hover_text("Dark colours in every tab, remembered the same way as Light.")
                                .clicked()
                            {
                                self.apply_global_theme(&ctx, true);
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
                            UpdateState::Downloading | UpdateState::Ready(_) | UpdateState::Failed(_) => {
                                let label = match &self.updater.state {
                                    UpdateState::Ready(_) => "Restart to finish update",
                                    UpdateState::Downloading => "Updating…",
                                    _ => "Update failed",
                                };
                                if ui.link(label).clicked() {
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

                        if let Some((msg, expires)) = self.drop_notice.clone() {
                            if std::time::Instant::now() >= expires {
                                self.drop_notice = None;
                            } else if ui
                                .colored_label(
                                    egui::Color32::from_rgb(0xf5, 0x9e, 0x0b),
                                    msg,
                                )
                                .on_hover_text("Supported files: .ams, .ran, .are, .asc, .jr6, .jra, .rs3, .rmg, .rsy, .cur, .clw (or folders). Click to dismiss.")
                                .clicked()
                            {
                                self.drop_notice = None;
                            }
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
                    if let Some(a) = self.ams.clone() {
                        if !self.ams_render_init {
                            if let Some(f) = frame {
                                a.lock().unwrap_or_else(|e| e.into_inner()).set_render_info(f);
                                self.ams_render_init = true;
                            }
                        }
                        AmsApp::ui_tab_shared(&a, ui);
                    }
                }
                StudioTab::Arm => {
                    if let Some(ref mut a) = self.arm {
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
                                    if std::env::var_os("ROCKMAG_HEADLESS_AUDIT").is_none() {
                                        ctx.open_url(egui::OpenUrl::new_tab(&rel.page));
                                    }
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
                            ui.label("The new version will run next time you open RockMag Studio.");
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
                    ui.label("Modules (Ctrl+1..3):");
                    ui.label("Cycle modules: Ctrl+Tab / Ctrl+Shift+Tab");
                    for (idx, tab) in StudioTab::ALL.iter().enumerate() {
                        ui.label(format!("  {} — {} (Ctrl+{})", tab.label(), tab.subtitle(), idx + 1));
                    }
                });
            self.about_open = open;
        }

        if ctx.input(|i| i.viewport().close_requested()) && !self.close_confirmed {
            // every tab that keeps edits in memory until they are saved is asked about, not just AMS
            let mut tabs: Vec<String> = vec![];
            if self.ams.as_ref().is_some_and(|a| a.lock().unwrap_or_else(|e| e.into_inner()).has_unsaved()) {
                tabs.push("Anisotropy".to_string());
            }
            if self.arm.as_ref().is_some_and(|a| a.has_unsaved()) {
                tabs.push("ARM".to_string());
            }
            if !tabs.is_empty() {
                let names = if tabs.len() == 1 {
                    tabs[0].clone()
                } else {
                    format!("{} and {}", tabs[0], tabs[1])
                };
                self.close_prompt = Some(format!(
                    "The {names} tab{} unsaved changes. Quit anyway?",
                    if tabs.len() == 1 { " has" } else { "s have" }
                ));
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
        }

        if let Some(prompt) = self.close_prompt.clone() {
            egui::Window::new("Unsaved Changes")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.label(prompt);
                    ui.horizontal(|ui| {
                        if ui.button("Quit without saving").clicked() {
                            self.close_prompt = None;
                            self.close_confirmed = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if ui.button("Cancel").clicked() {
                            self.close_prompt = None;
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
}

/// `--shot <file.png>`: write the current window picture to a PNG file (the image crate is already a dependency).
fn save_shot_png(path: &std::path::Path, img: &egui::ColorImage) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(img.pixels.len() * 4);
    for c in &img.pixels {
        buf.extend_from_slice(&c.to_array());
    }
    let r = image::RgbaImage::from_raw(
        img.width() as u32,
        img.height() as u32,
        buf,
    )
    .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "image size does not match the pixels"))?;
    r.save(path)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    if std::env::var_os("ROCKMAG_ARGV_DEBUG").is_some() {
        eprintln!("ARGV {args:?} CONFIG_DIR={:?}", crate::prefs::config_dir());
    }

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

    let StartupArgs {
        paths: startup_paths,
        tab: tab_arg,
        shot: shot_path,
        theme: theme_arg,
    } = parse_startup_args(&args);

    let prefs = Prefs::load();
    let win_size = prefs.win.unwrap_or([1480.0, 900.0]);

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RockMag Studio")
            .with_app_id("rockmag-studio")
            .with_inner_size(win_size)
            .with_min_inner_size([900.0, 600.0])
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
        Box::new(move |cc| {
            Ok(Box::new(RockMagStudio::new(
                cc,
                startup_paths.clone(),
                tab_arg,
                theme_arg,
                shot_path.clone(),
            )))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use arm_ui::app::Mode as ArmMode;

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rockmag_shell_test_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// The two tests below set process-wide environment variables; this keeps them from racing each other.
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[derive(Debug)]
    struct FakeDrop(PathBuf);

    impl egui::DroppedFile for FakeDrop {
        fn path(&self) -> &std::path::Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            std::fs::read(&self.0).map_err(|e| e.to_string())
        }
    }

    #[test]
    fn tab_from_path_routes_files() {
        let t = tmp_dir("files");
        let mk = |name: &str| {
            let p = t.join(name);
            std::fs::write(&p, b"x").unwrap();
            p
        };
        assert_eq!(tab_from_path(&mk("a.ams")), StudioTab::Ams);
        assert_eq!(tab_from_path(&mk("a.ran")), StudioTab::Ams);
        assert_eq!(tab_from_path(&mk("a.are")), StudioTab::Ams);
        assert_eq!(tab_from_path(&mk("a.asc")), StudioTab::Ams);
        assert_eq!(route_for_file(&mk("b.are")), Some(StudioTab::Ams));
        assert_eq!(route_for_file(&mk("b.asc")), Some(StudioTab::Ams));
        assert_eq!(tab_from_path(&mk("a.cur")), StudioTab::Tx);
        assert_eq!(tab_from_path(&mk("a.clw")), StudioTab::Tx);
        assert_eq!(tab_from_path(&mk("a.rmg")), StudioTab::Arm);
        assert_eq!(tab_from_path(&mk("a.rsy")), StudioTab::Arm);
        assert_eq!(tab_from_path(&mk("a.jr6")), StudioTab::Arm);
        assert_eq!(tab_from_path(&mk("notes.txt")), StudioTab::Arm);
    }

    #[test]
    fn tab_from_path_routes_folders() {
        let t = tmp_dir("dirs");
        let ams = t.join("ams_only");
        std::fs::create_dir_all(&ams).unwrap();
        std::fs::write(ams.join("S1_use.ams"), b"x").unwrap();
        assert_eq!(tab_from_path(&ams), StudioTab::Ams);

        let both = t.join("mixed_tx_ams");
        std::fs::create_dir_all(&both).unwrap();
        std::fs::write(both.join("R1.cur"), b"x").unwrap();
        std::fs::write(both.join("S1_use.ams"), b"x").unwrap();
        assert_eq!(tab_from_path(&both), StudioTab::Tx); // TX evidence still wins, as before

        let jr = t.join("jr_only");
        std::fs::create_dir_all(&jr).unwrap();
        std::fs::write(jr.join("demo.jr6"), b"x").unwrap();
        assert_eq!(tab_from_path(&jr), StudioTab::Arm);

        let empty = t.join("empty_dir");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(tab_from_path(&empty), StudioTab::Arm);
    }

    #[test]
    fn route_for_drop_is_conservative() {
        assert_eq!(route_for_file(std::path::Path::new("x/one.ams")), Some(StudioTab::Ams));
        assert_eq!(route_for_file(std::path::Path::new("x/one.CUR")), Some(StudioTab::Tx));
        assert_eq!(route_for_file(std::path::Path::new("x/one.rmg")), Some(StudioTab::Arm));
        assert_eq!(route_for_file(std::path::Path::new("x/one.jra")), Some(StudioTab::Arm));
        assert_eq!(route_for_file(std::path::Path::new("x/map.qgs")), None);
        assert_eq!(route_for_file(std::path::Path::new("x/readme.txt")), None);
    }

    #[test]
    fn crash_marker_round_trip() {
        let d = tmp_dir("crash");
        let _ = std::fs::remove_file(d.join("crash.last"));
        assert_eq!(crate::crash::take_unread_from(&d), None);
        crate::crash::write_marker(&d, "boom (at src/main.rs:1)");
        assert_eq!(
            crate::crash::take_unread_from(&d).as_deref(),
            Some("boom (at src/main.rs:1)")
        );
        // read once, gone after
        assert_eq!(crate::crash::take_unread_from(&d), None);
    }

    fn frame_events_w(
        app: &mut RockMagStudio,
        ctx: &egui::Context,
        time: f64,
        events: Vec<egui::Event>,
        w: f32,
    ) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(w, 900.0))),
            time: Some(time),
            focused: true,
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| app.frame_body(ui, None));
        out.textures_delta.clear();
        out
    }

    fn headless_frame(app: &mut RockMagStudio, ctx: &egui::Context, time: f64) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1480.0, 900.0),
            )),
            time: Some(time),
            focused: true,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| app.frame_body(ui, None));
        out.textures_delta.clear();
    }

    fn frame_events(app: &mut RockMagStudio, ctx: &egui::Context, time: f64, events: Vec<egui::Event>) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1480.0, 900.0),
            )),
            time: Some(time),
            focused: true,
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| app.frame_body(ui, None));
        out.textures_delta.clear();
        out
    }

    /// Row rects of every galley text containing `needle`, recursing through Shape::Vec.
    fn find_text_rects(out: &egui::FullOutput, needle: &str) -> Vec<egui::Rect> {
        let mut hits = Vec::new();
        fn walk(shapes: &[&egui::Shape], needle: &str, hits: &mut Vec<egui::Rect>) {
            for s in shapes {
                match s {
                    egui::Shape::Vec(v) => {
                        let refs: Vec<&egui::Shape> = v.iter().collect();
                        walk(&refs, needle, hits);
                    }
                    egui::Shape::Text(t) => {
                        if !t.galley.text().contains(needle) {
                            continue;
                        }
                        for row in &t.galley.rows {
                            let origin = egui::pos2(t.pos.x + row.pos.x, t.pos.y);
                            hits.push(egui::Rect::from_min_size(
                                origin,
                                egui::vec2(t.galley.size().x.max(row.size.x), row.size.y),
                            ));
                        }
                    }
                    _ => {}
                }
            }
        }
        let refs: Vec<&egui::Shape> = out.shapes.iter().map(|cs| &cs.shape).collect();
        walk(&refs, needle, &mut hits);
        hits
    }

    /// Every text galley painted in a frame, as strings (for the audit walker's row discovery).
    fn all_texts(out: &egui::FullOutput) -> Vec<String> {
        let mut got = Vec::new();
        fn walk(shapes: &[&egui::Shape], got: &mut Vec<String>) {
            for s in shapes {
                match s {
                    egui::Shape::Vec(v) => {
                        let refs: Vec<&egui::Shape> = v.iter().collect();
                        walk(&refs, got);
                    }
                    egui::Shape::Text(t) => got.push(t.galley.text().to_string()),
                    _ => {}
                }
            }
        }
        let refs: Vec<&egui::Shape> = out.shapes.iter().map(|cs| &cs.shape).collect();
        walk(&refs, &mut got);
        got
    }

    fn click_at_w(app: &mut RockMagStudio, ctx: &egui::Context, clock: &mut f64, pos: egui::Pos2, w: f32) {
        *clock += 0.05;
        frame_events_w(app, ctx, *clock, vec![egui::Event::PointerMoved(pos)], w);
        *clock += 0.05;
        frame_events_w(
            app,
            ctx,
            *clock,
            vec![egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }],
            w,
        );
        *clock += 0.05;
        frame_events_w(
            app,
            ctx,
            *clock,
            vec![egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }],
            w,
        );
    }

    fn click_at(app: &mut RockMagStudio, ctx: &egui::Context, clock: &mut f64, pos: egui::Pos2) {
        *clock += 0.05;
        frame_events(app, ctx, *clock, vec![egui::Event::PointerMoved(pos)]);
        *clock += 0.05;
        frame_events(
            app,
            ctx,
            *clock,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        *clock += 0.05;
        frame_events(
            app,
            ctx,
            *clock,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        *clock += 0.05;
    }

    /// The shortcut lists left the menu-bar circled-i (gone) for each tab's Help menu in the top
    /// left bar: opening Help must paint the shortcut rows on every tab.
    #[test]
    fn help_menu_lists_shortcuts_on_every_tab() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut clock = 0.1f64;
        std::env::set_var("ROCKMAG_STUDIO_NO_UPDATE_CHECK", "1");
        std::env::set_var("XDG_CONFIG_HOME", &tmp_dir("cfg_help_menu"));
        let ctx = egui::Context::default();
        let mut app = RockMagStudio::build(&ctx, Vec::new(), None, None, None);
        for tab in StudioTab::ALL.iter() {
            app.switch_tab(&ctx, *tab);
            for _ in 0..6 {
                clock += 0.05;
                frame_events(&mut app, &ctx, clock, vec![]);
            }
            let out = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
            let h = find_text_rects(&out, "Help")
                .first()
                .copied()
                .unwrap_or_else(|| panic!("{tab:?} menu bar has no Help button"));
            click_at(&mut app, &ctx, &mut clock, h.center());
            let out_open = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
            assert!(
                !find_text_rects(&out_open, "Switch tabs:").is_empty(),
                "{tab:?} Help menu does not list the shortcuts"
            );
        }
    }

    fn copy_tree(src: &std::path::Path, dst: &std::path::Path) {
        if let Ok(entries) = std::fs::read_dir(src) {
            for e in entries.flatten() {
                let (s, d) = (e.path(), dst.join(e.file_name()));
                if s.is_dir() {
                    let _ = std::fs::create_dir_all(&d);
                    copy_tree(&s, &d);
                } else {
                    let _ = std::fs::copy(&s, &d);
                }
            }
        }
    }

    /// One frame carrying move+press+release: enough for menus and rows, and three times
    /// cheaper than click_at's warm-up press pattern when walking ~100 rows.
    fn tap(app: &mut RockMagStudio, ctx: &egui::Context, clock: &mut f64, pos: egui::Pos2) -> egui::FullOutput {
        frame_events(
            app,
            ctx,
            {
                *clock += 0.05;
                *clock
            },
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
            ],
        )
    }

    /// THE AUDIT WALKER: on every tab, open every menu and click every row it paints.
    /// Rows are discovered from the frame (not hardcoded), so a menu that grows or shrinks
    /// without anyone touching this test still gets walked; rows with a known outcome get
    /// asserted, every other row is checked for safety (frame renders, no panic).
    /// No native window over anyone's desktop from an audit walk: block both fdialog types and
    /// set the env the raw rfd call sites check, so a suite can never leak a file dialog.
    fn block_all_desktop_dialogs() {
        std::env::set_var("ROCKMAG_HEADLESS_AUDIT", "1");
        ams_ui::fdialog::block_dialogs(true);
        arm_ui::fdialog::block_dialogs(true);
    }

    fn audit_one_tab(tab: StudioTab, min_rows: usize) {
        block_all_desktop_dialogs();
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut clock = 0.1f64;
        std::env::set_var("ROCKMAG_STUDIO_NO_UPDATE_CHECK", "1");
        // own config copy per run: a killed audit once clobbered state.txt with an empty session
        let cfg = format!("/tmp/rockmag-ui-qa/cfg-audit-{}", std::process::id());
        let _ = std::fs::remove_dir_all(&cfg);
        copy_tree(std::path::Path::new("/tmp/rockmag-ui-qa/cfg13-light"), std::path::Path::new(&cfg));
        std::env::set_var("XDG_CONFIG_HOME", &cfg);
        std::env::set_var("ROCKMAG_HEADLESS_AUDIT", "1"); // no file-manager windows over the user's desktop
        let ctx = egui::Context::default();
        let mut app = RockMagStudio::build(&ctx, Vec::new(), None, None, None);
        // row label -> a text that must appear once the row has done its job
        let openers: &[(&str, &str)] = &[
            ("Recombine Split AMS Files ...", "Recombine"),
            ("Data Table", "Specimens"),
            // (Out-of-Phase has no always-drawn text marker: its phase label lives inside the
            // Owens window; ams-ui's selftest covers Action::Phase(true) at unit level.)
        ];
        let mut walked = 0usize;
        for tab2 in [tab].iter() {
            let tab = *tab2;
            app.switch_tab(&ctx, tab);
            for _ in 0..6 {
                clock += 0.05;
                frame_events(&mut app, &ctx, clock, vec![]);
            }
            let closed = all_texts(&frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]));
            for menu in ["File", "Edit", "Graphics", "View", "GIS", "Analysis", "Tools", "Auxiliary", "Settings", "Help"] {
                let base = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
                let Some(btn) = find_text_rects(&base, menu).first().copied() else { continue };
                tap(&mut app, &ctx, &mut clock, btn.center());
                let open = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
                // row discovery from this one open frame; then each row is re-found after a
                // fresh open, because clicking a row closes the menu and stale rects would hit junk.
                let closed_set: std::collections::HashSet<String> = closed.iter().cloned().collect();
                let rows: Vec<String> = {
                    let mut seen = std::collections::HashSet::new();
                    let mut v = Vec::new();
                    for s in all_texts(&open) {
                        if s.len() > 1 && !closed_set.contains(s.as_str()) && s != menu && !s.starts_with("loading photos") && seen.insert(s.clone()) {
                            v.push(s);
                        }
                    }
                    v
                };
                // discovery left the menu open; close it so each row's fresh open is a real open
                tap(&mut app, &ctx, &mut clock, egui::pos2(5.0, 900.0));
                let mut clicked_this_menu = 0usize;
                for row in rows {
                    // rows hang below their menu button inside a narrow column; status-bar and
                    // message texts live elsewhere on screen and must not be walked as rows
                    let in_popup = |r: &egui::Rect| {
                        r.center().y > btn.center().y
                            && r.max.y < btn.min.y + 700.0
                            && r.min.x > btn.min.x - 10.0
                            && r.min.x < btn.min.x + 420.0
                    };
                    if find_text_rects(&open, &row).first().map_or(true, |r| !in_popup(r)) {
                        continue; // not part of this popup
                    }
                    tap(&mut app, &ctx, &mut clock, btn.center());
                    let re = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
                    let Some(r) = find_text_rects(&re, &row).first().copied() else { continue };
                    tap(&mut app, &ctx, &mut clock, r.center());
                    frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
                    // rows that unload the document mid-walk (File > Close / Exit) would leave every
                    // later gated row disabled: rebuild the session right after them
                    if matches!(row.as_str(), "Close Current Data File(s)" | "Exit Program") {
                        app = RockMagStudio::build(&ctx, Vec::new(), None, None, None);
                        app.switch_tab(&ctx, tab);
                        for _ in 0..14 {
                            clock += 0.05;
                            frame_events(&mut app, &ctx, clock, vec![]);
                        }
                    }
                    // queued Actions run at the start of a frame: two settle frames before asserting
                    let after = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
                    clicked_this_menu += 1;
                    for (lbl, marker) in openers {
                        if row.contains(lbl) {
                            assert!(
                                !find_text_rects(&after, marker).is_empty(),
                                "{tab:?} > {menu} > {row}: expected {marker:?} on screen"
                            );
                        }
                    }
                }
                walked += clicked_this_menu;
                // leave the menu closed for the next one
                tap(&mut app, &ctx, &mut clock, egui::pos2(5.0, 900.0));
            }
        }
        assert!(walked >= min_rows, "{tab:?} audit walker only walked {walked} menu rows (census says more)");
    }

    #[test]
    fn audit_ams_menu_rows() { audit_one_tab(StudioTab::Ams, 40); }
    #[test]
    fn audit_arm_menu_rows() { audit_one_tab(StudioTab::Arm, 15); }
    #[test]
    fn audit_tx_menu_rows() { audit_one_tab(StudioTab::Tx, 8); }

    /// The shell's own menus (Settings / Theme on the right of the menu bar) are options too:
    /// walk them like the tab menus; every row is discovered from the painted frame.
    #[test]
    fn audit_shell_settings_and_theme_rows() {
        block_all_desktop_dialogs();
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut clock = 0.1f64;
        std::env::set_var("ROCKMAG_STUDIO_NO_UPDATE_CHECK", "1");
        let cfg = format!("/tmp/rockmag-ui-qa/cfg-shell-audit-{}", std::process::id());
        let _ = std::fs::remove_dir_all(&cfg);
        copy_tree(std::path::Path::new("/tmp/rockmag-ui-qa/cfg13-light"), std::path::Path::new(&cfg));
        std::env::set_var("XDG_CONFIG_HOME", &cfg);
        std::env::set_var("ROCKMAG_HEADLESS_AUDIT", "1");
        let ctx = egui::Context::default();
        let mut app = RockMagStudio::build(&ctx, Vec::new(), None, None, None);
        for _ in 0..8 { clock += 0.05; frame_events(&mut app, &ctx, clock, vec![]); }
        let mut walked = 0usize;
        for menu in ["Settings", "Theme"] {
            let base = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
            let Some(btn) = find_text_rects(&base, menu).first().copied() else { panic!("shell bar has no {menu} button") };
            tap(&mut app, &ctx, &mut clock, btn.center());
            let open = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
            let closed_set: std::collections::HashSet<String> = all_texts(&base).into_iter().collect();
            let rows: Vec<String> = {
                let mut seen = std::collections::HashSet::new();
                let mut v = Vec::new();
                for s in all_texts(&open) {
                    if s.len() > 1 && !closed_set.contains(s.as_str()) && s != menu && !s.starts_with("loading photos") && seen.insert(s.clone()) {
                        v.push(s);
                    }
                }
                v
            };
            tap(&mut app, &ctx, &mut clock, egui::pos2(5.0, 900.0)); // close the discovery popup
            for row in rows {
                let re = { 
                    tap(&mut app, &ctx, &mut clock, btn.center());
                    frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![])
                };
                let Some(r) = find_text_rects(&re, &row).first().copied() else { continue };
                if r.center().y < btn.center().y || r.min.x > btn.max.x + 420.0 { continue }
                tap(&mut app, &ctx, &mut clock, r.center());
                let after = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
                walked += 1;
                assert!(!after.shapes.is_empty(), "shell > {menu} > {row}: frame went blank");
            }
        }
        // Theme was toggled by the walk: put it back to dark so later tests are not surprised
        let base = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
        if let Some(btn) = find_text_rects(&base, "Theme").first().copied() {
            tap(&mut app, &ctx, &mut clock, btn.center());
            let open = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
            if let Some(r) = find_text_rects(&open, "Dark").first().copied() {
                tap(&mut app, &ctx, &mut clock, r.center());
                frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
            }
        }
        assert!(walked >= 4, "shell walk only hit {walked} rows (Settings+Theme should offer more)");
    }

    /// Same click at a HiDPI scale factor, where stashed rects used to land off-screen.
    #[test]
    fn tx_help_menu_click_at_hidpi_scale() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut clock = 0.1f64;
        std::env::set_var("ROCKMAG_STUDIO_NO_UPDATE_CHECK", "1");
        std::env::set_var("XDG_CONFIG_HOME", &tmp_dir("cfg_help_hidpi"));
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(2.0);
        let mut app = RockMagStudio::build(&ctx, Vec::new(), None, None, None);
        app.switch_tab(&ctx, StudioTab::Tx);
        for _ in 0..8 {
            clock += 0.05;
            frame_events(&mut app, &ctx, clock, vec![]);
        }
        let out = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
        let h = find_text_rects(&out, "Help").first().copied().expect("no Help at hidpi");
        click_at(&mut app, &ctx, &mut clock, h.center());
        let out_open = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
        assert!(
            !find_text_rects(&out_open, "Switch tabs:").is_empty(),
            "hidpi Help click did not open the TX shortcut list"
        );
    }

    /// A press and release landing inside one frame must still open the menu.
    #[test]
    fn tx_help_menu_single_frame_press_release() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut clock = 0.1f64;
        std::env::set_var("ROCKMAG_STUDIO_NO_UPDATE_CHECK", "1");
        std::env::set_var("XDG_CONFIG_HOME", &tmp_dir("cfg_help_samfr"));
        let ctx = egui::Context::default();
        let mut app = RockMagStudio::build(&ctx, Vec::new(), None, None, None);
        app.switch_tab(&ctx, StudioTab::Tx);
        frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
        let out = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
        let h = find_text_rects(&out, "Help").first().copied().expect("no Help");
        let pos = h.center();
        frame_events(
            &mut app,
            &ctx,
            { clock += 0.05; clock },
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
            ],
        );
        let out_open = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
        assert!(
            !find_text_rects(&out_open, "Switch tabs:").is_empty(),
            "single-frame press/release did not open the TX shortcut list"
        );
    }

    /// Builds a self-contained synthetic `.cur` file under `tmp_dir` so TX probe tests work without local user datasets.
    fn synthetic_cur_fixture(tag: &str) -> PathBuf {
        let p = tmp_dir(tag).join("SYN26AA001_TX/SYN26AA001_TX_raw/SYN26AA001-1H1.cur");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let mut s = String::from("TEMP TSUSC CSUSC NSUSC BULKS FERRT FERRB TIME\n");
        for i in 0..=20 {
            let t = 25.0 + (675.0 * i as f64) / 20.0;
            let row = format!("{:<6}{:<9.4}{:<10.4}{:<6.1}{}{:>7.1}\n", t, t * 0.5, 1000.0 / (t + 273.15), 0.0_f64, " ".repeat(30), t);
            s.push_str(&row);
        }
        std::fs::write(&p, s).unwrap();
        p
    }

    /// The status glyph beside EMPTY-HOLDER CORRECTION must win hover and click at its own position
    /// (tooltip on hover, detail menu on click, card NOT collapsed) and must sit on the title row.
    #[test]
    fn tx_corr_status_glyph_hover_click_and_row_alignment() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut clock = 0.1f64;
        std::env::set_var("ROCKMAG_STUDIO_NO_UPDATE_CHECK", "1");
        std::env::set_var(
            "XDG_CONFIG_HOME",
            &tmp_dir("cfg_corr_glyph"),
        );
        let probe_file = synthetic_cur_fixture("tx_probe_glyph");
        let startup = vec![probe_file];
        let ctx = egui::Context::default();
        if std::env::var("ROCKMAG_TEST_PPP").as_deref().map(|v| v == "2").unwrap_or(false) {
            ctx.set_pixels_per_point(2.0);
        }
        let mut app = RockMagStudio::build(&ctx, startup, Some(StudioTab::Tx), None, None);
        for _ in 0..8 {
            frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
        }
        // Instant-tooltip guarantee: the override runs from frame one on every tab.
        assert_eq!(
            ctx.global_style().interaction.tooltip_delay,
            0.0,
            "tooltip delay must be zeroed app-wide"
        );
        assert!(
            !ctx.global_style().interaction.show_tooltips_only_when_still,
            "tooltips must show while moving/still alike"
        );

        let (glyph, title, _h0, _c0, _o0) =
            tx_ui::inspector::corr_glyph_probe().expect("the corr status glyph stashed no probe");
        let dy = (glyph.center().y - title.center().y).abs();
        assert!(
            dy <= 2.0,
            "status glyph sags {dy:?} pt off the title row: glyph {glyph:?} vs title {title:?}"
        );

        let pos = glyph.center();
        frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![egui::Event::PointerMoved(pos)]);
        let hovered = tx_ui::inspector::corr_glyph_probe()
            .expect("probe gone")
            .2;
        assert!(hovered, "status glyph did not win hover at its own rect {glyph:?}");

        frame_events(&mut app, &ctx, { clock += 0.05; clock },
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
            ]);
        frame_events(&mut app, &ctx, { clock += 0.05; clock },
            vec![egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
        let (clicked, open0) = {
            let pr = tx_ui::inspector::corr_glyph_probe().expect("probe gone");
            (pr.3, pr.4)
        };
        assert!(clicked, "status glyph did not see the click at its own rect {glyph:?}");

        // The whole-header toggle must still collapse/expand: click the title text itself.
        let title_pos = title.center();
        frame_events(&mut app, &ctx, { clock += 0.05; clock },
            vec![egui::Event::PointerMoved(title_pos)]);
        frame_events(&mut app, &ctx, { clock += 0.05; clock },
            vec![
                egui::Event::PointerMoved(title_pos),
                egui::Event::PointerButton { pos: title_pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
            ]);
        frame_events(&mut app, &ctx, { clock += 0.05; clock },
            vec![egui::Event::PointerButton { pos: title_pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
        // Let one more frame paint so the probe reports the post-click open state.
        frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
        let open1 = tx_ui::inspector::corr_glyph_probe()
            .expect("probe gone")
            .4;
        assert_ne!(open0, open1, "whole-header click on the title did not flip the card ({open0} -> {open1})");
    }

    /// Probe E: all four tabs at pp=2 - is the dead click TX-specific or a MenuBar-wide hidpi bug?
    #[test]
    fn info_menu_click_all_tabs_at_hidpi() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut clock = 0.1f64;
        std::env::set_var("ROCKMAG_STUDIO_NO_UPDATE_CHECK", "1");
        std::env::set_var("XDG_CONFIG_HOME", &tmp_dir("cfg_info_hidpi_all"));
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(2.0);
        let mut app = RockMagStudio::build(&ctx, Vec::new(), None, None, None);
        for tab in StudioTab::ALL.iter() {
            app.switch_tab(&ctx, *tab);
            for _ in 0..8 {
                clock += 0.05;
                frame_events(&mut app, &ctx, clock, vec![]);
            }
            let out = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
            let h = find_text_rects(&out, "Help")
                .first()
                .copied()
                .unwrap_or_else(|| panic!("{tab:?} has no Help button at hidpi"));
            click_at(&mut app, &ctx, &mut clock, h.center());
            let out_open = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
            assert!(
                !find_text_rects(&out_open, "Switch tabs:").is_empty(),
                "{tab:?} Help menu did not open at hidpi"
            );
        }
    }

    /// Probe F/G: does the dead click survive settle frames at pp=2, and does their window width
    /// reproduce it at pp=1 (3840x2160 screen rect)?
    fn probe_frame(app: &mut RockMagStudio, ctx: &egui::Context, time: f64, events: Vec<egui::Event>, w: f32) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(w, 900.0))),
            time: Some(time),
            focused: true,
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| app.frame_body(ui, None));
        out.textures_delta.clear();
    }

    #[test]
    fn tx_info_settles_and_wide_screen() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("ROCKMAG_STUDIO_NO_UPDATE_CHECK", "1");
        for (tag, pp, w) in [("pp2-settled", 2.0f32, 1480.0f32), ("pp1-wide-3840", 1.0, 3840.0)] {
            let mut clock = 0.1f64;
            std::env::set_var("XDG_CONFIG_HOME", &tmp_dir(&format!("cfg_probe_fg_{tag}")));
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(pp);
            let startup = vec![synthetic_cur_fixture(&format!("tx_probe_fg_{tag}"))];
            let mut app = RockMagStudio::build(&ctx, startup, Some(StudioTab::Tx), None, None);
            for _ in 0..8 {
                frame_events_w(&mut app, &ctx, { clock += 0.05; clock }, vec![], w);
            }
            let rect_a = tx_ui::inspector::corr_glyph_probe()
                .map(|(g, _, _, _, _)| g)
                .expect("no status glyph probe");
            frame_events_w(&mut app, &ctx, { clock += 0.05; clock }, vec![], w);
            let rect_b = tx_ui::inspector::corr_glyph_probe()
                .map(|(g, _, _, _, _)| g)
                .expect("no status glyph probe");
            assert_eq!(rect_a, rect_b, "status glyph rect is not stable at {tag}");
            assert!(
                rect_a.max.x <= w && rect_a.min.y >= 0.0,
                "status glyph escaped the screen at {tag}: {rect_a:?} on {w}px"
            );
            frame_events_w(&mut app, &ctx, { clock += 0.05; clock }, vec![egui::Event::PointerMoved(rect_a.center())], w);
            let hovered = tx_ui::inspector::corr_glyph_probe()
                .map(|(_, _, h, _, _)| h)
                .unwrap_or(false);
            assert!(hovered, "status glyph did not win hover at {tag}");
            println!("PROBE fg {tag}: rect={rect_a:?} hovered={hovered}");
        }
    }

    /// The Recombine ask window (and every tool window behind base_window) must open at a
    /// readable width on a wide screen and stay inside the viewport on a narrow one: the
    /// "grows until it reaches the screen width" pattern is capped in base_window.
    #[test]
    fn tool_windows_stay_off_the_screen_edges() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("ROCKMAG_STUDIO_NO_UPDATE_CHECK", "1");
        for (tag, cfg, screen) in [("wide", "cfg_recomb_wide", 1480.0f32), ("narrow", "cfg_recomb_narrow", 900.0)] {
            std::env::set_var("XDG_CONFIG_HOME", &tmp_dir(cfg));
            let ctx = egui::Context::default();
            let mut app = RockMagStudio::build(&ctx, Vec::new(), None, None, None);
            app.switch_tab(&ctx, StudioTab::Ams);
            let mut clock = 0.1f64;
            for _ in 0..6 {
                clock += 0.05;
                frame_events_w(&mut app, &ctx, clock, vec![], screen);
            }
            // The ask window lives under Edit; a click while another menu is open closes it,
            // so retry the label until the item shows up.
            let mut rec = None;
            'labels: for label in ["File", "Edit", "View", "GIS", "Analysis", "Tools"] {
                for _attempt in 0..2 {
                    let o = frame_events_w(&mut app, &ctx, { clock += 0.05; clock }, vec![], screen);
                    let Some(r) = find_text_rects(&o, label).first().copied() else { continue 'labels };
                    click_at_w(&mut app, &ctx, &mut clock, r.center(), screen);
                    for _ in 0..2 {
                        let q = frame_events_w(&mut app, &ctx, { clock += 0.05; clock }, vec![], screen);
                        if let Some(rr) = find_text_rects(&q, "Recombine Split AMS Files").first().copied() { rec = Some((rr, q)); break 'labels; }
                    }
                }
            }
            let (rec_item, out) = rec.unwrap_or_else(|| panic!("{tag}: Recombine item never showed up"));
            click_at_w(&mut app, &ctx, &mut clock, rec_item.center(), screen);
            let mut span = None;
            for f in 0..12 {
                let o = frame_events_w(&mut app, &ctx, { clock += 0.05; clock }, vec![], screen);
                let Some(card) = find_text_rects(&o, "One full dataset").first().copied() else { continue };
                let Some(cont) = find_text_rects(&o, "Continue").first().copied() else { continue };
                span = Some((cont.max.x - card.min.x, o));
                break;
            }
            let (s, _) = span.expect("{tag}: the Recombine window never painted its cards");
            // card text sits inside a margin and Continue is right-aligned: the dialog itself
            // is a little wider than the span, but it must never approach the screen edge.
            // The ask window is authored at 700 pt; base_window clamps it to the viewport but
            // never grows it: a dialog that stretched toward the screen would push s past this.
            assert!(s + 220.0 <= screen - 8.0, "{tag}: Recombine window span {s} reaches the screen edges on {screen}px");
            assert!(s <= 850.0, "{tag}: Recombine window grew to a span of {s} (authored width is 700)");
        }
    }

    /// Headless smoke: build the whole window on a plain egui context and render frames on every tab.
    #[test]
    fn shell_renders_every_tab_headless() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("ROCKMAG_STUDIO_NO_UPDATE_CHECK", "1");
        std::env::set_var("XDG_CONFIG_HOME", &tmp_dir("cfg_render"));
        let ctx = egui::Context::default();
        let mut app = RockMagStudio::build(&ctx, Vec::new(), None, None, None);
        for (i, tab) in StudioTab::ALL.iter().enumerate() {
            app.switch_tab(&ctx, *tab);
            for f in 0..3 {
                headless_frame(&mut app, &ctx, ((i * 3 + f) as f64) * 0.02);
            }
        }
        assert_eq!(app.prefs.active_tab, StudioTab::Tx);
    }

    /// A dropped file whose tab is not in front is routed there and opened.
    #[test]
    fn prefs_round_trip_and_garbage_tolerance() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tmp_dir("prefs");
        std::env::set_var("XDG_CONFIG_HOME", &dir);

        // a fresh directory means defaults, and load must not create anything
        assert_eq!(Prefs::load(), Prefs::default());
        assert!(!dir.join("rockmag-studio").exists());

        // every field survives a save/load cycle, in the token form the file uses
        let p = Prefs { active_tab: StudioTab::Tx, update_check: false, win: Some([1280.0, 800.0]), theme: None };
        p.save();
        assert_eq!(Prefs::load(), p);
        let saved = std::fs::read_to_string(dir.join("rockmag-studio").join("settings.txt")).unwrap();
        assert!(saved.contains("active_tab=tx"), "expected the token form in the file: {saved}");

        // the global theme choice persists too
        let mut p2 = Prefs::load();
        p2.theme = Some(GlobalTheme::Dark);
        p2.save();
        assert_eq!(Prefs::load().theme, Some(GlobalTheme::Dark), "the remembered theme survives a reload");

        // a hand-edited file with junk keeps the sane defaults instead of panicking or half-applying
        std::fs::write(
            dir.join("rockmag-studio").join("settings.txt"),
            "garbage line\nactive_tab=bogus\nupdate_check=true\nwin=10 10\n",
        )
        .unwrap();
        assert_eq!(
            Prefs::load(),
            Prefs { active_tab: StudioTab::Ams, update_check: true, win: None, theme: None },
            "bogus tab, tiny window and junk lines must all fall back to defaults"
        );

        std::env::remove_var("XDG_CONFIG_HOME");
    }

    #[test]
    fn dropped_file_routes_to_its_tab() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("ROCKMAG_STUDIO_NO_UPDATE_CHECK", "1");
        std::env::set_var("XDG_CONFIG_HOME", &tmp_dir("cfg_drop"));
        let jr6 = tmp_dir("drop").join("demo.jr6");
        std::fs::write(&jr6, b"JR-6 dummy content\n").unwrap();
        let ctx = egui::Context::default();
        let mut app = RockMagStudio::build(&ctx, Vec::new(), None, None, None);
        assert_eq!(app.prefs.active_tab, StudioTab::Ams);

        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1480.0, 900.0),
            )),
            time: Some(0.0),
            focused: true,
            dropped_files: vec![std::sync::Arc::new(FakeDrop(jr6.clone())) as egui::DroppedFileHandle],
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| app.frame_body(ui, None));
        out.textures_delta.clear();

        assert_eq!(app.prefs.active_tab, StudioTab::Arm);
        assert!(app.arm.is_some());
    }

    #[test]
    fn parse_startup_args_collects_multiple_paths_and_flags() {
        let args: Vec<String> = [
            "rockmag-studio",
            "--tab",
            "arm",
            "--theme",
            "dark",
            "a.jr6",
            "--shot",
            "out.png",
            "b.rs3",
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        let parsed = parse_startup_args(&args);
        assert_eq!(parsed.tab, Some(StudioTab::Arm));
        assert_eq!(parsed.theme, Some(GlobalTheme::Dark));
        assert_eq!(parsed.shot, Some(PathBuf::from("out.png")));
        assert_eq!(
            parsed.paths,
            vec![PathBuf::from("a.jr6"), PathBuf::from("b.rs3")]
        );
    }

    #[test]
    fn ctrl_tab_cycles_main_modules() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("ROCKMAG_STUDIO_NO_UPDATE_CHECK", "1");
        std::env::set_var("XDG_CONFIG_HOME", &tmp_dir("cfg_tab_cycle"));
        let ctx = egui::Context::default();
        let mut app = RockMagStudio::build(&ctx, Vec::new(), None, None, None);
        let mut time = 0.0;
        for (shift, expected) in [(false, StudioTab::Arm), (false, StudioTab::Tx), (false, StudioTab::Ams), (true, StudioTab::Tx), (true, StudioTab::Arm), (true, StudioTab::Ams)] {
            time += 0.1;
            let mods = if shift { egui::Modifiers::CTRL | egui::Modifiers::SHIFT } else { egui::Modifiers::CTRL };
            let events = vec![egui::Event::ModifiersChanged(mods), egui::Event::Key { key: egui::Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers: mods }];
            frame_events(&mut app, &ctx, time, events);
            assert_eq!(app.prefs.active_tab, expected);
        }
    }

    #[test]
    fn ctrl_shortcuts_switch_tabs_and_respect_keyboard_focus() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("ROCKMAG_STUDIO_NO_UPDATE_CHECK", "1");
        std::env::set_var("XDG_CONFIG_HOME", &tmp_dir("cfg_shortcuts"));
        let ctx = egui::Context::default();
        let mut app = RockMagStudio::build(&ctx, Vec::new(), None, None, None);
        assert_eq!(app.prefs.active_tab, StudioTab::Ams);

        let key_event = |key: egui::Key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        fn step(
            app: &mut RockMagStudio,
            ctx: &egui::Context,
            events: Vec<egui::Event>,
            focus_text: bool,
        ) {
            let mut text = String::new();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(1480.0, 900.0),
                )),
                focused: true,
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                if focus_text {
                    let r = ui.text_edit_singleline(&mut text);
                    r.request_focus();
                }
                app.frame_body(ui, None);
            });
            out.textures_delta.clear();
        }

        step(&mut app, &ctx, vec![key_event(egui::Key::Num3)], false);
        assert_eq!(app.prefs.active_tab, StudioTab::Tx);
        step(&mut app, &ctx, vec![key_event(egui::Key::Num2)], false);
        assert_eq!(app.prefs.active_tab, StudioTab::Arm);
        step(&mut app, &ctx, vec![key_event(egui::Key::Num1)], false);
        assert_eq!(app.prefs.active_tab, StudioTab::Ams);

        // Give a text input focus first, then send Ctrl+2: it must NOT switch tabs while editing text.
        step(&mut app, &ctx, vec![], true);
        step(&mut app, &ctx, vec![key_event(egui::Key::Num2)], true);
        assert_eq!(app.prefs.active_tab, StudioTab::Ams);
        let mods = egui::Modifiers::CTRL;
        step(&mut app, &ctx, vec![egui::Event::ModifiersChanged(mods), egui::Event::Key {
            key: egui::Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers: mods,
        }], true);
        assert_eq!(app.prefs.active_tab, StudioTab::Ams);
    }

    #[test]
    fn arm_acquisition_subtab_switches_curve_views() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("ROCKMAG_STUDIO_NO_UPDATE_CHECK", "1");
        std::env::set_var("XDG_CONFIG_HOME", &tmp_dir("cfg_acq_subtab"));
        let ctx = egui::Context::default();
        let mut app = RockMagStudio::build(&ctx, Vec::new(), None, None, None);
        app.switch_tab(&ctx, StudioTab::Arm);
        let mut clock = 0.1f64;
        for _ in 0..4 {
            clock += 0.05;
            frame_events(&mut app, &ctx, clock, vec![]);
        }
        let base = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
        let subtab = find_text_rects(&base, "Acquisition test")
            .first()
            .copied()
            .expect("ARM tab must show Acquisition test sub-tab");
        click_at(&mut app, &ctx, &mut clock, subtab.center());
        let acq_frame = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
        assert_eq!(app.arm.as_ref().unwrap().mode, ArmMode::Acquisition);

        for (label, expected) in [
            ("DC acquisition", arm_curve_core::linearity::AnalysisMode::DcLinearity),
            ("AC acquisition", arm_curve_core::linearity::AnalysisMode::AcSaturation),
            ("Demag curve", arm_curve_core::linearity::AnalysisMode::AfDemag),
        ] {
            let btn = find_text_rects(&acq_frame, label)
                .first()
                .copied()
                .unwrap_or_else(|| panic!("Acquisition test toolbar missing {label}"));
            click_at(&mut app, &ctx, &mut clock, btn.center());
            frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
            assert_eq!(app.arm.as_ref().unwrap().curve.curve_view(), expected);
        }
    }

    #[test]
    fn apply_global_theme_updates_all_tabs_and_persists() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("ROCKMAG_STUDIO_NO_UPDATE_CHECK", "1");
        let cfg = tmp_dir("cfg_theme");
        std::env::set_var("XDG_CONFIG_HOME", &cfg);
        let ctx = egui::Context::default();
        let mut app = RockMagStudio::build(&ctx, Vec::new(), None, None, None);
        for tab in StudioTab::ALL {
            app.switch_tab(&ctx, tab);
        }
        assert!(app.ams.is_some() && app.arm.is_some() && app.tx.is_some());

        app.apply_global_theme(&ctx, true);
        assert_eq!(app.prefs.theme, Some(GlobalTheme::Dark));
        assert!(ctx.global_style().visuals.dark_mode);
        assert_eq!(Prefs::load().theme, Some(GlobalTheme::Dark));

        app.apply_global_theme(&ctx, false);
        assert_eq!(app.prefs.theme, Some(GlobalTheme::Light));
        assert!(!ctx.global_style().visuals.dark_mode);
        assert_eq!(Prefs::load().theme, Some(GlobalTheme::Light));
    }

    #[test]
    fn unsupported_dropped_file_sets_drop_notice() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("ROCKMAG_STUDIO_NO_UPDATE_CHECK", "1");
        std::env::set_var("XDG_CONFIG_HOME", &tmp_dir("cfg_bad_drop"));
        let bad = tmp_dir("bad_drop").join("notes.pdf");
        std::fs::write(&bad, b"%PDF-1.4\n").unwrap();
        let ctx = egui::Context::default();
        let mut app = RockMagStudio::build(&ctx, Vec::new(), None, None, None);

        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1480.0, 900.0),
            )),
            time: Some(0.0),
            focused: true,
            dropped_files: vec![std::sync::Arc::new(FakeDrop(bad)) as egui::DroppedFileHandle],
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| app.frame_body(ui, None));
        out.textures_delta.clear();

        assert_eq!(app.prefs.active_tab, StudioTab::Ams);
        assert!(
            app.drop_notice
                .as_ref()
                .is_some_and(|(m, _)| m.contains("notes.pdf")),
            "expected drop notice naming the unsupported file"
        );
    }

    #[test]
    fn anisotropy_project_routes_to_ams_and_arm_omits_anisotropy_subtab() {
        let p = std::path::Path::new("data/ER26PB_anisotropy_rockmag_dependancy.json");
        assert_eq!(tab_from_path(p), StudioTab::Ams);
        assert_eq!(route_for_file(p), Some(StudioTab::Ams));

        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("ROCKMAG_STUDIO_NO_UPDATE_CHECK", "1");
        std::env::set_var("XDG_CONFIG_HOME", &tmp_dir("cfg_arm_no_aniso"));
        let ctx = egui::Context::default();
        let mut app = RockMagStudio::build(&ctx, Vec::new(), None, None, None);
        app.switch_tab(&ctx, StudioTab::Arm);
        let mut clock = 0.1f64;
        let frame = frame_events(&mut app, &ctx, { clock += 0.05; clock }, vec![]);
        assert!(!find_text_rects(&frame, "Anisotropy").is_empty(), "major tab bar must show Anisotropy");
        assert!(!find_text_rects(&frame, "Set plots").is_empty(), "ARM must show Set plots");
        assert!(!find_text_rects(&frame, "Acquisition test").is_empty(), "ARM must show Acquisition test");
        assert!(
            arm_ui::app::MODE_TABS.iter().all(|(_, l)| *l != "Anisotropy"),
            "ARM MODE_TABS must omit Anisotropy after merge"
        );
        assert!(
            find_text_rects(&frame, "Anisotropy").iter().all(|r| r.min.y < 36.0),
            "ARM sub-tab strip must omit Anisotropy after merge"
        );
    }
}
