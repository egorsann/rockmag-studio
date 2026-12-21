//! Main `eframe::App` GUI for ARM Curve Studio.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use arm_curve_core::export::export_csv;
use arm_curve_core::linearity::{
    analyze_linearity, extract_xy, sort_steps, AnalysisMode, AnalysisOptions, EffectiveMode,
    FitZeroMode, LinearityAnalysis, YMetric,
};
use arm_curve_core::parser::{fmt_compact, infer_x_from_tags, load_dataset, Dataset, X_PRESETS};
use egui::{
    Align, Align2, Color32, Context, FontId, Key, Layout, Modifiers, RichText, ScrollArea, Stroke,
    TextEdit, Ui, Vec2,
};

use crate::plot::{
    compute_auto_bounds, render_plot, PlotState, PlottedSpecimen, SubPlotMode, XUnit,
};
use crate::prefs::Prefs;
use crate::update::{self, State as UpState, Updater};

const SPECIMEN_COLORS: [Color32; 8] = [
    Color32::from_rgb(56, 189, 248),  // cyan
    Color32::from_rgb(245, 158, 11),  // amber
    Color32::from_rgb(52, 211, 153),  // emerald
    Color32::from_rgb(244, 114, 182), // pink
    Color32::from_rgb(167, 139, 250), // violet
    Color32::from_rgb(251, 113, 133), // rose
    Color32::from_rgb(34, 211, 238),  // sky
    Color32::from_rgb(250, 204, 21),  // yellow
];

/// Curve views in the Acquisition test toolbar paired with their tooltips.
const CURVE_VIEWS: &[(AnalysisMode, &str, &str)] = &[
    (
        AnalysisMode::DcLinearity,
        "DC acquisition",
        "Constant AC field with stepping DC bias field (µT): linearity & rollover test",
    ),
    (
        AnalysisMode::AcSaturation,
        "AC acquisition",
        "Stepping AF peak field at fixed DC bias (mT): saturation & target AC field test",
    ),
    (
        AnalysisMode::AfDemag,
        "Demag curve",
        "Alternating-field demagnetization curve after acquisition (mT): decay & MDF",
    ),
    (
        AnalysisMode::Auto,
        "Auto",
        "Infer curve type from step tags and field range",
    ),
];

/// Fixed decimals while a value reads that way, e-notation only for the extremes; trailing
/// zeros trimmed so table columns stay tight. Same human rule the step inspector uses.
fn fmt_readable(val: f64) -> String {
    if !val.is_finite() {
        return "—".to_string();
    }
    if val == 0.0 {
        return "0.000".to_string();
    }
    let a = val.abs();
    if a >= 1_000_000.0 || a < 0.0001 {
        return format!("{:.2e}", val);
    }
    // More decimals while the value is small, so neighbouring rows never collapse
    // onto the same trimmed string (a slope of 0.00197 must not read "0.002").
    let s = if a >= 0.01 { format!("{:.4}", val) } else { format!("{:.5}", val) };
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}


pub struct ArmCurveApp {
    setup: Option<specimen::Setup>,
    ask_later: bool,
    projects: project::Workspace,
    inspector_open: bool,
    pub(crate) dataset: Option<Dataset>,
    checked_specimens: HashSet<String>,
    active_specimen: Option<String>,
    selected_step_idx: Option<usize>,
    specimen_colors: HashMap<String, Color32>,
    analyses: HashMap<String, LinearityAnalysis>,

    // Controls
    analysis_mode: AnalysisMode,
    fit_zero_mode: FitZeroMode,
    subtract_step0: bool,
    dev_tol_pct: f64,
    slope_drop_tol_pct: f64,
    sat_target_pct: f64,
    custom_fit_enabled: bool,
    fit_start_1based: usize,
    fit_end_1based: usize,

    // Volume Correction (REMA6W)
    vol_corr_enabled: bool,
    vol_assumed: f64,
    vol_actual: f64,

    preset_idx: usize,
    x_steps_text: String,
    sync_x_all: bool,
    pub(crate) last_dir: PathBuf,
    pub(crate) file_tree: Option<crate::tree::TreeNode>,
    pub(crate) file_expanded: HashSet<PathBuf>,
    pub(crate) dir_history: Vec<PathBuf>,

    // Live-editable Field cell drafts keyed by step.index
    field_drafts: HashMap<usize, String>,

    pub plot_state: PlotState,
    status_msg: String,
    error_banner: Option<String>,

    pub(crate) prefs: Prefs,
    up: Updater,
    update_started: bool,
    about_open: bool,
    embedded: bool,
}

impl ArmCurveApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        initial_file: Option<PathBuf>,
        prefs: Prefs,
    ) -> Self {
        cc.egui_ctx.add_font_provider(std::sync::Arc::new(
            egui_system_font_provider::SystemFontProvider::new(),
        ));
        Self::create(&cc.egui_ctx, initial_file, prefs, false)
    }

    pub fn new_embedded(ctx: &Context, initial_file: Option<PathBuf>) -> Self {
        Self::create(ctx, initial_file, Prefs::load(), true)
    }

    /// Creates an embedded instance for hosting inside `ARM`'s `Acquisition test` sub-tab.
    pub fn new_subtab(initial_file: Option<PathBuf>) -> Self {
        Self::create(&Context::default(), initial_file, Prefs::load(), true)
    }

    /// Creates an embedded sub-tab instance with default preferences (used by unit tests).
    pub fn new_subtab_default() -> Self {
        Self::create(&Context::default(), None, Prefs::default(), true)
    }

    pub fn project_linked_files(&self) -> Vec<(String, &'static str, PathBuf)> {
        self.projects.linked_files()
    }

    pub fn project_nrm_dir(&self) -> Option<(String, PathBuf)> {
        self.projects.nrm_scan_dir()
    }

    pub fn project_sig(&self) -> (Option<PathBuf>, usize) {
        self.projects.sig()
    }

    /// Keep dark-mode preference aligned with the host tab without clobbering host visuals.
    pub fn sync_theme_pref(&mut self, dark: bool) {
        if self.prefs.dark != dark {
            self.prefs.dark = dark;
            self.prefs.save();
        }
    }

    pub fn apply_tab_style(&self, ctx: &Context) {
        if self.prefs.dark {
            apply_dark_style(ctx);
        } else {
            apply_light_style(ctx);
        }
    }

    /// Global theme from the shell's Theme menu: flip, persist and re-style. This tab had no light mode at
    /// all before it; `dark=true` is still the default, so nothing changes unless someone asks for Light.
    pub fn set_global_theme(&mut self, ctx: &Context, dark: bool) {
        if self.prefs.dark != dark {
            self.prefs.dark = dark;
            self.prefs.save();
        }
        if dark {
            apply_dark_style(ctx);
        } else {
            apply_light_style(ctx);
        }
    }

    pub fn save_on_exit(&mut self) {
        self.prefs.last_dir = Some(self.last_dir.clone());
        self.prefs.vol_corr_enabled = self.vol_corr_enabled;
        self.prefs.vol_assumed = self.vol_assumed;
        self.prefs.vol_actual = self.vol_actual;
        self.prefs.save();
    }

    /// A file or folder the shell routed here because it was dropped on another tab.
    pub fn open_dropped(&mut self, p: PathBuf) {
        if p.is_dir() {
            self.open_folder(p);
        } else if crate::tree::is_openable_file(&p) || crate::project_filename(&p) {
            self.open_file(&p);
        }
    }

    fn create(
        ctx: &Context,
        initial_file: Option<PathBuf>,
        prefs: Prefs,
        embedded: bool,
    ) -> Self {
        if !embedded {
            if prefs.dark {
                apply_dark_style(ctx);
            } else {
                apply_light_style(ctx);
            }
        }

        let home_dl = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Downloads");

        let last_dir = prefs
            .last_dir
            .clone()
            .filter(|d| d.exists())
            .unwrap_or_else(|| home_dl.clone());

        let mut app = Self::empty(prefs, embedded, last_dir);
        if let Some(p) = initial_file {
            if p.is_dir() {
                app.open_folder(p);
                return app;
            } else if p.exists() {
                app.open_file(&p);
                return app;
            }
        }
        if let Some(ref p) = app.prefs.last_file.clone() {
            if p.is_file() {
                app.open_file(p);
                return app;
            }
        }
        if app.last_dir.is_dir() {
            let d = app.last_dir.clone();
            app.sync_tree_dir(d, false);
        }
        app
    }

    fn empty(prefs: Prefs, embedded: bool, last_dir: PathBuf) -> Self {
        Self {
            setup: None,
            ask_later: false,
            projects: Default::default(),
            inspector_open: false,
            dataset: None,
            checked_specimens: HashSet::new(),
            active_specimen: None,
            selected_step_idx: None,
            specimen_colors: HashMap::new(),
            analyses: HashMap::new(),
            analysis_mode: AnalysisMode::Auto,
            fit_zero_mode: FitZeroMode::FixStep0,
            subtract_step0: false,
            dev_tol_pct: 10.0,
            slope_drop_tol_pct: 20.0,
            sat_target_pct: 95.0,
            custom_fit_enabled: false,
            fit_start_1based: 1,
            fit_end_1based: 4,
            vol_corr_enabled: prefs.vol_corr_enabled,
            vol_assumed: prefs.vol_assumed,
            vol_actual: prefs.vol_actual,
            preset_idx: 0,
            x_steps_text: String::new(),
            sync_x_all: true,
            last_dir,
            file_tree: None,
            file_expanded: HashSet::new(),
            dir_history: Vec::new(),
            field_drafts: HashMap::new(),
            plot_state: PlotState::default(),
            status_msg: "Ready — drop a folder, .jr6 or .txt file, or click Open...".to_string(),
            error_banner: None,
            prefs,
            up: Updater::default(),
            update_started: embedded,
            about_open: false,
            embedded,
        }
    }

    fn volume_scale(&self) -> f64 {
        if !self.vol_corr_enabled || self.vol_actual <= 0.0 {
            1.0
        } else {
            self.vol_assumed / self.vol_actual
        }
    }

    fn save_prefs(&mut self, ctx: &Context) {
        self.prefs.last_dir = Some(self.last_dir.clone());
        self.prefs.vol_corr_enabled = self.vol_corr_enabled;
        self.prefs.vol_assumed = self.vol_assumed;
        self.prefs.vol_actual = self.vol_actual;
        if !self.embedded {
            if let Some(r) = ctx.input(|i| i.viewport().inner_rect) {
                if r.width() > 300.0 && r.height() > 200.0 {
                    self.prefs.win = Some([r.width(), r.height()]);
                }
            }
        }
        self.prefs.save();
    }

    pub(crate) fn sync_tree_dir(&mut self, dir: PathBuf, push_hist: bool) {
        if push_hist && self.last_dir != dir && self.last_dir.is_dir() {
            self.dir_history.push(self.last_dir.clone());
            if self.dir_history.len() > 64 {
                self.dir_history.remove(0);
            }
        }
        let tree = crate::tree::scan_tree(&dir, &mut self.file_expanded, true);
        self.file_tree = Some(tree);
        self.last_dir = dir.clone();
        self.prefs.last_dir = Some(dir);
    }

    pub(crate) fn tree_back(&mut self) {
        if let Some(prev) = self.dir_history.pop() {
            self.sync_tree_dir(prev, false);
            self.prefs.save();
        }
    }

    pub fn open_folder(&mut self, dir: PathBuf) {
        if !dir.is_dir() {
            return;
        }
        self.projects = Default::default();
        self.sync_tree_dir(dir.clone(), true);
        self.prefs.save();
        let cur_in_dir = self
            .dataset
            .as_ref()
            .is_some_and(|ds| ds.source_path.starts_with(&dir));
        if !cur_in_dir {
            if let Some(first) = self
                .file_tree
                .as_ref()
                .and_then(crate::tree::collect_first_jr6)
            {
                self.open_file(&first);
            } else {
                self.status_msg = format!("Opened folder {}", dir.display());
            }
        }
    }

    pub fn open_file(&mut self, path: &Path) {
        if crate::project_filename(path) {
            self.projects.open(path);
            return;
        }
        match load_dataset(path) {
            Ok(ds) => {
                self.projects = Default::default();
                if let Some(parent) = path.parent() {
                    let keep_root = self.last_dir.is_dir() && path.starts_with(&self.last_dir);
                    if !keep_root {
                        self.sync_tree_dir(parent.to_path_buf(), false);
                    } else if self.file_tree.is_none() {
                        let cur = self.last_dir.clone();
                        self.sync_tree_dir(cur, false);
                    }
                }
                self.prefs.last_file = Some(path.to_path_buf());
                self.prefs.save();
                self.specimen_colors.clear();
                self.checked_specimens.clear();
                for (i, name) in ds.specimen_order.iter().enumerate() {
                    self.specimen_colors
                        .insert(name.clone(), SPECIMEN_COLORS[i % SPECIMEN_COLORS.len()]);
                    self.checked_specimens.insert(name.clone());
                }
                self.active_specimen = ds.specimen_order.first().cloned();
                self.selected_step_idx = None;
                self.plot_state.x_unit = XUnit::from_str_unit(&ds.suggested_x_unit);
                self.preset_idx = 0;

                if let Some(ref act) = self.active_specimen {
                    if let Some(steps) = ds.specimens.get(act) {
                        let n = steps.len();
                        self.fit_start_1based = 1;
                        self.fit_end_1based = n.min(4).max(2);
                    }
                }
                self.dataset = Some(ds);
                self.sync_x_textbox_and_drafts();
                self.recompute_analyses(true);
                self.error_banner = None;
                self.status_msg = format!("Loaded {}", path.display());
            }
            Err(err) => {
                self.error_banner = Some(err.clone());
                self.status_msg = format!("Load error: {err}");
            }
        }
    }

    pub fn choose_and_open_file(&mut self) {
        if std::env::var_os("ROCKMAG_HEADLESS_AUDIT").is_some() {
            return;
        }
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Open REMA6W File")
            .set_directory(&self.last_dir)
            .add_filter("REMA6W Files", &["jr6", "txt"])
            .add_filter("All Files", &["*"])
            .pick_file()
        {
            self.open_file(&p);
        }
    }

    pub fn choose_and_open_folder(&mut self) {
        if std::env::var_os("ROCKMAG_HEADLESS_AUDIT").is_some() {
            return;
        }
        if let Some(dir) = rfd::FileDialog::new()
            .set_title("Open Folder of JR6 / TXT Files")
            .set_directory(&self.last_dir)
            .pick_folder()
        {
            self.open_folder(dir);
        }
    }

    pub fn reload_file(&mut self) {
        if let Some(path) = self.projects.path() {
            self.projects.open(&path);
            return;
        }
        if let Some(path) = self.dataset.as_ref().map(|d| d.source_path.clone()) {
            self.open_file(&path);
        }
    }

    /// Unloads the current acquisition/demag dataset without altering the folder tree.
    pub fn clear_dataset(&mut self) {
        self.projects = Default::default();
        self.inspector_open = false;
        self.dataset = None;
        self.checked_specimens.clear();
        self.active_specimen = None;
        self.selected_step_idx = None;
        self.specimen_colors.clear();
        self.analyses.clear();
        self.x_steps_text.clear();
        self.field_drafts.clear();
        self.plot_state.selected_step = None;
        self.plot_state.bounds = None;
        self.error_banner = None;
        self.status_msg = "Closed acquisition dataset.".to_string();
    }

    pub fn export_csv_dialog(&mut self) {
        if std::env::var_os("ROCKMAG_HEADLESS_AUDIT").is_some() {
            return;
        }
        let Some(ds) = self.dataset.as_ref() else {
            return;
        };
        let default_path = ds.source_path.with_extension("csv");
        let default_dir = default_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.last_dir.clone());
        let default_name = default_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("export.csv");

        if let Some(out) = rfd::FileDialog::new()
            .set_title("Export Analyzed CSV")
            .set_directory(default_dir)
            .set_file_name(default_name)
            .add_filter("CSV Files", &["csv"])
            .save_file()
        {
            match export_csv(
                &out,
                ds,
                &self.analyses,
                self.plot_state.y_metric,
                self.subtract_step0,
                self.plot_state.x_unit.label(),
                self.volume_scale(),
            ) {
                Ok(()) => {
                    self.error_banner = None;
                    self.status_msg = format!("Exported CSV to {}", out.display());
                }
                Err(e) => {
                    self.error_banner = Some(format!("CSV export failed: {e}"));
                }
            }
        }
    }

    fn sync_x_textbox_and_drafts(&mut self) {
        self.field_drafts.clear();
        let Some(ds) = self.dataset.as_ref() else {
            self.x_steps_text.clear();
            return;
        };
        let Some(act) = self.active_specimen.as_ref() else {
            self.x_steps_text.clear();
            return;
        };
        if let Some(steps) = ds.specimens.get(act) {
            let mut by_idx = steps.clone();
            by_idx.sort_by_key(|s| s.index);
            self.x_steps_text = by_idx
                .iter()
                .map(|s| fmt_compact(s.x_field))
                .collect::<Vec<_>>()
                .join(", ");
            for st in &by_idx {
                self.field_drafts.insert(st.index, fmt_compact(st.x_field));
            }
        }
    }

    pub fn select_specimen_by_offset(&mut self, delta: isize) {
        if self.projects.step(delta) {
            return;
        }
        let Some(ds) = self.dataset.as_ref() else {
            return;
        };
        if ds.specimen_order.is_empty() {
            return;
        }
        let len = ds.specimen_order.len() as isize;
        let cur_idx = self
            .active_specimen
            .as_ref()
            .and_then(|act| ds.specimen_order.iter().position(|n| n == act))
            .unwrap_or(0) as isize;
        let next_idx = (cur_idx + delta).rem_euclid(len) as usize;
        let next_name = ds.specimen_order[next_idx].clone();
        if self.active_specimen.as_ref() != Some(&next_name) {
            self.active_specimen = Some(next_name.clone());
            self.selected_step_idx = None;
            self.plot_state.selected_step = None;
            self.sync_x_textbox_and_drafts();
            self.recompute_analyses(false);
            self.status_msg = format!("Active specimen: {next_name}");
        }
    }

    fn apply_preset(&mut self, idx: usize) {
        let Some(ds) = self.dataset.as_mut() else {
            return;
        };
        let Some(act) = self.active_specimen.clone() else {
            return;
        };
        let preset = X_PRESETS[idx];
        let target_names: Vec<String> = if self.sync_x_all {
            ds.specimen_order.clone()
        } else {
            vec![act]
        };

        let mut new_unit = preset.unit;
        if preset.unit == "auto" {
            for name in &target_names {
                if let Some(steps) = ds.specimens.get_mut(name) {
                    let (inferred, u) = infer_x_from_tags(steps);
                    if let Some(vals) = inferred {
                        for (st, xv) in steps.iter_mut().zip(vals) {
                            st.x_field = xv;
                        }
                        new_unit = u;
                    }
                }
            }
        } else if preset.unit == "step" {
            for name in &target_names {
                if let Some(steps) = ds.specimens.get_mut(name) {
                    for st in steps.iter_mut() {
                        st.x_field = (st.index + 1) as f64;
                    }
                }
            }
        } else if let Some(pvals) = preset.values {
            for name in &target_names {
                if let Some(steps) = ds.specimens.get(name) {
                    if steps.len() != pvals.len() {
                        self.error_banner = Some(format!(
                            "Preset '{}' has {} points, but {} has {} steps.",
                            preset.name,
                            pvals.len(),
                            name,
                            steps.len()
                        ));
                        return;
                    }
                }
            }
            for name in &target_names {
                if let Some(steps) = ds.specimens.get_mut(name) {
                    for (st, &xv) in steps.iter_mut().zip(pvals) {
                        st.x_field = xv;
                    }
                }
            }
        }

        if matches!(new_unit, "µT" | "mT" | "step") {
            self.plot_state.x_unit = XUnit::from_str_unit(new_unit);
        }
        self.error_banner = None;
        self.sync_x_textbox_and_drafts();
        self.recompute_analyses(true);
    }

    fn apply_x_steps_text(&mut self) {
        let Some(ds) = self.dataset.as_mut() else {
            return;
        };
        let Some(act) = self.active_specimen.clone() else {
            return;
        };
        let normalized = self.x_steps_text.replace([';', '\t', ','], " ");
        let mut vals = Vec::new();
        for tok in normalized.split_whitespace() {
            match tok.parse::<f64>() {
                Ok(v) if v.is_finite() => vals.push(v),
                _ => {
                    self.error_banner = Some(
                        "Invalid X Steps: enter numeric values separated by commas or spaces."
                            .to_string(),
                    );
                    return;
                }
            }
        }

        let target_names: Vec<String> = if self.sync_x_all {
            ds.specimen_order.clone()
        } else {
            vec![act]
        };
        for name in &target_names {
            if let Some(steps) = ds.specimens.get(name) {
                if steps.len() != vals.len() {
                    self.error_banner = Some(format!(
                        "Step count mismatch: entered {} values, but {} has {} steps.",
                        vals.len(),
                        name,
                        steps.len()
                    ));
                    return;
                }
            }
        }
        for name in &target_names {
            if let Some(steps) = ds.specimens.get_mut(name) {
                steps.sort_by_key(|s| s.index);
                for (st, &xv) in steps.iter_mut().zip(&vals) {
                    st.x_field = xv;
                }
            }
        }
        ds.x_source_note = "Using custom X sequence.".to_string();
        self.error_banner = None;
        self.sync_x_textbox_and_drafts();
        self.recompute_analyses(true);
    }

    fn commit_single_step_x(&mut self, step_idx: usize, new_x: f64) {
        let Some(ds) = self.dataset.as_mut() else {
            return;
        };
        let Some(act) = self.active_specimen.clone() else {
            return;
        };
        let target_names: Vec<String> = if self.sync_x_all {
            ds.specimen_order.clone()
        } else {
            vec![act]
        };
        for name in &target_names {
            if let Some(steps) = ds.specimens.get_mut(name) {
                for st in steps.iter_mut() {
                    if st.index == step_idx {
                        st.x_field = new_x;
                    }
                }
            }
        }
        self.sync_x_textbox_and_drafts();
        self.recompute_analyses(false);
    }

    fn recompute_analyses(&mut self, reset_limits: bool) {
        self.analyses.clear();
        let Some(ds) = self.dataset.as_ref() else {
            return;
        };
        let vscale = self.volume_scale();
        let x_unit = self.plot_state.x_unit.label();
        let custom_rng = self.custom_fit_enabled.then(|| {
            (
                self.fit_start_1based.saturating_sub(1),
                self.fit_end_1based.saturating_sub(1),
            )
        });
        for name in &ds.specimen_order {
            if let Some(steps) = ds.specimens.get(name) {
                let rng = if self.active_specimen.as_ref() == Some(name) {
                    custom_rng
                } else {
                    None
                };
                let ana = analyze_linearity(
                    steps,
                    self.plot_state.y_metric,
                    self.subtract_step0,
                    AnalysisOptions {
                        dev_tol_pct: self.dev_tol_pct,
                        slope_drop_tol_pct: self.slope_drop_tol_pct,
                        custom_range: rng,
                        volume_scale: vscale,
                        analysis_mode: self.analysis_mode,
                        x_unit,
                        fit_zero_mode: self.fit_zero_mode,
                        sat_target_pct: self.sat_target_pct,
                    },
                );
                self.analyses.insert(name.clone(), ana);
            }
        }
        self.plot_state.dev_tol_pct = self.dev_tol_pct;
        if reset_limits {
            let plotted = self.build_plotted_specimens();
            self.plot_state.bounds = Some(compute_auto_bounds(&plotted, &self.plot_state));
        }
    }

    fn build_plotted_specimens(&self) -> Vec<PlottedSpecimen> {
        let Some(ds) = self.dataset.as_ref() else {
            return Vec::new();
        };
        let vscale = self.volume_scale();
        let mut out = Vec::new();
        for name in &ds.specimen_order {
            if !self.checked_specimens.contains(name) {
                continue;
            }
            let Some(steps) = ds.specimens.get(name) else {
                continue;
            };
            let Some(ana) = self.analyses.get(name) else {
                continue;
            };
            let ordered = sort_steps(steps);
            let step_indices: Vec<usize> = ordered.iter().map(|s| s.index).collect();
            let (x, y, err_y) = extract_xy(
                &ordered,
                self.plot_state.y_metric,
                self.subtract_step0,
                vscale,
            );
            let rollover_xy = ana
                .first_nonlinear_idx
                .and_then(|i| Some((x.get(i).copied()?, y.get(i).copied()?)));
            let color = self
                .specimen_colors
                .get(name)
                .copied()
                .unwrap_or(SPECIMEN_COLORS[0]);

            out.push(PlottedSpecimen {
                name: name.clone(),
                color,
                is_active: self.active_specimen.as_ref() == Some(name),
                step_indices,
                x,
                y,
                err_y,
                is_acquisition: ana.is_acquisition,
                mode: ana.mode,
                y_pred: ana.y_pred.clone(),
                dev_pct: ana.dev_pct.clone(),
                res_pct_max: ana.res_pct_max.clone(),
                local_slopes: ana.local_slopes.clone(),
                slope: ana.slope,
                last_linear_x: ana.last_linear_x,
                rollover_xy,
                sat_idx: ana.sat_idx,
                sat_target_y: ana.sat_target_y,
            });
        }
        out
    }

    fn handle_shortcuts(&mut self, ctx: &Context) {
        let dropped_paths: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| p.exists())
                .collect()
        });
        if let Some(dir) = dropped_paths.iter().find(|p| p.is_dir()) {
            self.open_folder(dir.clone());
        } else if let Some(first) = dropped_paths.into_iter().find(|p| crate::tree::is_openable_file(p)) {
            self.open_file(&first);
        }

        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::O)) {
            self.choose_and_open_file();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::R)) {
            self.reload_file();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::E)) {
            self.export_csv_dialog();
        }
        if !self.embedded && ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Q)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Home))
            || (!self.about_open
                && !egui::Popup::is_any_open(ctx)
                && !ctx.egui_wants_keyboard_input()
                && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)))
        {
            let plotted = self.build_plotted_specimens();
            self.plot_state.box_drag_start = None;
            self.plot_state.bounds = Some(compute_auto_bounds(&plotted, &self.plot_state));
        }

        if !ctx.egui_wants_keyboard_input() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Q)) {
                self.select_specimen_by_offset(-1);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::E)) {
                self.select_specimen_by_offset(1);
            }
        }
    }

    fn update_indicator(&mut self, ui: &mut Ui) {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let pal = ui_palette(ui);
            let green = pal.good;
            let amber = pal.warn;
            match self.up.state.clone() {
                UpState::Idle => {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!("v{}  •  check for updates", update::CURRENT))
                                    .small()
                                    .weak(),
                            )
                            .frame(false),
                        )
                        .on_hover_text("Ask github.com whether a newer version exists")
                        .clicked()
                    {
                        self.up.check(ui.ctx(), true);
                    }
                }
                UpState::Checking => {
                    ui.label(
                        RichText::new(format!("v{}  •  checking for updates ...", update::CURRENT))
                            .small()
                            .weak(),
                    );
                }
                UpState::UpToDate => {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!("v{}  •  up to date", update::CURRENT))
                                    .small()
                                    .weak(),
                            )
                            .frame(false),
                        )
                        .on_hover_text("You have the newest version. Click to check again.")
                        .clicked()
                    {
                        self.up.check(ui.ctx(), true);
                    }
                }
                UpState::Available(r) => {
                    let b = egui::Button::new(
                        RichText::new(format!("↑ Update available: v{}", r.version))
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(pal.btn_primary);
                    if ui
                        .add(b)
                        .on_hover_text(format!(
                            "You have v{}. Click to install v{}.",
                            update::CURRENT,
                            r.version
                        ))
                        .clicked()
                    {
                        self.up.window = true;
                    }
                }
                UpState::Downloading => {
                    let d = self.up.done.load(std::sync::atomic::Ordering::Relaxed);
                    let t = self.up.total.load(std::sync::atomic::Ordering::Relaxed);
                    let pct = if t > 0 {
                        format!(" {}%", (d * 100 / t).min(100))
                    } else {
                        String::new()
                    };
                    ui.label(
                        RichText::new(format!("Downloading the update ...{pct}"))
                            .small()
                            .color(amber),
                    );
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(200));
                }
                UpState::Ready(v) => {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!("v{v} installed  •  restart"))
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(green),
                        )
                        .on_hover_text("The new version is in place. Click to restart into it.")
                        .clicked()
                    {
                        self.up.window = true;
                    }
                }
                UpState::Offline(e) => {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!(
                                    "v{}  •  update check offline",
                                    update::CURRENT
                                ))
                                .small()
                                .weak(),
                            )
                            .frame(false),
                        )
                        .on_hover_text(format!("{e}\nClick to try again."))
                        .clicked()
                    {
                        self.up.check(ui.ctx(), true);
                    }
                }
                UpState::Failed(e) => {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Update failed").small().color(amber),
                            )
                            .frame(false),
                        )
                        .on_hover_text(format!("{e}\nClick for details."))
                        .clicked()
                    {
                        self.up.window = true;
                    }
                }
            }
        });
    }

    fn update_window(&mut self, ctx: &Context) {
        if !self.up.window {
            return;
        }
        let state = self.up.state.clone();
        let (mut install, mut later, mut restart, mut retry) = (false, false, false, false);
        let mut open = true;
        egui::Window::new("Update ARM Curve Studio")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_max_width(600.0);
                match &state {
                    UpState::Available(r) => {
                        ui.label(
                            RichText::new(format!(
                                "Version {} is available (you have {}).",
                                r.version,
                                update::CURRENT
                            ))
                            .strong(),
                        );
                        if !r.notes.is_empty() {
                            ScrollArea::vertical()
                                .max_height(220.0)
                                .show(ui, |ui| ui.label(RichText::new(&r.notes).small()));
                        }
                        ui.label(
                            RichText::new(format!(
                                "Download {} from github.com, check SHA-256, replace this program and restart. Your data and settings are not touched.",
                                update::mb(r.size)
                            ))
                            .weak(),
                        );
                        ui.label("Install it now?");
                        ui.horizontal(|ui| {
                            install = ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Install").strong().color(Color32::WHITE),
                                    )
                                    .fill(ui_palette(ui).btn_primary),
                                )
                                .clicked();
                            later = ui.button("Later").clicked();
                            if !r.page.is_empty() {
                                ui.hyperlink_to("Release page", &r.page);
                            }
                        });
                    }
                    UpState::Downloading => {
                        let d = self.up.done.load(std::sync::atomic::Ordering::Relaxed);
                        let t = self.up.total.load(std::sync::atomic::Ordering::Relaxed);
                        ui.label(RichText::new("Downloading the update ...").strong());
                        ui.add(
                            egui::ProgressBar::new(if t > 0 {
                                (d as f32 / t as f32).min(1.0)
                            } else {
                                0.0
                            })
                            .show_percentage(),
                        );
                        ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    }
                    UpState::Ready(v) => {
                        ui.label(RichText::new(format!("Version {v} is installed.")).strong());
                        ui.label("Restart ARM Curve Studio now to use it?");
                        ui.horizontal(|ui| {
                            restart = ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Restart now").strong().color(Color32::WHITE),
                                    )
                                    .fill(ui_palette(ui).good),
                                )
                                .clicked();
                            later = ui.button("Later").clicked();
                        });
                    }
                    UpState::Failed(e) => {
                        ui.label(
                            RichText::new("The update was not installed.")
                                .strong()
                                .color(ui_palette(ui).bad),
                        );
                        ui.label(e);
                        ui.label(RichText::new("This program is unchanged and works as before.").weak());
                        ui.label("Try again?");
                        ui.horizontal(|ui| {
                            retry = ui.button("Try again").clicked();
                            later = ui.button("Close").clicked();
                            ui.hyperlink_to(
                                "Download by hand",
                                format!("https://github.com/{}/releases/latest", update::REPO),
                            );
                        });
                    }
                    UpState::UpToDate => {
                        ui.label(
                            RichText::new(format!(
                                "ARM Curve Studio v{} is up to date.",
                                update::CURRENT
                            ))
                            .strong(),
                        );
                        later = ui.button("Close").clicked();
                    }
                    UpState::Checking => {
                        ui.label("Checking GitHub for updates...");
                        later = ui.button("Close").clicked();
                    }
                    UpState::Offline(e) => {
                        ui.label(
                            RichText::new("Could not check for updates.")
                                .strong()
                                .color(ui_palette(ui).warn),
                        );
                        ui.label(e);
                        ui.horizontal(|ui| {
                            retry = ui.button("Try again").clicked();
                            later = ui.button("Close").clicked();
                        });
                    }
                    UpState::Idle => later = true,
                }
            });

        if !open
            || (ctx.input(|i| i.key_pressed(Key::Escape))
                && !matches!(state, UpState::Downloading))
        {
            later = true;
        }
        if install {
            if let UpState::Available(r) = state {
                self.up.install(ctx, r);
            }
        } else if retry {
            self.up.check(ctx, true);
        } else if restart {
            self.up.restart_on_exit = true;
            self.up.window = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if later && !matches!(state, UpState::Downloading) {
            self.up.window = false;
        }
    }

    fn about_window(&mut self, ctx: &Context) {
        if !self.about_open {
            return;
        }
        let mut open = true;
        egui::Window::new("About ARM Curve Studio")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_max_width(480.0);
                ui.label(
                    RichText::new(format!("ARM Curve Studio v{}", update::CURRENT))
                        .strong()
                        .size(15.0),
                );
                ui.label("Interactive JR-6A / REMA6W acquisition & AF demag inspector.");
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Important note: Linearity rollover and AC saturation are volume-independent \
                         (normalized shapes & ratios are identical for 15 mm cubes and 10 cm³ standards).",
                    )
                    .color(ui.visuals().weak_text_color()),
                );
                ui.add_space(6.0);
                ui.hyperlink_to(
                    format!("https://github.com/{}", update::REPO),
                    format!("https://github.com/{}", update::REPO),
                );
                ui.add_space(6.0);
                if ui.button("Close").clicked() {
                    self.about_open = false;
                }
            });
        if !open {
            self.about_open = false;
        }
    }
}

impl eframe::App for ArmCurveApp {
    fn on_exit(&mut self) {
        self.save_on_exit();
        if self.up.restart_on_exit {
            update::spawn_new();
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.ui_tab(ui);
    }
}

impl ArmCurveApp {
    /// Returns the currently selected curve analysis mode (`Auto`, `DcLinearity`, `AcSaturation`, `AfDemag`).
    pub fn curve_view(&self) -> AnalysisMode {
        self.analysis_mode
    }

    /// Switches the curve analysis view (`DC acquisition`, `AC acquisition`, `Demag curve`, or `Auto`),
    /// aligning the X unit and applying a step-count-matched preset when step tags were not auto-parsed.
    pub fn switch_curve_view(&mut self, mode: AnalysisMode) {
        self.analysis_mode = mode;
        let desired_unit = match mode {
            AnalysisMode::DcLinearity => Some(XUnit::MicroTesla),
            AnalysisMode::AcSaturation | AnalysisMode::AfDemag => Some(XUnit::MilliTesla),
            AnalysisMode::Auto => self
                .dataset
                .as_ref()
                .map(|d| XUnit::from_str_unit(&d.suggested_x_unit)),
        };
        if let (Some(ds), Some(act)) = (self.dataset.as_ref(), self.active_specimen.as_ref()) {
            let auto_parsed = ds.x_source_note.starts_with("Auto-parsed");
            if !auto_parsed {
                let n_steps = ds.specimens.get(act).map_or(0, Vec::len);
                let target_unit_str = match mode {
                    AnalysisMode::DcLinearity => Some("µT"),
                    AnalysisMode::AcSaturation | AnalysisMode::AfDemag => Some("mT"),
                    AnalysisMode::Auto => None,
                };
                if let Some(ustr) = target_unit_str {
                    let matched_idx = X_PRESETS.iter().enumerate().find_map(|(i, p)| {
                        let vals = p.values?;
                        if p.unit != ustr || vals.len() != n_steps {
                            return None;
                        }
                        let name_ok = match mode {
                            AnalysisMode::AcSaturation => p.name.contains("AC"),
                            AnalysisMode::AfDemag => p.name.contains("AFD"),
                            _ => true,
                        };
                        name_ok.then_some(i)
                    });
                    if let Some(i) = matched_idx {
                        let all_match = !self.sync_x_all
                            || ds.specimen_order.iter().all(|name| {
                                ds.specimens
                                    .get(name)
                                    .is_some_and(|s| s.len() == n_steps)
                            });
                        if all_match {
                            self.preset_idx = i;
                            self.apply_preset(i);
                            return;
                        }
                    }
                }
            }
        }
        if let Some(u) = desired_unit {
            self.plot_state.x_unit = u;
        }
        self.recompute_analyses(true);
    }

    /// Renders the standalone or shell-level tab (including its own top menu bar).
    pub fn ui_tab(&mut self, ui: &mut Ui) {
        self.ui_contents(ui, true);
    }

    /// Renders only the acquisition workspace panes without a duplicate top menu bar (for embedding inside ARM's sub-tabs).
    pub fn ui_subtab(&mut self, ui: &mut Ui) {
        self.ui_contents(ui, false);
    }

    fn ui_contents(&mut self, ui: &mut Ui, show_menu: bool) {
        let ctx = ui.ctx().clone();
        if show_menu && !self.embedded {
            if !self.update_started {
                self.update_started = true;
                if self.prefs.update_check
                    && std::env::var_os("ARM_CURVE_STUDIO_NO_UPDATE_CHECK").is_none()
                {
                    self.up.check(&ctx, false);
                }
            }
            self.up.poll();
        }
        let was_project = self.projects.path().is_some();
        if self.projects.path().is_some() && !self.projects.editing()
            && ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::R)) {
            self.reload_file();
        }
        if self.projects.ui(ui, &self.last_dir, &self.prefs) {
            if self.prefs.last_file != self.projects.path() {
                self.prefs.last_file = self.projects.path();
                self.prefs.save();
            }
            return;
        }
        if was_project {
            self.prefs.last_file = self.dataset.as_ref().map(|ds| ds.source_path.clone());
            self.prefs.save();
        }
        if !self.projects.editing() {
            self.handle_shortcuts(&ctx);
        }

        // ---- Top Menu Bar ----
        if show_menu {
            egui::Panel::top("curve_menu_bar").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if ui.button("Open .jr6 / .txt...   (Ctrl+O)").clicked() {
                        ui.close();
                        self.choose_and_open_file();
                    }
                    if ui.button("Open Folder...").clicked() {
                        ui.close();
                        self.choose_and_open_folder();
                    }
                    if ui.button("Reload Current File   (Ctrl+R)").clicked() {
                        ui.close();
                        self.reload_file();
                    }
                    if ui.button("Export CSV...   (Ctrl+E)").clicked() {
                        ui.close();
                        self.export_csv_dialog();
                    }
                    if !self.embedded {
                        ui.separator();
                        if ui.button("Quit   (Ctrl+Q)").clicked() {
                            self.save_prefs(&ctx);
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                });
                ui.menu_button("View", |ui| {
                    if ui.button("Reset Plot Zoom   (Esc / Home)").clicked() {
                        ui.close();
                        let plotted = self.build_plotted_specimens();
                        self.plot_state.bounds =
                            Some(compute_auto_bounds(&plotted, &self.plot_state));
                    }
                    ui.checkbox(&mut self.plot_state.box_zoom_mode, "Box Zoom Mode");
                });
                if !self.embedded {
                    ui.menu_button("Settings", |ui| {
                        if ui
                            .checkbox(&mut self.prefs.update_check, "Look for a new version at start")
                            .on_hover_text(
                                "When on, the program asks github.com once at start whether a newer release exists.",
                            )
                            .changed()
                        {
                            self.save_prefs(&ctx);
                        }
                        if ui.button("Check for Updates...").clicked() {
                            ui.close();
                            self.up.check(&ctx, true);
                            self.up.window = true;
                        }
                    });
                }
                ui.menu_button("Help", |ui| {
                    if ui.button("GitHub Releases...").clicked() {
                        ui.close();
                        if std::env::var_os("ROCKMAG_HEADLESS_AUDIT").is_none() {
                            ctx.open_url(egui::OpenUrl::new_tab(format!(
                                "https://github.com/{}/releases",
                                update::REPO
                            )));
                        }
                    }
                    if ui.button("About ARM Curve Studio").clicked() {
                        ui.close();
                        self.about_open = true;
                    }
                    ui.separator();
                    crate::icon::shortcut_rows(ui);
                });

                if let Some(err) = self.error_banner.clone() {
                    let pal = ui_palette(ui);
                    ui.separator();
                    ui.colored_label(pal.bad, format!("⚠ {err}"));
                    if ui.small_button("Dismiss").clicked() {
                        self.error_banner = None;
                    }
                }
                if !self.embedded {
                    self.update_indicator(ui);
                }
            });
            });
        }

        if show_menu && !self.embedded {
            self.update_window(&ctx);
        }
        if show_menu {
            self.about_window(&ctx);
            self.specimen_setup(ui, true);
        }

        // ---- Single-file Top Toolbar (AMS / TX blueprint) ----
        let last_dir = self.last_dir.clone();
        egui::Panel::top("arm_curve_toolbar")
            .show_separator_line(true)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    self.projects.project_menu(ui, &last_dir);
                    ui.separator();
                    ui.label(RichText::new("Curve:").strong());
                    let mut picked_view = None;
                    for &(mode, label, tip) in CURVE_VIEWS {
                        if ui
                            .add(egui::Button::selectable(
                                self.analysis_mode == mode,
                                label,
                            ))
                            .on_hover_text(tip)
                            .clicked()
                        {
                            picked_view = Some(mode);
                        }
                    }
                    if let Some(mode) = picked_view {
                        self.switch_curve_view(mode);
                    }
                    ui.separator();
                    ui.toggle_value(&mut self.inspector_open, "Step data & fit");
                    if ui.button("Reset Zoom").clicked() {
                        let plotted = self.build_plotted_specimens();
                        self.plot_state.bounds =
                            Some(compute_auto_bounds(&plotted, &self.plot_state));
                    }
                    ui.toggle_value(&mut self.plot_state.box_zoom_mode, "Box Zoom");
                    ui.separator();
                    if ui.button("◀ Prev (Q)").clicked() {
                        self.select_specimen_by_offset(-1);
                    }
                    if ui.button("Next (E) ▶").clicked() {
                        self.select_specimen_by_offset(1);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        info_tip(
                            ui,
                            "Drag to pan · Scroll to zoom · Double-click or Esc to reset · Hold Alt for cursor readout.\nHover the plot and press Ctrl+Shift+Space to pop it out fullscreen.",
                        );
                    });
                });
            });

        // ---- Bottom Status Bar ----
        egui::Panel::bottom("curve_status_bar").show(ui, |ui| {
            let pal = ui_palette(ui);
            ui.horizontal(|ui| {
                ui.colored_label(pal.muted, &self.status_msg);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let alt_txt = self
                        .plot_state
                        .last_alt_readout
                        .as_deref()
                        .unwrap_or("Alt Cursor: hold Alt over plot");
                    ui.colored_label(
                        pal.accent,
                        RichText::new(alt_txt).strong(),
                    );
                    ui.separator();
                    ui.colored_label(
                        pal.muted,
                        RichText::new("Volume-independent").size(11.0),
                    )
                    .on_hover_text(
                        "Linearity rollover and AC saturation are volume-independent \
                         (normalized shapes & ratios are identical for 15 mm cubes and 10 cm³ standards).",
                    );
                });
            });
        });

        // ---- Leftmost File Tree Bar (like AMS/TX) ----
        crate::tree::draw_file_tree(self, ui);

        // ---- Left Sidebar ----
        egui::Panel::left("curve_left_sidebar")
            .default_size(255.0)
            .size_range(220.0..=360.0)
            .show(ui, |ui| {
                ScrollArea::vertical().show(ui, |ui| {
                    // 1. Data File
                    group_frame(ui, "Data File", |ui| {
                        if let Some(ds) = self.dataset.as_ref() {
                            let fname = ds
                                .source_path
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("file");
                            ui.colored_label(
                                if ui.ctx().global_style().visuals.dark_mode {
                                    Color32::from_rgb(147, 197, 253)
                                } else {
                                    Color32::from_rgb(30, 64, 175)
                                },
                                RichText::new(fname).strong(),
                            );
                            let mut meta = format!("{} specimen(s)", ds.specimens.len());
                            if let Some(txt) = ds.companion_txt.as_ref() {
                                let tname =
                                    txt.file_name().and_then(|s| s.to_str()).unwrap_or("txt");
                                meta.push_str(&format!(" • + {tname} (Prec/Sub-spins)"));
                            }
                            ui.colored_label(
                                ui_palette(ui).muted,
                                RichText::new(meta).size(11.0),
                            );
                        } else {
                            ui.colored_label(
                                if ui.ctx().global_style().visuals.dark_mode {
                                    Color32::from_rgb(147, 197, 253)
                                } else {
                                    Color32::from_rgb(30, 64, 175)
                                },
                                "No file loaded (drop .jr6 or .txt here)",
                            );
                        }
                        ui.add_space(4.0);
                        // Opening lives in the File menu at the top (Ctrl+O and drag-and-drop work
                        // everywhere); the leftmost Files bar keeps its Open buttons only while nothing
                        // is loaded. This card keeps Reload so the same affordance is never advertised
                        // twice side by side.
                        if ui.button("Reload").clicked() {
                            self.reload_file();
                        }
                    });

                    ui.add_space(6.0);

                    // 2. Specimens
                    group_frame(ui, "Specimens (Q / E to switch)", |ui| {
                        let xunit = self.plot_state.x_unit.label().to_string();
                        let mut check_changed = false;
                        let mut active_changed = false;

                        ScrollArea::vertical()
                            .id_salt("spec_list")
                            .max_height(155.0)
                            .show(ui, |ui| {
                                if let Some(ds) = self.dataset.as_ref() {
                                    for name in &ds.specimen_order {
                                        let steps_len =
                                            ds.specimens.get(name).map_or(0, Vec::len);
                                        let col = self
                                            .specimen_colors
                                            .get(name)
                                            .copied()
                                            .unwrap_or(SPECIMEN_COLORS[0]);
                                        let tag = if let Some(ana) = self.analyses.get(name) {
                                            match ana.mode {
                                                EffectiveMode::AcSaturation => {
                                                    if let Some(sx) = ana.sat_x {
                                                        format!("sat {} {xunit}", fmt_compact(sx))
                                                    } else {
                                                        format!("{steps_len} pts")
                                                    }
                                                }
                                                EffectiveMode::AfDemag => {
                                                    if let Some(sx) = ana.sat_x {
                                                        format!("wipe {} {xunit}", fmt_compact(sx))
                                                    } else {
                                                        format!("{steps_len} pts")
                                                    }
                                                }
                                                EffectiveMode::DcLinearity if ana.is_acquisition => {
                                                    if let Some(lx) = ana.last_linear_x {
                                                        format!(
                                                            "lin ≤ {} {xunit}",
                                                            fmt_compact(lx)
                                                        )
                                                    } else {
                                                        format!("{steps_len} pts")
                                                    }
                                                }
                                                _ => format!("{steps_len} pts"),
                                            }
                                        } else {
                                            format!("{steps_len} pts")
                                        };
                                        let is_act = self.active_specimen.as_ref() == Some(name);
                                        let mut checked = self.checked_specimens.contains(name);

                                        ui.horizontal(|ui| {
                                            if ui.checkbox(&mut checked, "").changed() {
                                                if checked {
                                                    self.checked_specimens.insert(name.clone());
                                                } else {
                                                    self.checked_specimens.remove(name);
                                                }
                                                check_changed = true;
                                            }
                                            let label = RichText::new(format!("{name}  [{tag}]"))
                                                .color(col);
                                            if ui.selectable_label(is_act, label).clicked() {
                                                self.active_specimen = Some(name.clone());
                                                self.selected_step_idx = None;
                                                self.plot_state.selected_step = None;
                                                active_changed = true;
                                            }
                                        });
                                    }
                                }
                            });

                        if check_changed {
                            self.recompute_analyses(true);
                        } else if active_changed {
                            self.sync_x_textbox_and_drafts();
                            self.recompute_analyses(false);
                        }

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if ui.button("Check All").clicked() {
                                if let Some(ds) = self.dataset.as_ref() {
                                    for name in &ds.specimen_order {
                                        self.checked_specimens.insert(name.clone());
                                    }
                                    self.recompute_analyses(true);
                                }
                            }
                            if ui.button("Solo Active").clicked() {
                                if let Some(act) = self.active_specimen.clone() {
                                    self.checked_specimens.clear();
                                    self.checked_specimens.insert(act);
                                    self.recompute_analyses(true);
                                }
                            }
                        });
                    });

                    ui.add_space(6.0);

                    // 3. Plot & Analysis Controls
                    group_fold(ui, "Plot & Analysis Controls", "controls", |ui| {
                        let mut reset_needed = false;
                        let mut recompute_needed = false;

                        ui.horizontal(|ui| {
                            ui.label("Analysis:");
                            let mut picked_mode = self.analysis_mode;
                            egui::ComboBox::from_id_salt("analysis_mode")
                                .selected_text(self.analysis_mode.label())
                                .show_ui(ui, |ui| {
                                    for am in AnalysisMode::ALL {
                                        if ui
                                            .selectable_value(&mut picked_mode, am, am.label())
                                            .changed()
                                        {
                                            // Defer switch until after ComboBox closure drops borrows.
                                        }
                                    }
                                });
                            if picked_mode != self.analysis_mode {
                                self.switch_curve_view(picked_mode);
                            }
                        });

                        ui.horizontal(|ui| {
                            ui.label("Y Metric:");
                            egui::ComboBox::from_id_salt("y_metric")
                                .selected_text(self.plot_state.y_metric.label())
                                .show_ui(ui, |ui| {
                                    for m in YMetric::ALL {
                                        if ui
                                            .selectable_value(
                                                &mut self.plot_state.y_metric,
                                                m,
                                                m.label(),
                                            )
                                            .changed()
                                        {
                                            reset_needed = true;
                                        }
                                    }
                                });
                        });

                        ui.horizontal(|ui| {
                            ui.label("Fit Zero:");
                            egui::ComboBox::from_id_salt("fit_zero")
                                .selected_text(self.fit_zero_mode.label())
                                .show_ui(ui, |ui| {
                                    for fz in FitZeroMode::ALL {
                                        if ui
                                            .selectable_value(
                                                &mut self.fit_zero_mode,
                                                fz,
                                                fz.label(),
                                            )
                                            .changed()
                                        {
                                            recompute_needed = true;
                                        }
                                    }
                                });
                        });

                        if ui
                            .checkbox(&mut self.subtract_step0, "Subtract Step 0 Baseline")
                            .changed()
                        {
                            reset_needed = true;
                        }
                        if ui
                            .checkbox(&mut self.plot_state.log_y, "Log Y Scale")
                            .changed()
                        {
                            reset_needed = true;
                        }
                        if ui
                            .checkbox(
                                &mut self.plot_state.symlog_x,
                                "Symlog X Scale (expand 0–100)",
                            )
                            .changed()
                        {
                            reset_needed = true;
                        }
                        if ui
                            .checkbox(
                                &mut self.plot_state.show_linear_fit,
                                "Show Fit / Saturation Overlay",
                            )
                            .changed()
                        {
                            recompute_needed = true;
                        }
                        if ui
                            .checkbox(
                                &mut self.plot_state.show_sub_panel,
                                "Show Deviation / Slope Sub-plot",
                            )
                            .changed()
                        {
                            reset_needed = true;
                        }
                        ui.horizontal(|ui| {
                            ui.label("Sub-plot:");
                            egui::ComboBox::from_id_salt("sub_mode")
                                .selected_text(self.plot_state.sub_mode.label())
                                .show_ui(ui, |ui| {
                                    for sm in SubPlotMode::ALL {
                                        if ui
                                            .selectable_value(
                                                &mut self.plot_state.sub_mode,
                                                sm,
                                                sm.label(),
                                            )
                                            .changed()
                                        {
                                            reset_needed = true;
                                        }
                                    }
                                });
                        });
                        ui.checkbox(
                            &mut self.plot_state.show_err_bars,
                            "Show Prec Error Bars (.txt)",
                        );

                        ui.horizontal(|ui| {
                            ui.label("Dev Tol:");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut self.dev_tol_pct)
                                        .range(1.0..=50.0)
                                        .speed(0.5)
                                        .suffix(" %"),
                                )
                                .changed()
                            {
                                recompute_needed = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Slope Drop:");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut self.slope_drop_tol_pct)
                                        .range(5.0..=75.0)
                                        .speed(0.5)
                                        .suffix(" %"),
                                )
                                .changed()
                            {
                                recompute_needed = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("AC Sat Target:");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut self.sat_target_pct)
                                        .range(80.0..=99.5)
                                        .speed(0.5)
                                        .suffix(" %"),
                                )
                                .changed()
                            {
                                recompute_needed = true;
                            }
                        });

                        if reset_needed {
                            self.recompute_analyses(true);
                        } else if recompute_needed {
                            self.recompute_analyses(false);
                        }
                    });

                    ui.add_space(6.0);

                    // 4. Volume Correction (REMA6W)
                    group_fold(ui, "Volume Correction (REMA6W)", "volume", |ui| {
                        if ui.button("Specimen type and volume…").clicked() {
                            self.edit_specimen();
                        }
                        let mut vol_changed = false;
                        if ui
                            .checkbox(&mut self.vol_corr_enabled, "Scale M by V_assumed / V_actual")
                            .changed()
                        {
                            vol_changed = true;
                        }
                        ui.horizontal(|ui| {
                            ui.label("Ref/Act [cm³]:");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut self.vol_assumed)
                                        .range(0.01..=100.0)
                                        .speed(0.05)
                                        .fixed_decimals(3),
                                )
                                .changed()
                            {
                                vol_changed = true;
                            }
                            ui.label("/");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut self.vol_actual)
                                        .range(0.01..=100.0)
                                        .speed(0.05)
                                        .fixed_decimals(3),
                                )
                                .changed()
                            {
                                vol_changed = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            if ui.small_button("15 mm cube").clicked() {
                                self.prefs.specimen_kind = "Cube".into();
                                self.vol_actual = 3.375;
                                self.vol_corr_enabled = true;
                                vol_changed = true;
                            }
                            if ui.small_button("20 mm cube").clicked() {
                                self.prefs.specimen_kind = "Cube".into();
                                self.vol_actual = 8.0;
                                self.vol_corr_enabled = true;
                                vol_changed = true;
                            }
                            if ui.small_button("Off (10)").clicked() {
                                self.vol_actual = 10.0;
                                self.vol_corr_enabled = false;
                                vol_changed = true;
                            }
                        });

                        let pal = ui_palette(ui);
                        let vscale = self.volume_scale();
                        if self.vol_corr_enabled {
                            ui.colored_label(
                                pal.good,
                                RichText::new(format!(
                                    "Factor: ×{vscale:.4} ({:.3} / {:.3} cm³)",
                                    self.vol_assumed, self.vol_actual
                                ))
                                .size(11.0),
                            );
                        } else {
                            ui.colored_label(
                                pal.muted,
                                RichText::new("Factor: ×1.0000 (raw file values)").size(11.0),
                            );
                        }
                        ui.colored_label(
                            pal.muted,
                            RichText::new("Curves are volume-independent (only |M| scales).").size(10.5),
                        );

                        if vol_changed {
                            self.commit_volume(ui.ctx());
                        }
                    });

                    ui.add_space(6.0);

                    // 5. X-Axis Field Sequence
                    group_fold(ui, "X-Axis Field Sequence", "xaxis", |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Unit:");
                            egui::ComboBox::from_id_salt("x_unit")
                                .selected_text(self.plot_state.x_unit.label())
                                .show_ui(ui, |ui| {
                                    for u in XUnit::ALL {
                                        if ui
                                            .selectable_value(
                                                &mut self.plot_state.x_unit,
                                                u,
                                                u.label(),
                                            )
                                            .changed()
                                        {
                                            self.recompute_analyses(true);
                                        }
                                    }
                                });
                        });
                        ui.horizontal(|ui| {
                            ui.label("Preset:");
                            let mut picked_preset: Option<usize> = None;
                            egui::ComboBox::from_id_salt("x_preset")
                                .selected_text(X_PRESETS[self.preset_idx].name)
                                .width(185.0)
                                .show_ui(ui, |ui| {
                                    for (i, p) in X_PRESETS.iter().enumerate() {
                                        if ui
                                            .selectable_value(&mut self.preset_idx, i, p.name)
                                            .changed()
                                        {
                                            picked_preset = Some(i);
                                        }
                                    }
                                });
                            if let Some(i) = picked_preset {
                                self.apply_preset(i);
                            }
                        });

                        if let Some(ds) = self.dataset.as_ref() {
                            if !ds.x_source_note.is_empty() {
                                ui.colored_label(
                                    ui_palette(ui).warn,
                                    RichText::new(&ds.x_source_note).size(11.0),
                                );
                            }
                        }

                        let resp = ui.add(
                            TextEdit::singleline(&mut self.x_steps_text)
                                .hint_text("e.g. 0, 25, 50, 100, 200, 300, 400, 500")
                                .desired_width(f32::INFINITY),
                        );
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            self.apply_x_steps_text();
                        }
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut self.sync_x_all, "Sync all specimens");
                            if ui.button("Apply X").clicked() {
                                self.apply_x_steps_text();
                            }
                        });
                    });
                });
            });

        self.inspector(&ctx, "Step data & fit");

        // ---- Center Plot Area ----
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.inner_margin(6.0).fill(ui.visuals().panel_fill))
            .show(ui, |ui| {
                if !show_menu {
                    if let Some(err) = self.error_banner.clone() {
                        let pal = ui_palette(ui);
                        ui.horizontal(|ui| {
                            ui.colored_label(pal.bad, format!("⚠ {err}"));
                            if ui.small_button("Dismiss").clicked() {
                                self.error_banner = None;
                            }
                        });
                    }
                }
                let plotted = self.build_plotted_specimens();
                let vis = ui.visuals().clone();
                let mut selected_pt = None;
                egui::Frame::new()
                    .fill(vis.extreme_bg_color)
                    .stroke(Stroke::new(1.0, vis.widgets.noninteractive.bg_stroke.color))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        let interaction = render_plot(ui, &plotted, &mut self.plot_state);
                        self.plot_state.last_alt_readout = Some(interaction.alt_status_text);
                        selected_pt = interaction.selected_point;
                    });

                if let Some((spec_name, step_idx)) = selected_pt {
                    self.selected_step_idx = Some(step_idx);
                    self.inspector_open = true;
                    if self.active_specimen.as_ref() != Some(&spec_name) {
                        self.active_specimen = Some(spec_name);
                        self.sync_x_textbox_and_drafts();
                        self.recompute_analyses(false);
                    }
                }
            });
    }

    fn inspector(&mut self, ctx: &Context, title: &str) {
        let mut open = self.inspector_open;
        egui::Window::new(title)
            .id(egui::Id::unique("arm_curve_inspector"))
            .open(&mut open)
            .default_size([610.0, 560.0])
            .resizable(true)
            .show(ctx, |ui| {
                // 1. Analysis Suggestion & Fit Range
                group_fold(ui, "Analysis Suggestion & Fit Range", "suggestion", |ui| {
                    info_tip(
                        ui,
                        "How the suggested fit range is chosen: the reason line below names the rule that fired on the measured steps (dc linearity, residual offset, acquisition mode) and the slopes / R² shown are its inputs.",
                    );
                    let xunit = self.plot_state.x_unit.label();
                    if let (Some(ds), Some(act)) =
                        (self.dataset.as_ref(), self.active_specimen.as_ref())
                    {
                        let mut active_mode = EffectiveMode::DcLinearity;
                        if let Some(ana) = self.analyses.get(act) {
                            active_mode = ana.mode;
                            let col = self
                                .specimen_colors
                                .get(act)
                                .copied()
                                .unwrap_or(SPECIMEN_COLORS[0]);
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(col, RichText::new(format!("{act}:")).strong());
                                ui.label(&ana.reason);
                            });
                            if ana.mode == EffectiveMode::DcLinearity && ana.is_acquisition {
                                ui.label(format!(
                                    "Initial fit slope = {} / {xunit}   |   R²(lin) = {:.4}   |   R²(full) = {:.4}",
                                    fmt_readable(ana.slope),
                                    ana.r2_linear,
                                    ana.r2_full,
                                ));
                            }
                            if ana.mode == EffectiveMode::DcLinearity
                                && ana.has_residual_offset
                                && !self.subtract_step0
                                && self.plot_state.y_metric != YMetric::VectorDeltaM
                            {
                                ui.colored_label(
                                    ui_palette(ui).warn,
                                    "Tip: Step 0 has noticeable residual M₀; try Target Axis Mz or Vector ΔM / Subtract Step 0.",
                                );
                            }
                        }

                        // Suite-wide conservative summary across checked specimens
                        match active_mode {
                            EffectiveMode::AcSaturation => {
                                let mut sats: Vec<(&str, f64)> = Vec::new();
                                for name in &ds.specimen_order {
                                    if !self.checked_specimens.contains(name) {
                                        continue;
                                    }
                                    if let Some(ana) = self.analyses.get(name) {
                                        if ana.mode == EffectiveMode::AcSaturation {
                                            if let Some(sx) = ana.sat_x {
                                                sats.push((name.as_str(), sx));
                                            }
                                        }
                                    }
                                }
                                if let Some((max_name, max_x)) = sats
                                    .iter()
                                    .max_by(|a, b| a.1.total_cmp(&b.1))
                                    .copied()
                                {
                                    ui.colored_label(
                                        ui_palette(ui).info,
                                        RichText::new(format!(
                                            "Conservative ACmax across {} checked specimen(s): ≥ {} {xunit} (governed by {max_name}).",
                                            sats.len(),
                                            fmt_compact(max_x),
                                        ))
                                        .size(11.0),
                                    );
                                }
                            }
                            EffectiveMode::AfDemag => {
                                let mut wipes: Vec<(&str, f64)> = Vec::new();
                                for name in &ds.specimen_order {
                                    if !self.checked_specimens.contains(name) {
                                        continue;
                                    }
                                    if let Some(ana) = self.analyses.get(name) {
                                        if ana.mode == EffectiveMode::AfDemag {
                                            if let Some(sx) = ana.sat_x {
                                                wipes.push((name.as_str(), sx));
                                            }
                                        }
                                    }
                                }
                                if let Some((max_name, max_x)) = wipes
                                    .iter()
                                    .max_by(|a, b| a.1.total_cmp(&b.1))
                                    .copied()
                                {
                                    ui.colored_label(
                                        ui_palette(ui).info,
                                        RichText::new(format!(
                                            "Conservative wipe field across {} checked specimen(s): ≥ {} {xunit} (governed by {max_name}).",
                                            wipes.len(),
                                            fmt_compact(max_x),
                                        ))
                                        .size(11.0),
                                    );
                                }
                            }
                            _ => {
                                let mut limits: Vec<(&str, f64)> = Vec::new();
                                for name in &ds.specimen_order {
                                    if !self.checked_specimens.contains(name) {
                                        continue;
                                    }
                                    if let Some(ana) = self.analyses.get(name) {
                                        if ana.mode == EffectiveMode::DcLinearity
                                            && ana.is_acquisition
                                        {
                                            if let Some(lx) = ana.last_linear_x {
                                                limits.push((name.as_str(), lx));
                                            }
                                        }
                                    }
                                }
                                if let Some((min_name, min_x)) = limits
                                    .iter()
                                    .min_by(|a, b| a.1.total_cmp(&b.1))
                                    .copied()
                                {
                                    ui.colored_label(
                                        ui_palette(ui).info,
                                        RichText::new(format!(
                                            "Conservative suite limit across {} checked specimen(s): ≤ {} {xunit} (governed by {min_name}).",
                                            limits.len(),
                                            fmt_compact(min_x),
                                        ))
                                        .size(11.0),
                                    );
                                }
                            }
                        }
                    } else {
                        ui.label("Load a dataset to inspect linearity or saturation.");
                    }

                    ui.add_space(4.0);
                    let max_pts = self
                        .dataset
                        .as_ref()
                        .and_then(|d| {
                            self.active_specimen
                                .as_ref()
                                .and_then(|a| d.specimens.get(a))
                        })
                        .map_or(999, Vec::len)
                        .max(2);
                    let mut fit_changed = false;
                    ui.horizontal(|ui| {
                        if ui
                            .checkbox(&mut self.custom_fit_enabled, "Custom Fit Steps:")
                            .changed()
                        {
                            fit_changed = true;
                        }
                        if ui
                            .add(
                                egui::DragValue::new(&mut self.fit_start_1based)
                                    .range(1..=(max_pts.saturating_sub(1)).max(1)),
                            )
                            .changed()
                        {
                            fit_changed = true;
                        }
                        ui.label("to");
                        if ui
                            .add(egui::DragValue::new(&mut self.fit_end_1based).range(2..=max_pts))
                            .changed()
                        {
                            fit_changed = true;
                        }
                    });
                    if fit_changed {
                        self.recompute_analyses(false);
                    }
                });

                ui.add_space(6.0);

                // 2. Selected Step 3D Vector & Spin Inspector (resizable bottom panel)
                egui::Panel::bottom("curve_vector_inspector")
                    .resizable(true)
                    .default_size(130.0)
                    .size_range(90.0..=320.0)
                    .show(ui, |ui| {
                        ScrollArea::vertical().show(ui, |ui| {
                            group_fold(ui, "Selected Step 3D Vector & Spin Inspector", "inspector", |ui| {
                                let mut text =
                                    "Click a point on the plot or a table row to inspect.".to_string();
                                if let (Some(ds), Some(act)) =
                                    (self.dataset.as_ref(), self.active_specimen.as_ref())
                                {
                                    if let Some(steps) = ds.specimens.get(act) {
                                        if !steps.is_empty() {
                                            let mut by_idx = steps.clone();
                                            by_idx.sort_by_key(|s| s.index);
                                            let target = self
                                                .selected_step_idx
                                                .and_then(|idx| by_idx.iter().find(|s| s.index == idx))
                                                .unwrap_or_else(|| by_idx.last().unwrap());
                                            let vscale = self.volume_scale();
                                            let st0 = &by_idx[0];
                                            let dm = ((target.mx - st0.mx).powi(2)
                                                + (target.my - st0.my).powi(2)
                                                + (target.mz - st0.mz).powi(2))
                                            .sqrt()
                                                * vscale;
                                            let xunit = self.plot_state.x_unit.label();
                                            let decl_str = target
                                                .decl
                                                .map(|d| format!("{d:.1}°"))
                                                .unwrap_or_else(|| "—".into());
                                            let incl_str = target
                                                .incl
                                                .map(|i| format!("{i:.1}°"))
                                                .unwrap_or_else(|| "—".into());
                                            let prec_str = match (target.prec_deg, target.prec_pct) {
                                                (Some(d), Some(p)) => format!("{d:.1}° / {p:.1}%"),
                                                _ => "—".into(),
                                            };
                                            let mode = if target.acq_mode.is_empty() {
                                                "—"
                                            } else {
                                                target.acq_mode.as_str()
                                            };
                                            let vol_tag = if (vscale - 1.0).abs() > 1e-6 {
                                                format!("  [×{vscale:.3} vol]")
                                            } else {
                                                String::new()
                                            };
                                            // Human-readable numbers: fixed decimals while the value is
                                            // readable that way, e-notation only as a fallback for the
                                            // tiny ones. No pipe walls; the columns pad themselves.
                                            let fm_s = |v: f64| -> String {
                                                if v == 0.0 || v.abs() >= 0.001 { format!("{:+.4}", v) } else { format!("{:.2e}", v) }
                                            };
                                            let fm_u = |v: f64| -> String {
                                                if v == 0.0 || v.abs() >= 0.001 { format!("{:.4}", v) } else { format!("{:.2e}", v) }
                                            };
                                            text = format!(
                                                "{act} · Step #{} ({}) · X = {} {xunit}{vol_tag}\n\
                                                 Mx   {}      My   {}      Mz   {}    A/m\n\
                                                 |M|  {}      M_xy {}      ΔM(vs #1) {}    A/m\n\
                                                 Dec {}      Inc {}      Prec {}      Mode {}",
                                                target.index + 1,
                                                target.step_tag,
                                                fmt_compact(target.x_field),
                                                fm_s(target.mx * vscale),
                                                fm_s(target.my * vscale),
                                                fm_s(target.mz * vscale),
                                                fm_u(target.modulus * vscale),
                                                fm_u(target.m_xy() * vscale),
                                                fm_u(dm),
                                                decl_str,
                                                incl_str,
                                                prec_str,
                                                mode,
                                            );
                                            if !target.sub_positions.is_empty() {
                                                text.push('\n');
                                                text.push_str(&format_sub_positions(&target.sub_positions));
                                            }
                                        }
                                    }
                                }
                                ui.label(RichText::new(text).monospace().size(11.0))
                                    .on_hover_text("The selected step's moment vector in specimen coordinates (volume-scaled), its direction and quality, and the three holder-spin offsets.");
                            });
                        });
                    });

                // 3. Step Data Table (scrolls within the inspector)
                group_frame(
                    ui,
                    "Step Data Table (Active Specimen — Edit Field Cells Live)",
                    |ui| {
                        let mut pending_commit: Option<(usize, f64)> = None;
                        let mut clicked_step: Option<usize> = None;

                        if let (Some(ds), Some(act)) =
                            (self.dataset.as_ref(), self.active_specimen.as_ref())
                        {
                            if let Some(steps) = ds.specimens.get(act) {
                                let ordered = sort_steps(steps);
                                let vscale = self.volume_scale();
                                let ymax = ordered
                                    .iter()
                                    .map(|s| s.modulus * vscale)
                                    .fold(0.0_f64, f64::max)
                                    .max(1e-30);
                                let ana = self.analyses.get(act);

                                ScrollArea::both()
                                    .id_salt("step_table")
                                    .max_height((ui.available_height() - 36.0).max(120.0))
                                    .show(ui, |ui| {
                                        egui::Grid::new("step_data_grid")
                                            .striped(true)
                                            .spacing([6.0, 4.0])
                                            .show(ui, |ui| {
                                                let pal = ui_palette(ui);
                                                for h in [
                                                    "#", "Field", "Tag", "|M|", "Norm", "Mz",
                                                    "dY/dX", "Dev%", "Prec",
                                                ] {
                                                    ui.colored_label(
                                                        pal.muted,
                                                        RichText::new(h).strong().size(11.0),
                                                    );
                                                }
                                                ui.end_row();

                                                for (row, st) in ordered.iter().enumerate() {
                                                    let is_sel =
                                                        self.selected_step_idx == Some(st.index);
                                                    let idx_lbl = RichText::new(format!(
                                                        "{}",
                                                        st.index + 1
                                                    ))
                                                    .size(11.0);
                                                    if ui
                                                        .selectable_label(is_sel, idx_lbl)
                                                        .clicked()
                                                    {
                                                        clicked_step = Some(st.index);
                                                    }

                                                    let draft = self
                                                        .field_drafts
                                                        .entry(st.index)
                                                        .or_insert_with(|| fmt_compact(st.x_field));
                                                    let edit = ui.add(
                                                        TextEdit::singleline(draft)
                                                            .desired_width(46.0)
                                                            .font(FontId::monospace(11.0)),
                                                    );
                                                    if edit.lost_focus() {
                                                        if let Ok(v) = draft.trim().parse::<f64>() {
                                                            if v.is_finite()
                                                                && (v - st.x_field).abs() > 1e-12
                                                            {
                                                                pending_commit = Some((st.index, v));
                                                            }
                                                        } else {
                                                            *draft = fmt_compact(st.x_field);
                                                        }
                                                    }

                                                    if ui
                                                        .selectable_label(
                                                            is_sel,
                                                            RichText::new(&st.step_tag).size(11.0),
                                                        )
                                                        .clicked()
                                                    {
                                                        clicked_step = Some(st.index);
                                                    }
                                                    let mod_val = st.modulus * vscale;
                                                    ui.label(
                                                        RichText::new(fmt_readable(mod_val))
                                                            .monospace()
                                                            .size(11.0),
                                                    );
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{:.3}",
                                                            mod_val / ymax
                                                        ))
                                                        .monospace()
                                                        .size(11.0),
                                                    );
                                                    ui.label(
                                                        RichText::new(fmt_readable(st.mz * vscale))
                                                            .monospace()
                                                            .size(11.0),
                                                    );

                                                    let slp = ana
                                                        .and_then(|a| a.local_slopes.get(row).copied())
                                                        .unwrap_or(f64::NAN);
                                                    ui.label(
                                                        RichText::new(fmt_readable(slp))
                                                            .monospace()
                                                            .size(11.0),
                                                    );

                                                    let dev = ana
                                                        .and_then(|a| a.dev_pct.get(row).copied())
                                                        .unwrap_or(f64::NAN);
                                                    let has_dev = ana.is_some_and(|a| a.is_acquisition)
                                                        && dev.is_finite();
                                                    let dev_str = if has_dev {
                                                        format!("{dev:+.1}%")
                                                    } else {
                                                        "—".to_string()
                                                    };
                                                    let dev_col = if has_dev && row > 0 {
                                                        let in_lin = dev.abs() <= self.dev_tol_pct
                                                            && ana.is_some_and(|a| {
                                                                a.last_linear_idx
                                                                    .is_none_or(|li| row <= li)
                                                            });
                                                        if in_lin {
                                                            ui_palette(ui).good
                                                        } else {
                                                            ui_palette(ui).bad
                                                        }
                                                    } else {
                                                        ui_palette(ui).text
                                                    };
                                                    ui.colored_label(
                                                        dev_col,
                                                        RichText::new(dev_str)
                                                            .monospace()
                                                            .size(11.0),
                                                    );

                                                    let prec =
                                                        match (st.prec_deg, st.prec_pct) {
                                                            (Some(d), Some(p)) => {
                                                                format!("{d:.1}° / {p:.1}%")
                                                            }
                                                            _ => "—".to_string(),
                                                        };
                                                    ui.label(
                                                        RichText::new(prec).monospace().size(11.0),
                                                    );
                                                    ui.end_row();
                                                }
                                            });
                                    });
                            }
                        } else {
                            ui.label("No active specimen.");
                        }

                        if let Some(idx) = clicked_step {
                            self.selected_step_idx = Some(idx);
                            if let Some(act) = self.active_specimen.clone() {
                                self.plot_state.selected_step = Some((act, idx));
                            }
                        }
                        if let Some((idx, new_x)) = pending_commit {
                            self.commit_single_step_x(idx, new_x);
                        }

                        ui.add_space(4.0);
                        if ui.button("Export Analyzed CSV...").clicked() {
                            self.export_csv_dialog();
                        }
                    },
                );
            });

        self.inspector_open = open;
    }
}

#[derive(Clone, Copy)]
struct UiPalette {
    good: Color32,
    warn: Color32,
    bad: Color32,
    accent: Color32,
    info: Color32,
    muted: Color32,
    text: Color32,
    btn_primary: Color32,
}

fn ui_palette(ui: &Ui) -> UiPalette {
    if ui.ctx().global_style().visuals.dark_mode {
        UiPalette {
            good: Color32::from_rgb(52, 211, 153),
            warn: Color32::from_rgb(251, 191, 36),
            bad: Color32::from_rgb(248, 113, 113),
            accent: Color32::from_rgb(56, 189, 248),
            info: Color32::from_rgb(147, 197, 253),
            muted: Color32::from_rgb(156, 163, 175),
            text: Color32::from_rgb(229, 231, 235),
            btn_primary: Color32::from_rgb(29, 78, 216),
        }
    } else {
        UiPalette {
            good: Color32::from_rgb(21, 128, 61),
            warn: Color32::from_rgb(180, 83, 9),
            bad: Color32::from_rgb(185, 28, 28),
            accent: Color32::from_rgb(3, 105, 161),
            info: Color32::from_rgb(30, 64, 175),
            muted: Color32::from_rgb(71, 85, 105),
            text: Color32::from_rgb(15, 23, 42),
            btn_primary: Color32::from_rgb(37, 99, 235),
        }
    }
}

/// A sidebar card that folds away behind its own title row (▸/▾), for the panels that are not the
/// main event of the tab. Which keys sit open lives in `settings.txt` (`open_sections=`); nothing is
/// listed by default, so a first run sees only the file tree, the specimen selector and this header.
/// Which sidebar cards the user has opened by hand. Kept outside `ArmCurveApp` because the card
/// bodies borrow the app itself; this store reads and writes `settings.txt` (`open_sections=`)
/// directly, so folding costs no lifetime gymnastics at the call sites.
fn fold_open(key: &str) -> bool {
    Prefs::load().open_sections.split('|').any(|k| k == key)
}

fn fold_set_open(key: &str, open: bool) {
    let mut p = Prefs::load();
    let parts: Vec<String> = p.open_sections.split('|').filter(|s| !s.is_empty() && *s != key).map(String::from).collect();
    if open {
        let mut with = parts;
        with.push(key.to_string());
        p.open_sections = with.join("|");
    } else {
        p.open_sections = parts.join("|");
    }
    p.save();
}

/// Hover-only circled-i like the AMS/ARM row explanations: same drawn raster, centred, no chrome.
pub(super) fn info_tip(ui: &mut Ui, text: &str) {
    let fs = ui.style().text_styles.get(&egui::TextStyle::Body).map_or(14.0, |f| f.size);
    // /0.86: the raster's ring fills 86% of its quad
    let d = (fs * 0.60 + 1.2).clamp(10.0, 26.0);
    let cell = egui::vec2((d + 3.0).max(16.0), (d + 3.0).max(14.0));
    let (rect, resp) = ui.allocate_exact_size(cell, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let tex = crate::icon::info_icon_texture(ui.ctx(), ui.visuals().dark_mode);
        let col = if resp.hovered() {
            ui.visuals().strong_text_color()
        } else {
            { let c = ui.visuals().text_color(); egui::Color32::from_rgba_unmultiplied_const(c.r(), c.g(), c.b(), 215) }
        };
        ui.painter().image(
            tex.id(),
            egui::Rect::from_center_size(rect.center(), egui::vec2(d, d)),
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0)),
            col,
        );
    }
    resp.on_hover_ui(|ui| {
        ui.set_max_width(380.0);
        ui.label(text);
    });
}

/// Compact TX-style rounded badge pill.
pub(super) fn pill_badge(ui: &mut Ui, text: &str, bg: Color32, fg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(egui::CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.5).strong().color(fg));
        });
}

/// AMS-style 30 px collapsed sidebar strip with expand button and vertical label.
pub(super) fn collapsed_strip(
    ui: &mut Ui,
    id: &'static str,
    tip: &str,
    vertical_label: &str,
    open: &mut bool,
) {
    egui::Panel::left(id)
        .resizable(false)
        .exact_size(30.0)
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(2.0);
                if ui.small_button("\u{bb}").on_hover_text(tip).clicked() {
                    *open = true;
                }
                ui.add_space(8.0);
                let resp = ui.add(
                    egui::Label::new(RichText::new(vertical_label).small().weak())
                        .selectable(false)
                        .sense(egui::Sense::click()),
                );
                if resp.on_hover_text(tip).clicked() {
                    *open = true;
                }
            });
        });
}

fn group_fold(ui: &mut Ui, title: &str, key: &'static str, add_contents: impl FnOnce(&mut Ui)) {
    let mut open = fold_open(key);
    let h = 22.0;
    let (rect, resp) = ui.allocate_exact_size(egui::Vec2::new(ui.available_width(), h), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let arrow = if open { "▾" } else { "▸" };
        ui.painter().text(
            rect.left_top() + egui::Vec2::new(4.0, h * 0.5),
            egui::Align2::LEFT_CENTER,
            format!("{arrow}  {title}"),
            egui::FontId::proportional(13.0),
            ui.visuals().hyperlink_color,
        );
    }
    if resp.clicked() {
        fold_set_open(key, !open);
        open = !open;
    }
    if !open {
        return;
    }
    let vis = ui.visuals().clone();
    egui::Frame::group(ui.style())
        .fill(vis.window_fill)
        .stroke(Stroke::new(1.0, vis.widgets.noninteractive.bg_stroke.color))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
}

fn group_frame(ui: &mut Ui, title: &str, add_contents: impl FnOnce(&mut Ui)) {
    let vis = ui.visuals().clone();
    egui::Frame::group(ui.style())
        .fill(vis.window_fill)
        .stroke(Stroke::new(1.0, vis.widgets.noninteractive.bg_stroke.color))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.colored_label(
                vis.hyperlink_color,
                RichText::new(title).strong().size(12.0),
            );
            ui.add_space(4.0);
            add_contents(ui);
        });
}

fn apply_dark_style(ctx: &Context) {
    apply_blueprint_style(ctx, true);
}

/// Light counterpart of apply_dark_style, sharing the exact AMS/TX/ARM design tokens.
fn apply_light_style(ctx: &Context) {
    apply_blueprint_style(ctx, false);
}

fn apply_blueprint_style(ctx: &Context, dark: bool) {
    // Pin the egui theme slot so an OS-theme report from winit can never resolve to a
    // different style slot than the one we write below (same fix as AMS and ARM tabs).
    ctx.set_theme(if dark {
        egui::ThemePreference::Dark
    } else {
        egui::ThemePreference::Light
    });
    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    let accent = if dark {
        Color32::from_rgb(106, 160, 255)
    } else {
        Color32::from_rgb(59, 130, 246)
    };
    v.selection.bg_fill = if dark {
        Color32::from_rgb(34, 58, 104)
    } else {
        accent.gamma_multiply(0.35)
    };
    v.selection.stroke = Stroke::new(1.0, accent);
    v.hyperlink_color = accent;
    let r = egui::CornerRadius::same(6);
    v.widgets.noninteractive.corner_radius = r;
    v.widgets.inactive.corner_radius = r;
    v.widgets.hovered.corner_radius = r;
    v.widgets.active.corner_radius = r;
    v.window_corner_radius = egui::CornerRadius::same(10);
    v.menu_corner_radius = egui::CornerRadius::same(8);
    if dark {
        let c = |h: u32| Color32::from_rgb((h >> 16) as u8, (h >> 8) as u8, h as u8);
        v.panel_fill = c(0x16181d);
        v.window_fill = c(0x171a1f);
        v.window_stroke = Stroke::new(1.0, c(0x333842));
        v.extreme_bg_color = c(0x111317);
        v.faint_bg_color = c(0x1b1e24);
        v.code_bg_color = c(0x1e2228);
        v.widgets.noninteractive.bg_fill = c(0x171a1f);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, c(0x262a31));
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, c(0xd9dce1));
        v.widgets.inactive.bg_fill = c(0x1e2228);
        v.widgets.inactive.weak_bg_fill = c(0x1e2228);
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, c(0x2b3039));
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, c(0xd9dce1));
        v.widgets.hovered.bg_fill = c(0x262a31);
        v.widgets.hovered.weak_bg_fill = c(0x262a31);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, c(0x36508a));
        v.widgets.hovered.fg_stroke = Stroke::new(1.0, c(0xf0f2f5));
        v.widgets.active.bg_fill = c(0x333842);
        v.widgets.active.weak_bg_fill = c(0x333842);
        v.widgets.active.bg_stroke = Stroke::new(1.0, accent);
        v.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
        v.widgets.open.bg_fill = c(0x262a31);
        v.widgets.open.weak_bg_fill = c(0x262a31);
        v.popup_shadow.color = Color32::from_black_alpha(90);
        v.window_shadow.color = Color32::from_black_alpha(90);
    } else {
        v.panel_fill = Color32::from_rgb(244, 246, 249);
        v.window_fill = Color32::WHITE;
        v.extreme_bg_color = Color32::WHITE;
        v.faint_bg_color = Color32::from_rgb(236, 240, 245);
    }
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::Vec2::new(6.0, 5.0);
        s.spacing.button_padding = egui::Vec2::new(8.0, 4.0);
    });
}

/// The instrument's holder-spin lines keep their own ragged spacing; joining them into one run made
/// the sidebar wrap mid-table and the columns stopped meaning anything. Rebuild them as an aligned
/// mini-table instead: one entry per line, numeric columns right-aligned to the widest cell in that
/// column, position label left-aligned. Lines stay short enough never to wrap in the sidebar.
pub fn format_sub_positions(entries: &[String]) -> String {
    let rows: Vec<Vec<String>> = entries
        .iter()
        .map(|e| e.split_whitespace().map(str::to_string).collect())
        .collect();
    if rows.is_empty() {
        return String::new();
    }
    let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    let widths: Vec<usize> = (0..ncols)
        .map(|c| {
            rows.iter()
                .filter_map(|r| r.get(c))
                .map(|t| t.chars().count())
                .max()
                .unwrap_or(1)
                .min(if c == 0 { 6 } else { 12 })
        })
        .collect();
    let align = |cell: &str, width: usize, left: bool| -> String {
        let pad = " ".repeat(width.saturating_sub(cell.chars().count()));
        if left {
            format!("{cell}{pad}")
        } else {
            format!("{pad}{cell}")
        }
    };
    let mut out = String::from("3-Pos Holder Spins:\n");
    // Column header only when the entries actually look like pos + coordinates.
    if ncols >= 2 {
        let names = ["pos", "x", "y", "z"];
        let mut line = String::new();
        for c in 0..ncols {
            let name = names.get(c).copied().unwrap_or("");
            line.push_str(&align(name, widths[c], c == 0));
            if c + 1 < ncols {
                line.push_str("  ");
            }
        }
        out.push_str("   ");
        out.push_str(line.trim_end());
        out.push('\n');
    }
    for r in &rows {
        let mut line = String::new();
        for c in 0..ncols {
            let cell = r.get(c).map(String::as_str).unwrap_or("");
            line.push_str(&align(cell, widths[c], c == 0));
            if c + 1 < ncols {
                line.push_str("  ");
            }
        }
        out.push_str("   ");
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::format_sub_positions;

    /// Raw instrument spacing must not survive into the sidebar: one entry per line, numeric columns
    /// aligned to a common right edge, and no run-on join that can wrap mid-table.
    #[test]
    fn sub_positions_form_an_aligned_table() {
        let entries = vec![
            "1  -0.25 2.17".to_string(),
            "2     -0.05   2.18".to_string(),
            "3       0.5    -0.04".to_string(),
        ];
        let out = format_sub_positions(&entries);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], "3-Pos Holder Spins:", "{out}");
        assert_eq!(lines.len(), 5, "{out}"); // title + header + one line per entry
        let c17 = lines[2].find("2.17").expect("entry 1 x on its own line");
        let c18 = lines[3].find("2.18").expect("entry 2 y on its own line");
        assert_eq!(c17, c18, "columns must share a right edge:\n{out}");
        assert!(lines.iter().all(|l| l.chars().count() <= 40), "{out}");
        assert!(!out.contains("  |  "), "{out}");
        assert_eq!(format_sub_positions(&[]), "");
    }
}
mod project;
mod specimen;
