//! The main window: menus, the Preview / Browser / Group statistics / Anisotropy pages, the specimen views and the
//! side panels. Windows (Settings, tools, GED editor) are in `tools.rs`, Group statistics in `group.rs`, the
//! remanence anisotropy page in `aniso_ui.rs`.

use crate::plots::{self, Marker, Pal};
use crate::prefs::Prefs;
use arm_core::dir::*;
use arm_core::fit::{self, Anchor, LineFit, PlaneFit};
use arm_core::model::*;
use arm_core::orient::Coord;
use arm_core::stats::{self, Fisher};
use egui::{Align, Align2, Color32, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use std::path::{Path, PathBuf};

/// The page tabs of the strip under the menu bar, in order.
pub const MODE_TABS: &[(Mode, &str)] = &[
    (Mode::Browser, "Set plots"),
    (Mode::Group, "Group statistics"),
    (Mode::Acquisition, "Acquisition test"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Browser,
    Group,
    Aniso,
    Acquisition,
}

/// The tokens of the `page=` line of settings.txt: mode:tab:coord, so the page of the last session comes back.
pub fn mode_token(m: Mode) -> &'static str {
    match m {
        Mode::Browser => "browser",
        Mode::Group => "group",
        Mode::Aniso => "aniso",
        Mode::Acquisition => "acquisition",
    }
}

pub fn mode_from_token(s: &str) -> Option<Mode> {
    match s {
        "preview" | "browser" => Some(Mode::Browser),
        "group" => Some(Mode::Group),
        "aniso" => Some(Mode::Aniso),
        "acquisition" | "curve" | "arm-curve" => Some(Mode::Acquisition),
        _ => None,
    }
}

pub fn tab_token(t: Tab) -> &'static str {
    match t {
        Tab::Overview => "overview",
        Tab::Module => "module",
        Tab::Xyz => "xyz",
        Tab::Pca => "pca",
        Tab::Great => "great",
        Tab::Edit => "edit",
    }
}

pub fn tab_from_token(s: &str) -> Option<Tab> {
    match s {
        "overview" => Some(Tab::Overview),
        "module" => Some(Tab::Module),
        "xyz" => Some(Tab::Xyz),
        "pca" => Some(Tab::Pca),
        "great" => Some(Tab::Great),
        "edit" => Some(Tab::Edit),
        _ => None,
    }
}

pub fn coord_token(c: Coord) -> &'static str {
    match c {
        Coord::Spec => "spec",
        Coord::Geo => "geo",
        Coord::Tilt => "tilt",
        Coord::Full => "full",
    }
}

pub fn coord_from_token(s: &str) -> Option<Coord> {
    match s {
        "spec" => Some(Coord::Spec),
        "geo" => Some(Coord::Geo),
        "tilt" => Some(Coord::Tilt),
        "full" => Some(Coord::Full),
        _ => None,
    }
}

/// The three tokens of a `page=` line; all three have to parse or the line is ignored.
pub fn page_parse(s: &str) -> Option<(Mode, Tab, Coord)> {
    let mut it = s.split(':');
    let m = mode_from_token(it.next()?)?;
    let t = tab_from_token(it.next()?)?;
    let c = coord_from_token(it.next()?)?;
    (it.next().is_none()).then_some((m, t, c))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Overview,
    Module,
    Xyz,
    Pca,
    Great,
    Edit,
}

impl Tab {
    pub const ALL: [Tab; 6] = [Tab::Overview, Tab::Module, Tab::Xyz, Tab::Pca, Tab::Great, Tab::Edit];
    pub fn label(self) -> &'static str {
        match self {
            Tab::Overview => "Overview",
            Tab::Module => "Module plots",
            Tab::Xyz => "XYZ plots",
            Tab::Pca => "PCA",
            Tab::Great => "Great circle",
            Tab::Edit => "Edit data",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum GcResult {
    Plane(PlaneFit),
    Mean(Fisher),
}

/// Plot export / copy requested from the Graphics menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shot {
    Copy,
    Export,
}

/// The plot panes of a page: the Save Graphics window lists them and its high-dpi pictures redraw them.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PlotTag {
    Stereo,
    Zijd,
    Decay,
    Susc,
    ModuleTab,
}

/// A short non-blocking notice at the top right (the AMS Studio pattern); it fades by itself.
#[derive(Clone)]
pub struct Notice {
    pub msg: String,
    pub kind: NoticeKind,
    pub t0: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Info,
    Warn,
    Err,
}

pub struct App {
    pub prefs: Prefs,
    pub mode: Mode,
    pub tab: Tab,
    pub coord: Coord,

    // Preview: virtual specimens from JR6 files
    pub pv_files: Vec<PathBuf>,
    pub pv_specs: Vec<Specimen>,
    pub pv_cur: usize,
    /// The cubes of the current file that are multi-selected (tree 2), in click order.
    pub sel_cubes: Vec<usize>,
    pub cube_rev: bool,
    pub cube_filter: String,
    /// Tree 2 shows only the selected cubes.
    pub cube_sel_only: bool,
    /// Rubber-band drag over tree-2 rows: anchor row position, additive flag, selection at drag start.
    pub cube_drag: Option<(usize, bool, Vec<usize>)>,
    /// Anchor of the last plain or ctrl click in tree 2 (shift clicks extend from it), as a cube index.
    pub cube_anchor: Option<usize>,

    // Browser: specimen files of a folder
    pub br_dir: Option<PathBuf>,
    pub br_history: Vec<PathBuf>,
    pub br_subdirs: Vec<PathBuf>,
    pub br_files: Vec<PathBuf>,
    pub br_cur: Option<usize>,
    /// Cube count per file of the collection tree, parallel to `br_files`.
    pub br_counts: Vec<usize>,
    pub br_tree: Option<crate::trees::DirNode>,
    pub br_expanded: std::collections::HashSet<PathBuf>,
    pub br_groups: Vec<crate::trees::SpecimenGroup>,
    pub br_group_by_specimen: bool,
    pub br_spec_expanded: std::collections::HashSet<String>,
    pub br_known_groups: std::collections::HashSet<String>,
    pub br_project_sig: (Option<PathBuf>, usize, Option<PathBuf>, usize),
    pub br_filter: String,
    pub br_active_file: Option<PathBuf>,
    pub br_error: Option<String>,
    /// Source path and cube name for the optional folder-wide sidebar.
    pub all_cubes: Option<Vec<(PathBuf, String)>>,
    pub edit_dirty: bool,

    // record selection of the current specimen (indices into records)
    pub sel: Vec<bool>,
    /// where a rubber-band drag on a stereonet went down (None when no drag is running)
    net_press: Option<Pos2>,
    /// zoom / pan of each interactive net, by the key its call site passes to `net_plot`
    pub net_views: std::collections::HashMap<u8, plots::NetView>,
    /// zoom / pan of the Anisotropy page's net
    pub aniso_zoom: plots::NetView,
    pub sel_anchor: Option<usize>,
    pub lim: (Option<usize>, Option<usize>),
    pub include_origin: bool,
    pub anchor_last: bool,
    pub pca: Option<LineFit>,
    pub pca_reversed: bool,
    pub gc_normalized: bool,
    pub gc_fisher: bool,
    pub gc: Option<GcResult>,
    pub pca_name: String,
    pub pca_note: String,
    pub gc_name: String,
    pub gc_note: String,
    pub lim_text: (String, String),
    pub zoom: Option<[f64; 4]>,
    pub zoom_drag: Option<Pos2>,
    pub show_table: bool,
    pub module_show: [bool; 5],
    pub preview_mxyz: bool,
    pub xyz_angle: f64,
    pub big_cross: bool,

    pub group: crate::group::Group,
    pub aniso: crate::aniso_ui::Aniso,
    pub curve: arm_curve_ui::ArmCurveApp,
    pub tools: crate::tools::Tools,

    pub info: Option<String>,
    pub confirm_browse: Option<PathBuf>,
    pub shot: Option<Shot>,
    pub shot_rect: Option<Rect>,
    /// the plot panes drawn this frame (tag and inner rectangle), for the Save Graphics window
    pub plot_marks: Vec<(PlotTag, Rect)>,
    /// per pane of the Save Graphics window: (pane, ticked, dpi)
    pub export_cfg: Vec<(PlotTag, bool, f32)>,
    /// the non-blocking notice of the top right
    pub notice: Option<Notice>,
    /// the wgpu renderer of the window, for the high-dpi pictures
    pub wgpu_rs: Option<eframe::egui_wgpu::RenderState>,
    /// the Save Graphics To File window is open
    pub shot_dlg: bool,
    /// logarithmic axes of the module plot (Browser tab) and of the Preview decay plot
    pub module_log_x: bool,
    pub module_log_y: bool,
    pub decay_log_y: bool,
    pub shot_slot: std::sync::Arc<std::sync::Mutex<Option<std::sync::Arc<egui::ColorImage>>>>,
    pub shot_pending: Option<(Shot, Rect, f32)>,
    pub prefs_saved: Prefs,
    pub last_size: Option<[f32; 2]>,
    pub script: crate::script::Script,
    pub up: crate::update::Updater,
    pub update_started: bool,
    pub embedded: bool,
}

/// The colour of a notice kind.
pub fn notice_color(kind: NoticeKind) -> Color32 {
    match kind {
        NoticeKind::Info => Color32::from_rgb(106, 160, 255),
        NoticeKind::Warn => Color32::from_rgb(214, 150, 40),
        NoticeKind::Err => Color32::from_rgb(214, 70, 70),
    }
}

pub fn apply_style(ctx: &egui::Context, dark: bool) {
    // Pin the egui theme slot so an OS-theme report from winit can never resolve to a
    // different style slot than the one we write below (same fix as the AMS tab).
    ctx.set_theme(if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light });
    use egui::CornerRadius;
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    let accent = if dark { Color32::from_rgb(106, 160, 255) } else { Color32::from_rgb(59, 130, 246) };
    v.selection.bg_fill = if dark { Color32::from_rgb(34, 58, 104) } else { accent.gamma_multiply(0.35) };
    v.selection.stroke = Stroke::new(1.0, accent);
    v.hyperlink_color = accent;
    let r = CornerRadius::same(6);
    v.widgets.noninteractive.corner_radius = r;
    v.widgets.inactive.corner_radius = r;
    v.widgets.hovered.corner_radius = r;
    v.widgets.active.corner_radius = r;
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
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
    }
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = Vec2::new(6.0, 5.0);
        s.spacing.button_padding = Vec2::new(8.0, 4.0);
    });
}

pub fn item(ui: &mut Ui, label: &str, sc: &str, enabled: bool) -> bool {
    let b = egui::Button::new(label).shortcut_text(sc);
    let r = ui.add_enabled(enabled, b).clicked();
    if r {
        ui.close();
    }
    r
}

/// A small circled (i) that shows `text` when the pointer rests on it.
pub fn info_icon(ui: &mut Ui, text: &str) {
    // Circle the size of the lowercase "e" in the row's own font, like every other tab.
    let fs = ui.style().text_styles.get(&egui::TextStyle::Body).map_or(14.0, |f| f.size);
    // /0.86: the raster's ring fills 86% of its quad
    let d = (fs * 0.60 + 1.2).clamp(10.0, 26.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(d.max(15.0)), Sense::hover());
    if ui.is_rect_visible(rect) {
        let tex = crate::icon::info_icon_texture(ui.ctx(), ui.visuals().dark_mode);
        let col = if resp.hovered() { ui.visuals().strong_text_color() } else { { let c = ui.visuals().text_color(); egui::Color32::from_rgba_unmultiplied_const(c.r(), c.g(), c.b(), 215) } };
        ui.painter().image(
            tex.id(),
            Rect::from_center_size(rect.center(), Vec2::splat(d)),
            Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0)),
            col,
        );
    }
    resp.on_hover_ui(|ui| {
        ui.set_max_width(380.0);
        ui.label(text);
    });
}

/// AMS-style 30 px collapsed sidebar strip with expand button and vertical label.
pub(crate) fn collapsed_strip(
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
                        .sense(Sense::click()),
                );
                if resp.on_hover_text(tip).clicked() {
                    *open = true;
                }
            });
        });
}

/// Files the Browser lists: specimen files and JR6 data (demagnetization or remanence anisotropy).
pub(crate) fn is_listed(p: &Path) -> bool {
    p.extension().map_or(false, |e| ["rs3", "jr6", "jra"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

pub(crate) fn count_cubes(p: &Path) -> usize {
    if is_rs3(p) {
        return 1;
    }
    match std::fs::read(p).ok().map(|b| arm_core::rs3::decode_text(&b)).and_then(|t| arm_core::jr6::parse_rows(&t).ok()) {
        Some(rows) => arm_core::jr6::make_specimens(&rows, &arm_core::jr6::Symbols::default()).len(),
        None => 0,
    }
}

/// The jr6/jra files of a folder that carry remanence anisotropy runs (Rema6 direction labels).
fn aniso_candidates(files: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = vec![];
    for f in files {
        let ext = f.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if ext != "jr6" && ext != "jra" {
            continue;
        }
        let an = match std::fs::read_to_string(f).ok().and_then(|t| arm_core::jr6::parse_rows(&t).ok()) {
            Some(rows) => arm_core::aniso::anisotropy_specimens(&rows),
            None => vec![],
        };
        if !an.is_empty() {
            out.push(f.clone());
        }
    }
    out
}

fn is_rs3(p: &Path) -> bool {
    p.extension().map_or(false, |e| e.eq_ignore_ascii_case("rs3"))
}

/// The state label as shown in lists: `NRM`, `20 mT`, `500 °C`, `C name`.
pub fn state_label(sp: &Specimen, r: &Record) -> String {
    match r.kind {
        Kind::Nrm => "NRM".into(),
        Kind::Step => {
            let u = sp.step_unit.trim();
            if r.state.parse::<f64>().is_ok() && !u.is_empty() {
                format!("{}{}", r.state, u)
            } else {
                r.state.clone()
            }
        }
        Kind::Component | Kind::GreatCircle => r.state.clone(),
    }
}

pub fn fmt_di(v: Option<V3>) -> (String, String) {
    match v {
        Some(v) => {
            let (d, i) = to_di(v);
            (format!("{:.1}", (d * 10.0).round() / 10.0 % 360.0), format!("{:.1}", (i * 10.0).round() / 10.0 + 0.0))
        }
        None => (String::new(), String::new()),
    }
}

/// Which marker kinds a rubber band may touch: no modifier = record directions + saved analyses;
/// Ctrl = record directions only; Alt = saved analyses only (the Alt key is also the hover-label key).
pub fn band_mask(m: egui::Modifiers) -> [bool; 2] {
    let (c, a) = (m.ctrl || m.command, m.alt);
    if !(c || a) {
        [true, true]
    } else {
        [c, a]
    }
}

/// Kind bits of the markers: 1 record direction, 2 great circle, 4 single-step fit, 8 fit result.
fn band_wants(bits: u8, mask: [bool; 2]) -> bool {
    if bits & 1 != 0 {
        mask[0]
    } else if bits & 6 != 0 {
        mask[1]
    } else {
        false // fit results are not records; they only carry labels
    }
}

/// The record indices whose markers of the allowed kinds sit inside the released band, sorted.
pub fn band_pick(hits: &[(Pos2, u8, usize, usize)], r: Rect, mask: [bool; 2]) -> Vec<usize> {
    let mut out: Vec<usize> = vec![];
    for (q, _bits, rec, _k) in hits.iter().filter(|(_, b, _, _)| band_wants(*b, mask)) {
        if r.contains(*q) && !out.contains(rec) && *rec != usize::MAX {
            out.push(*rec);
        }
    }
    out.sort();
    out
}

/// Which K axes a rubber band may touch on the Anisotropy net: no modifier = all three, Ctrl = K1, Alt = K2, Shift = K3
/// (the AMS Studio axis_mask scheme, same letters as there).
pub fn k_axis_mask(m: egui::Modifiers) -> [bool; 3] {
    let (a, b, c) = (m.ctrl || m.command, m.alt, m.shift);
    if !(a || b || c) {
        [true; 3]
    } else {
        [a, b, c]
    }
}

/// The tensors whose drawn markers of the allowed K axes sit inside the released band. Kind bit 1 marks the specimen's own
/// markers (aux = axis 0..2, or usize::MAX for a measured remanence direction), bit 4 the AMS comparison axes. Measured
/// directions only join when no modifier is held - with a K-axis filter they are not part of it.
pub fn aniso_band_pick(hits: &[(Pos2, u8, usize, usize)], r: Rect, mask: [bool; 3]) -> Vec<usize> {
    let all = mask == [true, true, true];
    let mut out: Vec<usize> = vec![];
    for (q, bits, t, aux) in hits.iter() {
        let ok = if *bits & 1 != 0 {
            if *aux == usize::MAX { all } else { mask[*aux] }
        } else {
            mask[(*aux).min(2)]
        };
        if ok && r.contains(*q) && !out.contains(t) {
            out.push(*t);
        }
    }
    out.sort();
    out
}

/// The nearest marker to `at` within 12 px (for the Alt + hover label).
pub fn nearest_hit(hits: &[(Pos2, u8, usize, usize)], at: Option<Pos2>) -> Option<&(Pos2, u8, usize, usize)> {
    let at = at?;
    hits.iter()
        .filter(|(q, _, _, _)| q.distance(at) < 12.0)
        .min_by(|a, b| a.0.distance(at).total_cmp(&b.0.distance(at)))
}

impl App {
    /// Esc clears what the bands picked on every net (the AMS Studio behaviour): specimen records and anisotropy tensors.
    pub fn clear_selections(&mut self) {
        for s in self.sel.iter_mut() {
            *s = false;
        }
        self.aniso.picked.clear();
    }

    pub fn new(cc: &eframe::CreationContext<'_>, open: Vec<PathBuf>) -> App {
        let prefs = Prefs::load();
        apply_style(&cc.egui_ctx, prefs.dark);
        cc.egui_ctx.add_font_provider(std::sync::Arc::new(egui_system_font_provider::SystemFontProvider::new()));
        let mut app = App::create(prefs);
        app.open_paths(open);
        app
    }

    pub fn new_embedded(_ctx: &egui::Context, open: Vec<PathBuf>) -> App {
        let prefs = Prefs::load();
        let mut app = App::create(prefs);
        app.embedded = true;
        app.update_started = true;
        app.open_paths(open);
        app
    }

    pub fn apply_tab_style(&self, ctx: &egui::Context) {
        apply_style(ctx, self.prefs.dark);
    }

    /// Global theme from the shell's Theme menu: flip, persist and re-style. The Settings > Dark/Light
    /// item keeps working exactly as before.
    pub fn set_global_theme(&mut self, ctx: &egui::Context, dark: bool) {
        if self.prefs.dark != dark {
            self.prefs.dark = dark;
            self.prefs.save();
        }
        self.curve.sync_theme_pref(dark);
        apply_style(ctx, dark);
    }

    pub fn save_on_exit(&mut self) {
        self.prefs.save();
        self.curve.save_on_exit();
    }

    /// True while imported geological / susceptibility edits wait in memory for `Edit data > Save`.
    pub fn has_unsaved(&self) -> bool {
        self.edit_dirty
    }

    pub fn create(prefs: Prefs) -> App {
        let mut app = App {
            prefs_saved: prefs.clone(),
            prefs,
            mode: Mode::Browser,
            tab: Tab::Overview,
            coord: Coord::Geo,
            pv_files: vec![],
            pv_specs: vec![],
            pv_cur: 0,
            sel_cubes: vec![],
            cube_rev: false,
            cube_filter: String::new(),
            cube_sel_only: false,
            cube_drag: None,
            cube_anchor: None,
            br_dir: None,
            br_history: vec![],
            br_subdirs: vec![],
            br_files: vec![],
            br_cur: None,
            br_counts: vec![],
            br_tree: None,
            br_expanded: Default::default(),
            br_groups: vec![],
            br_group_by_specimen: true,
            br_spec_expanded: Default::default(),
            br_known_groups: Default::default(),
            br_project_sig: (None, 0, None, 0),
            br_filter: String::new(),
            br_active_file: None,
            br_error: None,
            all_cubes: None,
            edit_dirty: false,
            sel: vec![],
            net_press: None,
            net_views: Default::default(),
            aniso_zoom: Default::default(),
            sel_anchor: None,
            lim: (None, None),
            include_origin: false,
            anchor_last: false,
            pca: None,
            pca_reversed: false,
            gc_normalized: false,
            gc_fisher: false,
            gc: None,
            pca_name: String::new(),
            pca_note: String::new(),
            gc_name: String::new(),
            gc_note: String::new(),
            lim_text: (String::new(), String::new()),
            zoom: None,
            zoom_drag: None,
            show_table: false,
            module_show: [true, true, true, true, true],
            preview_mxyz: false,
            xyz_angle: 229.0,
            big_cross: false,
            group: Default::default(),
            aniso: Default::default(),
            curve: if cfg!(test) {
                arm_curve_ui::ArmCurveApp::new_subtab_default()
            } else {
                arm_curve_ui::ArmCurveApp::new_subtab(None)
            },
            tools: Default::default(),
            info: None,
            confirm_browse: None,
            shot: None,
            shot_rect: None,
            plot_marks: vec![],
            export_cfg: vec![],
            notice: None,
            wgpu_rs: None,
            shot_dlg: false,
            module_log_x: false,
            module_log_y: false,
            decay_log_y: false,
            shot_slot: Default::default(),
            shot_pending: None,
            last_size: None,
            script: Default::default(),
            up: Default::default(),
            update_started: false,
            embedded: false,
        };
        let init_dir = app
            .prefs
            .browser_dir
            .clone()
            .filter(|d| d.is_dir())
            .or_else(|| {
                app.prefs
                    .file
                    .as_ref()
                    .and_then(|f| f.parent())
                    .filter(|d| d.is_dir())
                    .map(|d| d.to_path_buf())
            });
        if let Some(d) = init_dir {
            app.set_browser_dir(d);
        }
        // Restore multi-file anisotropy session if saved.
        let saved_aniso: Vec<PathBuf> = app
            .prefs
            .aniso_files
            .iter()
            .filter(|p| p.is_file())
            .cloned()
            .collect();
        if !saved_aniso.is_empty() {
            let p_snap = app.prefs.clone();
            app.aniso.load(saved_aniso, &p_snap);
        }
        // the file of the last session goes through the same entry point as any open, so a JR6 lands on Preview or
        // the Anisotropy page with its tensors loaded and an .rs3 gets selected in the browser; it only counts when
        // the file is still there. The saved page then takes over when it still parses.
        if let Some(f) = app.prefs.file.clone() {
            if f.is_file() {
                app.open_paths(vec![f.clone()]);
                app.br_active_file = Some(f.clone());
                // whatever entry point took it, the browser shows where it lives again
                if let Some(i) = app.br_files.iter().position(|p| *p == f) {
                    app.br_cur = Some(i);
                }
            }
        }
        if let Some((m, t, c)) = app.prefs.page.as_deref().and_then(page_parse) {
            let m = if m == Mode::Aniso { Mode::Browser } else { m };
            let keep_mode = match m {
                Mode::Browser => true,
                Mode::Group => app.prefs.show_group_tab,
                Mode::Acquisition => true,
                Mode::Aniso => false,
            };
            if keep_mode {
                app.mode = m;
            }
            app.tab = t;
            app.coord = c;
        }
        if app.prefs.aniso_project.is_none() && !cfg!(test) {
            let ams_cfg_dir = std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
            if let Some(ams_state) = ams_cfg_dir
                .map(|d| d.join("ams-studio").join("state.txt"))
                .and_then(|p| std::fs::read_to_string(p).ok())
            {
                if let Some(val) = ams_state.lines().find_map(|l| l.strip_prefix("aniso_project=")) {
                    let p = PathBuf::from(val.trim());
                    if p.is_file() {
                        app.prefs.aniso_project = Some(p);
                    }
                }
            }
        }
        if app.prefs.aniso_project.is_none() && !app.prefs.aniso_project_discovery_done {
            if let Some(path) = app.prefs.browser_dir.as_deref().and_then(crate::aniso_project::discover_project) {
                app.prefs.aniso_project = Some(path);
                app.prefs.aniso_project_discovery_done = true;
            }
        }
        if let Some(path) = app.prefs.aniso_project.clone() {
            match crate::aniso_project::Project::read(&path, app.prefs.sym.default_params) {
                Ok(p) => { app.aniso.project.activate(p); let prefs = app.prefs.clone(); app.aniso.sync_project(&prefs); }
                Err(e) => app.aniso.project.message = format!("Could not reopen project: {e}"),
            }
        }
        app.rebuild_specimen_groups();
        app.prefs_saved = app.prefs.clone();
        app
    }

    pub fn pal(&self) -> Pal {
        Pal::new(self.prefs.dark)
    }

    /// Updates the shared anisotropy project link list (owned by the AMS major tab) so `Set plots`
    /// keeps AARM / AIRM `.jr6` files grouped with colored stage pills.
    pub fn set_shared_aniso_project(&mut self, path: Option<PathBuf>) {
        let cur = self.aniso.project.project.as_ref().map(|p| p.path.clone());
        if cur == path {
            return;
        }
        if let Some(p) = path {
            if p.is_file() {
                if let Ok(proj) = crate::aniso_project::Project::read(&p, self.prefs.sym.default_params) {
                    self.aniso.project.activate(proj);
                    self.prefs.aniso_project = Some(p);
                    self.rebuild_specimen_groups();
                }
            }
        }
    }

    /// Opens what was given on the command line (acquisition hints switch to Acquisition test; JR6 files go to Preview, a folder or .rs3 file to the Browser).
    pub fn open_paths(&mut self, paths: Vec<PathBuf>) {
        let mut jr6 = vec![];
        let mut acq = vec![];
        for p in paths {
            let is_acq = p
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("rmg") || e.eq_ignore_ascii_case("rsy"));
            if is_acq || arm_curve_ui::project_filename(&p) {
                acq.push(p);
            } else if p.is_dir() {
                self.set_browser_dir(p);
                self.mode = Mode::Browser;
            } else if is_rs3(&p) {
                if let Some(d) = p.parent() {
                    self.set_browser_dir(d.to_path_buf());
                }
                if let Some(i) = self.br_files.iter().position(|f| f == &p) {
                    self.select_file(i);
                }
                self.mode = Mode::Browser;
            } else {
                jr6.push(p);
            }
        }
        if !jr6.is_empty() {
            self.open_preview(jr6);
        }
        if !acq.is_empty() {
            self.open_acquisition_paths(acq);
        }
    }

    /// Switches to the Acquisition test sub-tab and opens dropped/selected curve files or folders in it.
    pub fn open_acquisition_paths(&mut self, paths: Vec<PathBuf>) {
        self.mode = Mode::Acquisition;
        for p in paths {
            self.curve.open_dropped(p);
        }
    }

    // ------------------------------------------------------------ current specimen

    /// The current cube: the specimen selected in tree 2. One model for every page.
    pub fn cur_spec(&self) -> Option<&Specimen> {
        self.pv_specs.get(self.pv_cur)
    }

    pub fn cur_spec_mut(&mut self) -> Option<&mut Specimen> {
        self.pv_specs.get_mut(self.pv_cur)
    }

    /// The coordinate system shown: the chosen one, or the best one available.
    pub fn eff_coord(&self, sp: &Specimen) -> Coord {
        if sp.header.orient.available(self.coord) {
            self.coord
        } else {
            sp.best_coord()
        }
    }

    fn reset_analysis(&mut self) {
        self.pca = None;
        self.gc = None;
        self.pca_reversed = false;
        self.zoom = None;
    }

    /// Called when another specimen is shown: the selection keeps the same records (by position) as in Remasoft,
    /// limited to the new record count.
    pub fn specimen_changed(&mut self) {
        let n = self.cur_spec().map_or(0, |s| s.records.len());
        self.sel.resize(n, false);
        self.reset_analysis();
        self.lim = self.sel_limits();
        self.update_lim_text();
        self.edit_dirty = false;
        self.tools.edit_cache = None;
    }

    // ------------------------------------------------------------ Preview

    pub fn open_preview(&mut self, files: Vec<PathBuf>) {
        // File > Open of a JR6 (and anything that arrives here) remembers both the file and its folder:
        // without this the AIRM runs and JR6 demag files were forgotten at exit or missing from the tree
        if let Some(f) = files.first() {
            self.prefs.file = Some(f.clone());
            self.br_active_file = Some(f.clone());
            if let Some(parent) = f.parent() {
                self.prefs.open_dir = Some(parent.to_path_buf());
                let keep_root = self
                    .br_dir
                    .as_ref()
                    .is_some_and(|d| d.is_dir() && f.starts_with(d));
                if !keep_root {
                    self.sync_browser_dir(parent.to_path_buf(), true);
                } else if self.br_tree.is_none() {
                    if let Some(cur) = self.br_dir.clone() {
                        self.sync_browser_dir(cur, false);
                    }
                }
                self.br_cur = self.br_files.iter().position(|p| p == f);
            }
        }
        let mut specs: Vec<Specimen> = vec![];
        let mut errs = vec![];
        let mut ged = vec![];
        let mut aniso_files: Vec<PathBuf> = vec![];
        let mut n_aniso = 0usize;
        // the cubes of the anisotropy files too, so the sub-specimen tree follows a pure AIRM open as well
        let mut an_tree_files: Vec<PathBuf> = vec![];
        let mut an_tree_specs: Vec<Specimen> = vec![];
        for f in &files {
            let ext = f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            let bytes = match std::fs::read(f) {
                Ok(b) => b,
                Err(e) => {
                    errs.push(format!("{}: {e}", f.display()));
                    continue;
                }
            };
            let text = arm_core::rs3::decode_text(&bytes);
            match ext.as_str() {
                "ged" => match arm_core::ged::GedFile::parse(&text) {
                    Ok(g) => ged.push((f.clone(), g)),
                    Err(e) => errs.push(format!("{}: {e}", f.display())),
                },
                "pmd" => match arm_core::io_extra::import_pmd(&text, &self.prefs.sym) {
                    Ok(s) => specs.push(s),
                    Err(e) => errs.push(format!("{}: {e}", f.display())),
                },
                "rs3" => match arm_core::rs3::parse(&text) {
                    Ok(s) => specs.push(s),
                    Err(e) => errs.push(format!("{}: {e}", f.display())),
                },
                _ => match arm_core::jr6::parse_rows(&text) {
                    Ok(rows) => {
                        // remanence anisotropy runs go to the Anisotropy page, the rest stays here
                        let an = arm_core::aniso::anisotropy_specimens(&rows);
                        if !an.is_empty() {
                            aniso_files.push(f.clone());
                            n_aniso += an.len();
                            an_tree_files.push(f.clone());
                            an_tree_specs.extend(arm_core::jr6::make_specimens(&rows, &self.prefs.sym));
                        }
                        let rows: Vec<arm_core::jr6::Jr6Row> = rows.into_iter().filter(|r| !an.contains(&r.name)).collect();
                        if rows.is_empty() {
                            continue;
                        }
                        let mut sym = self.prefs.sym.clone();
                        if ext == "jra" {
                            // .jra lines carry no orientation parameters: the defaults are used
                            sym.default_params = self.prefs.sym.default_params;
                        }
                        let mut new = arm_core::jr6::make_specimens(&rows, &sym);
                        if ext == "jra" {
                            for s in &mut new {
                                s.header.orient.params.p = self.prefs.sym.default_params;
                            }
                        }
                        // the same specimen in several files (one file per step) is joined
                        for s in new {
                            if let Some(e) = specs.iter_mut().find(|e| e.header.name == s.header.name) {
                                e.records.extend(s.records);
                                if e.demag == DemagType::Unknown {
                                    e.demag = s.demag;
                                    e.step_unit = s.step_unit;
                                }
                                e.sort_steps();
                            } else {
                                specs.push(s);
                            }
                        }
                    }
                    Err(e) => errs.push(format!("{}: {e}", f.display())),
                },
            }
        }
        if let Some(d) = files.first().and_then(|f| f.parent()) {
            self.prefs.open_dir = Some(d.to_path_buf());
        }
        if !ged.is_empty() && specs.is_empty() {
            // geological files open in the Geological file window
            let (p, g) = ged.remove(0);
            self.tools.open_ged(Some(p), g);
            if !errs.is_empty() {
                self.err(errs.join("\n"));
            }
            return;
        }
        if !aniso_files.is_empty() {
            self.prefs.aniso_files = aniso_files.clone();
            let prefs = self.prefs.clone();
            self.aniso.load(aniso_files, &prefs);
            if specs.is_empty() {
                // Keep Set plots open if the user is browsing raw data there.
                self.pv_files = an_tree_files.clone();
                self.pv_specs = an_tree_specs.clone();
                self.pv_cur = 0;
                self.sel_cubes.retain(|k| *k < self.pv_specs.len());
                self.sel.clear();
                self.specimen_changed();
                if self.mode == Mode::Browser {
                    self.note(format!("Remanence anisotropy runs (n={n_aniso}) are also ready on the Anisotropy tab."));
                } else {
                    self.mode = Mode::Aniso;
                }
                if !errs.is_empty() {
                    self.err(errs.join("\n"));
                }
                self.prefs.save();
                self.prefs_saved = self.prefs.clone();
                return;
            }
            self.note(format!("Remanence anisotropy runs (n={n_aniso}) are also ready on the Anisotropy tab."));
        }
        if !errs.is_empty() {
            self.err(errs.join("\n"));
        }
        if specs.is_empty() {
            return;
        }
        self.pv_files = files;
        self.pv_specs = specs;
        self.pv_cur = 0;
        self.mode = Mode::Browser;
        self.tab = Tab::Overview;
        if let Some(f) = self.pv_files.first() {
            crate::trees::expand_groups_for_file(&self.br_groups, &mut self.br_spec_expanded, f);
        }
        self.sel.clear();
        self.specimen_changed();
        self.prefs.save();
        self.prefs_saved = self.prefs.clone();
    }

    pub fn make_specimen_files(&mut self) {
        if self.pv_specs.is_empty() {
            return;
        }
        let mut dlg = crate::fdialog::FileDialog::new().set_title("Make specimen file(s): choose the folder for the new .rs3 files");
        if let Some(d) = self.prefs.out_dir.clone().or_else(|| self.prefs.browser_dir.clone()) {
            dlg = dlg.set_directory(d);
        }
        let Some(dir) = dlg.pick_folder() else { return };
        // never into the folder of the JR6 files: those stay untouched
        if self.pv_files.iter().any(|f| f.parent() == Some(dir.as_path())) {
            self.warn("The specimen files are not written into the folder of the JR6 data files, which stays as it is. Please choose or create another folder (for example a sibling folder ..._rs3).");
            return;
        }
        let mut written = 0;
        let mut errs = vec![];
        let mut overwritten = 0;
        for sp in &self.pv_specs {
            let p = dir.join(format!("{}.rs3", file_stem_for(&sp.header.name)));
            if p.exists() {
                overwritten += 1;
            }
            match arm_core::rs3::write_file(&p, sp) {
                Ok(()) => written += 1,
                Err(e) => errs.push(format!("{}: {e}", p.display())),
            }
        }
        self.prefs.out_dir = Some(dir.clone());
        if errs.is_empty() {
            self.confirm_browse = Some(dir.clone());
            self.info = Some(format!(
                "Files for individual specimens (*.rs3) were successfully written to:\n{}\n\n(n={written}{})",
                dir.display(),
                if overwritten > 0 { format!(", of which {overwritten} replaced files of the same name") } else { String::new() }
            ));
        } else {
            self.err(errs.join("\n"));
        }
    }

    // ------------------------------------------------------------ Browser

    /// Scan `d` into the recursive file tree without clearing loaded preview/anisotropy data.
    pub fn sync_browser_dir(&mut self, d: PathBuf, push_history: bool) {
        if push_history {
            if let Some(prev) = self.br_dir.clone() {
                if prev != d {
                    self.br_history.push(prev);
                    if self.br_history.len() > 64 {
                        self.br_history.remove(0);
                    }
                }
            }
        }
        self.all_cubes = None;
        self.br_subdirs.clear();
        self.br_files.clear();
        if let Ok(rd) = std::fs::read_dir(&d) {
            for e in rd.flatten() {
                let p = e.path();
                let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                if name.starts_with('.') {
                    continue;
                }
                if p.is_dir() {
                    self.br_subdirs.push(p);
                } else if is_listed(&p) {
                    self.br_files.push(p);
                }
            }
        }
        let key = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        self.br_subdirs.sort_by_key(key);
        self.br_files.sort_by_key(key);
        self.br_counts = self.br_files.iter().map(|p| count_cubes(p)).collect();
        let tree = crate::trees::scan_dir_tree(&d, &mut self.br_expanded, true, &count_cubes);
        self.br_tree = Some(tree);
        self.br_dir = Some(d.clone());
        self.prefs.browser_dir = Some(d);
        self.rebuild_specimen_groups();
    }

    fn current_project_sig(&self) -> (Option<PathBuf>, usize, Option<PathBuf>, usize) {
        let (ap, an) = self
            .aniso
            .project
            .project
            .as_ref()
            .map(|p| (Some(p.path.clone()), p.links.len()))
            .unwrap_or((None, 0));
        let (cp, cn) = self.curve.project_sig();
        (ap, an, cp, cn)
    }

    /// Combines folder-scanned files with linked Anisotropy (AARM/AIRM), Acquisition (DC/AC/demag),
    /// and NRM project files into alphabetical specimen groups for the `Set plots` sidebar.
    pub fn rebuild_specimen_groups(&mut self) {
        self.br_project_sig = self.current_project_sig();
        let mut groups = self
            .br_tree
            .as_ref()
            .map(crate::trees::group_files_by_specimen)
            .unwrap_or_default();

        let mut linked: Vec<(String, String, PathBuf)> = Vec::new();
        if let Some(proj) = &self.aniso.project.project {
            for l in &proj.links {
                if l.kind != crate::aniso_project::Kind::Ams && l.path.is_file() {
                    linked.push((l.core.to_ascii_uppercase(), l.kind.token().to_string(), l.path.clone()));
                }
            }
        }
        let curve_links = self.curve.project_linked_files();
        let curve_has_links = !curve_links.is_empty();
        for (id, tag, path) in curve_links {
            linked.push((id, tag.to_string(), path));
        }
        if let Some((prefix, nrm_dir)) = self.curve.project_nrm_dir() {
            linked.extend(crate::trees::scan_nrm_dir_links(&nrm_dir, Some(&prefix)));
        }

        // Fallback: if the Acquisition tab has no project open yet, discover a sibling
        // `*_ARM_rockmag_dependancy.json` under the anisotropy project's root folder.
        if !curve_has_links {
            if let Some(aniso_root) = self.aniso.project.project.as_ref().and_then(|p| p.path.parent()) {
                if let Some(arm_proj) = find_arm_project_json(aniso_root) {
                    if let Some((prefix, arm_links, nrm_dir)) = read_arm_project_links(&arm_proj) {
                        linked.extend(arm_links);
                        if let Some(dir) = nrm_dir {
                            linked.extend(crate::trees::scan_nrm_dir_links(&dir, prefix.as_deref()));
                        }
                    }
                }
            }
        }

        if !linked.is_empty() {
            crate::trees::merge_project_links_into_groups(&mut groups, &linked, &count_cubes);
        }
        for g in &groups {
            if self.br_known_groups.insert(g.id.clone()) {
                self.br_spec_expanded.insert(g.id.clone());
            }
        }
        self.br_groups = groups;
    }

    pub fn browser_back(&mut self) {
        if let Some(prev) = self.br_history.pop() {
            self.sync_browser_dir(prev, false);
            self.prefs.save();
            self.prefs_saved = self.prefs.clone();
        }
    }

    pub fn set_browser_dir(&mut self, d: PathBuf) {
        self.sync_browser_dir(d, true);
        let mut all_files = Vec::new();
        if let Some(ref tree) = self.br_tree {
            crate::trees::collect_all_files(tree, &mut all_files);
        } else {
            all_files = self.br_files.clone();
        }
        // AIRM runs in the folder go to the Anisotropy page by themselves, exactly as opening those
        // files one by one does; without this a browsed folder left that page empty until a file was picked.
        let an = aniso_candidates(&all_files);
        if !an.is_empty() && an != self.aniso.files {
            let prefs = self.prefs.clone();
            let n = an.len();
            self.aniso.load(an, &prefs);
            self.note(format!("Remanence anisotropy runs detected in the folder (n={n}); they are on the Anisotropy page."));
        }
        // the selection is not kept here: refresh_file_list re-finds the old file by path and re-selects it
        self.br_cur = None;
        self.br_active_file = None;
        self.pv_specs = vec![];
        self.pv_cur = 0;
        self.sel_cubes = vec![];
        self.prefs.save();
        self.prefs_saved = self.prefs.clone();
    }

    pub fn refresh_file_list(&mut self) {
        let cur = self
            .br_active_file
            .clone()
            .or_else(|| self.br_cur.and_then(|i| self.br_files.get(i).cloned()));
        if let Some(d) = self.br_dir.clone() {
            self.sync_browser_dir(d, false);
        }
        if let Some(c) = cur {
            self.br_active_file = Some(c.clone());
            self.br_cur = self.br_files.iter().position(|f| *f == c);
        }
    }

    pub fn index_folder_cubes(&mut self) {
        let mut files = Vec::new();
        if let Some(tree) = &self.br_tree {
            crate::trees::collect_all_files(tree, &mut files);
        } else {
            files = self.br_files.clone();
        }
        let mut cubes = vec![];
        for path in files {
            if is_rs3(&path) {
                if let Ok(specimen) = arm_core::rs3::read_file(&path) {
                    cubes.push((path, specimen.header.name));
                }
            } else if let Ok(bytes) = std::fs::read(&path) {
                if let Ok(rows) = arm_core::jr6::parse_rows(&arm_core::rs3::decode_text(&bytes)) {
                    let an = arm_core::aniso::anisotropy_specimens(&rows);
                    let rows: Vec<_> = rows.into_iter().filter(|r| !an.contains(&r.name)).collect();
                    let specs = arm_core::jr6::make_specimens(&rows, &self.prefs.sym);
                    if an.is_empty() || an.len() < specs.len() {
                        cubes.extend(specs.into_iter().map(|sp| (path.clone(), sp.header.name)));
                    }
                }
            }
        }
        self.all_cubes = Some(cubes);
    }

    /// Selects a file from the left collection tree (at root or any nested subfolder) and persists it.
    pub fn select_file_path(&mut self, p: PathBuf) {
        self.br_active_file = Some(p.clone());
        self.br_cur = self.br_files.iter().position(|f| *f == p);
        crate::trees::expand_groups_for_file(&self.br_groups, &mut self.br_spec_expanded, &p);
        // the last session's file is remembered here and immediately flushed
        self.prefs.file = Some(p.clone());
        if let Some(parent) = p.parent() {
            self.prefs.open_dir = Some(parent.to_path_buf());
        }
        let parsed: Result<Vec<Specimen>, String> = if is_rs3(&p) {
            arm_core::rs3::read_file(&p).map(|s| vec![s]).map_err(|e| e.to_string())
        } else {
            match std::fs::read(&p) {
                Err(e) => Err(e.to_string()),
                Ok(bytes) => {
                    let text = arm_core::rs3::decode_text(&bytes);
                    match arm_core::jr6::parse_rows(&text) {
                        Err(e) => Err(e),
                        Ok(rows) => {
                            let an = arm_core::aniso::anisotropy_specimens(&rows);
                            // Always load all raw Rema6 rows so Set plots shows the full file and
                            // never auto-switches away from the current tab.
                            let all_specs = arm_core::jr6::make_specimens(&rows, &self.prefs.sym);
                            if !an.is_empty() {
                                self.prefs.aniso_files = vec![p.clone()];
                                let p_snap = self.prefs.clone();
                                self.aniso.load(vec![p.clone()], &p_snap);
                            }
                            Ok(all_specs)
                        }
                    }
                }
            }
        };
        match parsed {
            Ok(specs) => {
                self.pv_files = vec![p];
                self.pv_specs = specs;
                self.br_error = None;
                // The selection never switches the page: whichever tab was open stays open when a specimen
                // file is picked in the specimen bar (user decision 2026-12-17, second pass). The file's
                // specimens load either way, so returning to Set plots shows them.
            }
            Err(e) => {
                self.pv_specs = vec![];
                self.br_error = Some(format!("{}: {e}", p.display()));
            }
        }
        self.pv_cur = 0;
        self.sel_cubes.retain(|k| *k < self.pv_specs.len());
        self.specimen_changed();
        self.prefs.save();
        self.prefs_saved = self.prefs.clone();
    }

    /// Selects a top-level file index of the collection tree and persists it.
    pub fn select_file(&mut self, i: usize) {
        let Some(p) = self.br_files.get(i).cloned() else { return };
        self.select_file_path(p);
    }

    /// The cubes of the current file that tree 2 shows: ordered (A-Z or Z-A) and filtered by the filter box.
    pub fn cube_rows(&self) -> Vec<usize> {
        let names: Vec<String> = self.pv_specs.iter().map(|s| s.header.name.clone()).collect();
        crate::collection::order(&names, self.cube_rev)
            .into_iter()
            .filter(|k| crate::collection::matches(&names[*k], &self.cube_filter))
            .filter(|k| !self.cube_sel_only || self.sel_cubes.contains(k))
            .collect()
    }

    pub fn cur_cube(&self) -> usize {
        self.pv_cur.min(self.pv_specs.len().saturating_sub(1))
    }

    pub fn set_cur_cube(&mut self, k: usize) {
        if k < self.pv_specs.len() && k != self.pv_cur {
            self.pv_cur = k;
            self.specimen_changed();
        }
    }

    /// Ctrl-click on a cube: adds it to the selection, or takes it out again.
    pub fn toggle_cube(&mut self, k: usize) {
        match self.sel_cubes.iter().position(|x| *x == k) {
            Some(p) => {
                self.sel_cubes.remove(p);
            }
            None => self.sel_cubes.push(k),
        }
    }

    pub fn selected_cube_names(&self) -> Vec<String> {
        self.sel_cubes.iter().filter_map(|k| self.pv_specs.get(*k).map(|s| s.header.name.clone())).collect()
    }

    pub fn step_specimen(&mut self, d: i32) {
        match self.mode {
            // small steps walk the cubes of the current file; big steps (Shift+Q / Shift+E) walk the files
            Mode::Browser => {
                if d.abs() >= 10 {
                    if !self.br_files.is_empty() {
                        let n = self.br_files.len() as i32;
                        let c = self.br_cur.map_or(if d > 0 { -1 } else { n }, |c| c as i32);
                        let i = (c + d).clamp(0, n - 1) as usize;
                        if Some(i) != self.br_cur {
                            self.select_file(i);
                        }
                    } else {
                        let mut flat: Vec<PathBuf> = Vec::new();
                        for g in &self.br_groups {
                            for f in &g.files {
                                if !flat.contains(&f.path) {
                                    flat.push(f.path.clone());
                                }
                            }
                        }
                        if flat.is_empty() {
                            if let Some(ref tree) = self.br_tree {
                                crate::trees::collect_all_files(tree, &mut flat);
                            }
                        }
                        let n = flat.len() as i32;
                        if n > 0 {
                            let cur = self.br_active_file.as_ref().and_then(|af| flat.iter().position(|p| p == af));
                            let c = cur.map_or(if d > 0 { -1 } else { n }, |c| c as i32);
                            let i = (c + d).clamp(0, n - 1) as usize;
                            if Some(i) != cur {
                                self.select_file_path(flat[i].clone());
                            }
                        }
                    }
                } else {
                    let k = crate::collection::step(self.pv_cur, self.pv_specs.len(), d);
                    if k != self.pv_cur {
                        self.set_cur_cube(k);
                    }
                }
            }
            Mode::Aniso => {
                let n = self.aniso.tensors.len() as i32;
                if n > 0 {
                    let i = (self.aniso.cur as i32 + d).clamp(0, n - 1) as usize;
                    if i != self.aniso.cur {
                        self.aniso.cur = i;
                        self.aniso.scroll_cur = true;
                    }
                }
            }
            _ => {}
        }
    }

    pub fn save_current(&mut self) {
        let Some(sp) = self.cur_spec().cloned() else { return };
        let Some(p) = self.br_active_file.clone().or_else(|| self.br_cur.and_then(|i| self.br_files.get(i).cloned())) else { return };
        if !is_rs3(&p) {
            return;
        }
        match arm_core::rs3::write_file(&p, &sp) {
            Ok(()) => self.edit_dirty = false,
            Err(e) => self.err(format!("{}: {e}", p.display())),
        }
    }

    // ------------------------------------------------------------ selection and limits

    /// Indices of the demagnetization records of the current specimen.
    pub fn demag_idx(&self) -> Vec<usize> {
        self.cur_spec().map(|s| s.demag_indices()).unwrap_or_default()
    }

    fn sel_limits(&self) -> (Option<usize>, Option<usize>) {
        let d = self.demag_idx();
        let s: Vec<usize> = d.iter().copied().filter(|&i| self.sel.get(i).copied().unwrap_or(false)).collect();
        (s.first().copied(), s.last().copied())
    }

    fn update_lim_text(&mut self) {
        let sp = self.cur_spec();
        let f = |i: Option<usize>| -> String { sp.and_then(|s| i.and_then(|i| s.records.get(i)).map(|r| r.state.clone())).unwrap_or_default() };
        self.lim_text = (f(self.lim.0), f(self.lim.1));
    }

    /// Sets the limits and selects the records between them.
    pub fn set_limits(&mut self, a: Option<usize>, b: Option<usize>) {
        self.lim = (a, b);
        let d = self.demag_idx();
        let n = self.cur_spec().map_or(0, |s| s.records.len());
        self.sel = vec![false; n];
        if let (Some(a), Some(b)) = (a, b) {
            let pa = d.iter().position(|&i| i == a);
            let pb = d.iter().position(|&i| i == b);
            if let (Some(pa), Some(pb)) = (pa, pb) {
                let (lo, hi) = (pa.min(pb), pa.max(pb));
                for &i in &d[lo..=hi] {
                    self.sel[i] = true;
                }
            }
        } else if let Some(a) = a.or(b) {
            if a < n {
                self.sel[a] = true;
            }
        }
        self.reset_analysis();
        self.update_lim_text();
    }

    pub fn click_record(&mut self, i: usize, mods: egui::Modifiers) {
        let n = self.cur_spec().map_or(0, |s| s.records.len());
        self.sel.resize(n, false);
        if mods.shift {
            let a = self.sel_anchor.unwrap_or(i);
            let (lo, hi) = (a.min(i), a.max(i));
            if !mods.command {
                self.sel = vec![false; n];
            }
            for k in lo..=hi {
                self.sel[k] = true;
            }
        } else if mods.command {
            self.sel[i] = !self.sel[i];
            self.sel_anchor = Some(i);
        } else {
            self.sel = vec![false; n];
            self.sel[i] = true;
            self.sel_anchor = Some(i);
        }
        self.lim = self.sel_limits();
        self.reset_analysis();
        self.update_lim_text();
    }

    /// The demagnetization vectors (specimen coordinates) between the limits, in order.
    pub fn limit_points(&self) -> Vec<V3> {
        let Some(sp) = self.cur_spec() else { return vec![] };
        let d = sp.demag_indices();
        d.iter().filter(|&&i| self.sel.get(i).copied().unwrap_or(false)).map(|&i| sp.records[i].vector()).collect()
    }

    pub fn calculate_pca(&mut self) {
        if self.pca.is_some() {
            // the button reads REVERSE after a calculation
            self.pca_reversed = !self.pca_reversed;
            return;
        }
        let pts = self.limit_points();
        let anchor = Anchor::from_boxes(self.include_origin, self.anchor_last);
        self.pca = fit::line_fit(&pts, anchor);
        self.pca_reversed = false;
        if self.pca.is_none() {
            self.warn("Select at least two demagnetization steps (the limits) first.");
        }
    }

    pub fn pca_result(&self) -> Option<LineFit> {
        self.pca.map(|p| if self.pca_reversed { p.reverse() } else { p })
    }

    pub fn calculate_gc(&mut self) {
        let pts = self.limit_points();
        if self.gc_fisher {
            let dirs: Vec<V3> = pts.iter().map(|p| unit(*p)).collect();
            self.gc = stats::fisher(&dirs).map(GcResult::Mean);
        } else {
            self.gc = fit::plane_fit(&pts, self.gc_normalized).map(GcResult::Plane);
        }
        if self.gc.is_none() {
            self.warn("Select at least two demagnetization steps (the limits) first.");
        }
    }

    fn limit_names(&self) -> (String, String) {
        let Some(sp) = self.cur_spec() else { return Default::default() };
        let f = |i: Option<usize>| i.and_then(|i| sp.records.get(i)).map(|r| r.state.clone()).unwrap_or_default();
        (f(self.lim.0), f(self.lim.1))
    }

    pub fn append_pca(&mut self) {
        let Some(f) = self.pca_result() else { return };
        if self.pca_name.trim().is_empty() {
            self.warn("No component name inserted!");
            return;
        }
        let (l1, mut l2) = self.limit_names();
        let anchor = Anchor::from_boxes(self.include_origin, self.anchor_last);
        if matches!(anchor, Anchor::Origin | Anchor::IncludeOrigin) {
            l2 = "Origin".into();
        }
        let mut r = Record::new(Kind::Component, &format!("{}{}", self.prefs.sym.pc_prefix, self.pca_name.trim()), scale(f.dir, f.intensity));
        r.prec = f.mad;
        r.limit1 = l1;
        r.limit2 = l2;
        r.note = self.pca_note.trim().to_string();
        self.append_record(r);
    }

    pub fn append_gc(&mut self) {
        let Some(g) = self.gc else { return };
        if self.gc_name.trim().is_empty() {
            self.warn("No component name inserted!");
            return;
        }
        let (l1, l2) = self.limit_names();
        let r = match g {
            GcResult::Plane(p) => {
                let mut r = Record::new(Kind::GreatCircle, &format!("{}{}", self.prefs.sym.gc_prefix, self.gc_name.trim()), p.pole);
                r.prec = p.mad;
                r
            }
            GcResult::Mean(f) => {
                let mut r = Record::new(Kind::Component, &format!("{}{}", self.prefs.sym.pc_prefix, self.gc_name.trim()), f.dir);
                r.prec = f.a95;
                r
            }
        };
        let mut r = r;
        r.limit1 = l1;
        r.limit2 = l2;
        r.note = self.gc_note.trim().to_string();
        self.append_record(r);
    }

    fn append_record(&mut self, r: Record) {
        if self.mode != Mode::Browser {
            return;
        }
        if let Some(sp) = self.cur_spec_mut() {
            sp.records.push(r);
            self.sel.push(false);
        }
        self.save_current();
    }

    // ------------------------------------------------------------ frame

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let (mods, up, down) = ctx.input(|i| (i.modifiers, i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown)));
        let cmd = |k| ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, k) || i.consume_key(egui::Modifiers::CTRL, k));
        let shift_cmd = |k| {
            ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::SHIFT | egui::Modifiers::COMMAND, k)
                    || i.consume_key(egui::Modifiers::SHIFT | egui::Modifiers::CTRL, k)
            })
        };
        if self.mode == Mode::Aniso {
            if shift_cmd(egui::Key::Space) {
                let pos = ctx.input(|i| i.pointer.latest_pos());
                self.aniso.toggle_maximize_at(pos);
            }
            if shift_cmd(egui::Key::F12) {
                self.aniso.clear_selection();
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::Insert)) {
                self.aniso.invert_selection();
            }
            if cmd(egui::Key::B) {
                self.prefs.browser_open = !self.prefs.browser_open;
            }
            if cmd(egui::Key::A) {
                self.aniso.select_all();
            }
            if cmd(egui::Key::R) {
                if self.aniso.project.enabled {
                    self.aniso.project.reload(self.prefs.sym.default_params);
                } else {
                    self.aniso.reload();
                }
            }
            if cmd(egui::Key::C) {
                self.shot = Some(Shot::Copy);
            }
            if cmd(egui::Key::F) {
                self.shot_dlg = true;
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F1)) {
                self.aniso.show_detail_overlay = !self.aniso.show_detail_overlay;
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F2)) {
                self.aniso.show_table_overlay = !self.aniso.show_table_overlay;
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F3)) {
                self.aniso.out_phase = false;
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F4)) && self.aniso.has_out_phase() {
                self.aniso.out_phase = true;
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F5)) {
                self.aniso.geo = false;
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F6)) && self.aniso.has_geo() {
                self.aniso.geo = true;
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::W)) {
                if self.aniso.out_phase || self.aniso.has_out_phase() {
                    self.aniso.out_phase = !self.aniso.out_phase;
                }
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::Q)) {
                if self.aniso.project.enabled {
                    self.aniso.project.step_core(-1);
                } else {
                    self.step_specimen(-10);
                }
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::E)) {
                if self.aniso.project.enabled {
                    self.aniso.project.step_core(1);
                } else {
                    self.step_specimen(10);
                }
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Q)) {
                self.aniso.step_subspecimen(-1);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::E)) {
                self.aniso.step_subspecimen(1);
            }
            if !mods.any() {
                if up {
                    self.aniso.step_subspecimen(-1);
                }
                if down {
                    self.aniso.step_subspecimen(1);
                }
            }
            if cmd(egui::Key::O) {
                self.menu_open();
            }
            if cmd(egui::Key::G) {
                self.mode = Mode::Group;
            }
            if cmd(egui::Key::N) {
                self.tools.open_ged(None, Default::default());
            }
            if cmd(egui::Key::I) {
                self.menu_convert();
            }
            if cmd(egui::Key::E) {
                self.shot = Some(Shot::Export);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F12)) {
                self.tools.settings = Some(self.prefs.clone());
            }
            return;
        }
        if self.mode != Mode::Acquisition && cmd(egui::Key::O) {
            self.menu_open();
        }
        if cmd(egui::Key::B) {
            self.mode = Mode::Browser;
        }
        if cmd(egui::Key::G) {
            self.mode = Mode::Group;
        }
        if cmd(egui::Key::N) {
            self.tools.open_ged(None, Default::default());
        }
        if cmd(egui::Key::I) {
            self.menu_convert();
        }
        if self.mode != Mode::Acquisition && cmd(egui::Key::E) {
            self.shot = Some(Shot::Export);
        }
        if self.mode != Mode::Acquisition {
            if cmd(egui::Key::Q) {
                self.step_specimen(-1);
            }
            if cmd(egui::Key::A) {
                self.step_specimen(1);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::Q)) {
                self.step_specimen(-10);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::E)) {
                self.step_specimen(10);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Q)) {
                self.step_specimen(-1);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::E)) {
                self.step_specimen(1);
            }
        }
        if cmd(egui::Key::S) && self.mode == Mode::Group {
            self.group.save_as(&self.prefs);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F12)) {
            self.tools.settings = Some(self.prefs.clone());
        }
        if !mods.any() && self.mode == Mode::Browser {
            if up {
                self.step_specimen(-1);
            }
            if down {
                self.step_specimen(1);
            }
        }
    }

    pub fn menu_open(&mut self) {
        match self.mode {
            Mode::Acquisition => {
                self.curve.choose_and_open_file();
            }
            Mode::Group => {
                self.group.open_dialog(&mut self.prefs);
                if let Some(d) = self.prefs.browser_dir.clone() {
                    self.sync_browser_dir(d, true);
                }
                self.br_active_file = self.prefs.file.clone();
            }
            Mode::Aniso => {
                self.aniso.open_dialog(&mut self.prefs);
                if let Some(d) = self.prefs.browser_dir.clone() {
                    self.sync_browser_dir(d, true);
                }
                self.br_active_file = self.prefs.file.clone();
            }
            _ => {
                let mut dlg = crate::fdialog::FileDialog::new()
                    .set_title("Open")
                    .add_filter("JR6 file(s) (*.jr6)", &["jr6", "JR6"])
                    .add_filter("JRA file(s) (*.jra)", &["jra", "JRA"])
                    .add_filter("RS3 specimen(s) (*.rs3)", &["rs3", "RS3"])
                    .add_filter("Geological file(s) (*.ged)", &["ged", "GED"])
                    .add_filter("GSC-Pacific PMD file(s) (*.pmd)", &["pmd", "PMD"])
                    .add_filter("All files", &["*"]);
                if let Some(d) = self.prefs.open_dir.clone().or_else(|| self.prefs.browser_dir.clone()) {
                    dlg = dlg.set_directory(d);
                }
                if let Some(f) = dlg.pick_files() {
                    self.open_paths(f);
                }
            }
        }
    }

    pub fn menu_open_folder(&mut self) {
        if self.mode == Mode::Acquisition {
            self.curve.choose_and_open_folder();
            return;
        }
        let mut dlg = crate::fdialog::FileDialog::new().set_title("Open folder of specimen / JR6 files");
        if let Some(d) = self.br_dir.clone().or_else(|| self.prefs.browser_dir.clone()) {
            dlg = dlg.set_directory(d);
        }
        if let Some(dir) = dlg.pick_folder() {
            self.set_browser_dir(dir);
        }
    }

    /// File > Convert specimen file(s): other formats to .rs3 in a chosen folder.
    pub fn menu_convert(&mut self) {
        let mut dlg = crate::fdialog::FileDialog::new().set_title("Convert specimen file(s)").add_filter("GSC-Pacific PMD file(s) (*.pmd)", &["pmd", "PMD"]).add_filter("JR6 file(s) (*.jr6)", &["jr6", "JR6"]);
        if let Some(d) = self.prefs.open_dir.clone() {
            dlg = dlg.set_directory(d);
        }
        let Some(files) = dlg.pick_files() else { return };
        self.open_preview(files);
        if !self.pv_specs.is_empty() {
            self.make_specimen_files();
        }
    }

    fn menubar(&mut self, ui: &mut Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            let has_spec = self.cur_spec().is_some();
            ui.menu_button("File", |ui| {
                ui.menu_button("New", |ui| {
                    if item(ui, "Geological file", "Ctrl+N", true) {
                        self.tools.open_ged(None, Default::default());
                    }
                });
                if item(ui, "Specimen type and volume…", "", true) {
                    self.curve.edit_specimen();
                }
                if item(ui, "Open ...", "Ctrl+O", true) {
                    self.menu_open();
                }
                if item(ui, "Open Folder ...", "", true) {
                    self.menu_open_folder();
                }
                if item(ui, "Browser", "Ctrl+B", true) {
                    self.mode = Mode::Browser;
                }
                if item(ui, "Group statistics", "Ctrl+G", true) {
                    self.mode = Mode::Group;
                }
                if item(ui, "Convert specimen file(s) ...", "Ctrl+I", true) {
                    self.menu_convert();
                }
                ui.separator();
                if item(ui, "Save as ...", "Ctrl+S", self.mode == Mode::Group && !self.group.items.is_empty()) {
                    self.group.save_as(&self.prefs);
                }
                if item(ui, "Reload", "Ctrl+R", true) {
                    match self.mode {
                        Mode::Browser => {
                            if self.pv_files.len() > 1 {
                                let f = self.pv_files.clone();
                                self.open_preview(f);
                            } else if let Some(p) = self
                                .br_active_file
                                .clone()
                                .or_else(|| self.br_cur.and_then(|i| self.br_files.get(i).cloned()))
                                .or_else(|| self.pv_files.first().cloned())
                            {
                                self.select_file_path(p);
                            }
                        }
                        Mode::Group => self.group.reload(),
                        Mode::Aniso => {
                            if self.aniso.project.enabled {
                                self.aniso.project.reload(self.prefs.sym.default_params);
                            } else {
                                self.aniso.reload();
                            }
                        }
                        Mode::Acquisition => self.curve.reload_file(),
                    }
                }
                if item(ui, "Close", "", true) {
                    match self.mode {
                        Mode::Group => self.group = Default::default(),
                        Mode::Aniso => self.aniso = Default::default(),
                        Mode::Acquisition => self.curve.clear_dataset(),
                        Mode::Browser => {
                            self.pv_specs = vec![];
                            self.pv_files.clear();
                            self.pv_cur = 0;
                            self.sel_cubes = vec![];
                            self.br_cur = None;
                            self.br_active_file = None;
                        }
                    }
                }
                if !self.embedded {
                    ui.separator();
                    if item(ui, "Exit", "", true) {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            });
            ui.menu_button("View", |ui| {
                for t in Tab::ALL {
                    if item(ui, t.label(), "", self.mode == Mode::Browser) {
                        self.tab = t;
                    }
                }
                ui.separator();
                let can_step = has_spec
                    || (self.mode == Mode::Browser && (!self.br_files.is_empty() || !self.br_groups.is_empty()))
                    || (self.mode == Mode::Aniso && !self.aniso.tensors.is_empty())
                    || self.mode == Mode::Acquisition;
                if item(ui, "Previous specimen", "Q", can_step) {
                    if self.mode == Mode::Acquisition {
                        self.curve.select_specimen_by_offset(-1);
                    } else {
                        self.step_specimen(-1);
                    }
                }
                if item(ui, "Next specimen", "E", can_step) {
                    if self.mode == Mode::Acquisition {
                        self.curve.select_specimen_by_offset(1);
                    } else {
                        self.step_specimen(1);
                    }
                }
                ui.separator();
                let mut d = self.prefs.dark;
                if ui.checkbox(&mut d, "Dark theme").changed() {
                    self.prefs.dark = d;
                    self.curve.sync_theme_pref(d);
                    apply_style(ui.ctx(), d);
                }
                let mut b = self.prefs.browser_open;
                if ui.checkbox(&mut b, if self.mode == Mode::Aniso { "File browser (Ctrl+B)" } else { "File browser" }).changed() {
                    self.prefs.browser_open = b;
                }
                let mut sg = self.prefs.show_group_tab;
                if ui.checkbox(&mut sg, "Show Group statistics tab").on_hover_text("Show or hide the Group statistics tab in the page tab strip (always reachable via File > Group statistics or Ctrl+G)").changed() {
                    self.prefs.show_group_tab = sg;
                    if !sg && self.mode == Mode::Group {
                        self.mode = Mode::Browser;
                    }
                    self.prefs.save();
                }
                let mut h = self.prefs.oop_highlight;
                if ui.checkbox(&mut h, "Highlight out-of-phase AMS").on_hover_text("A fat red outline around the Out-of-phase AMS button while the out-of-phase AMS is shown, so you do not forget what you are looking at").changed() {
                    self.prefs.oop_highlight = h;
                    self.prefs.save();
                }
            });
            ui.menu_button("Graphics", |ui| {
                if item(ui, "Save graphics to file ...", "Ctrl+F", true) {
                    self.shot_dlg = true;
                }
                if item(ui, "Copy to clipboard", "Ctrl+C", true) {
                    self.shot = Some(Shot::Copy);
                }
            });
            ui.menu_button("Tools", |ui| {
                if item(ui, "Coordinate system rotation", "", true) {
                    self.tools.open(crate::tools::Win::Rotation);
                }
                if item(ui, "Plane from 2 lineations", "", true) {
                    self.tools.open(crate::tools::Win::Plane);
                }
                if item(ui, "Angle between vectors", "", true) {
                    self.tools.open(crate::tools::Win::Angle);
                }
                if item(ui, "Magnetic inclination", "", true) {
                    self.tools.open(crate::tools::Win::Inclination);
                }
                if item(ui, "VGP calculator", "", true) {
                    self.tools.open(crate::tools::Win::Vgp);
                }
                if item(ui, "Specimen records table", "", true) {
                    self.tools.open(crate::tools::Win::Records);
                }
            });
            ui.menu_button("Auxiliary", |ui| {
                if item(ui, "Settings", "F12", true) {
                    self.tools.settings = Some(self.prefs.clone());
                }
            });
            ui.menu_button("Help", |ui| {
                if item(ui, "About ARM Studio", "", true) {
                    self.tools.open(crate::tools::Win::About);
                }
                ui.separator();
                crate::icon::shortcut_rows(ui);
                if !self.embedded {
                    ui.separator();
                    if ui.checkbox(&mut self.prefs.update_check, "Look for a new version at start").on_hover_text("When on, the program asks github.com once at start whether a newer release exists (nothing about you or your data is sent). The result is shown at the top right.").changed() {
                        self.prefs.save();
                    }
                }
            });

            if !self.embedded {
                self.update_indicator(ui);
            }
        });
    }

    /// The page tabs as their own strip under the menu bar, with any active notice pill at the right end so it never
    /// overlaps plot card headers or `(i)` icons.
    fn page_tab_strip(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for &(m, l) in crate::app::MODE_TABS {
                if m == Mode::Group && !self.prefs.show_group_tab && self.mode != Mode::Group {
                    continue;
                }
                let sel = self.mode == m;
                let btn = egui::Button::selectable(sel, RichText::new(l).strong());
                if ui.add(btn).clicked() {
                    self.mode = m;
                    self.specimen_changed();
                }
            }
            if let Some(n) = self.notice.clone() {
                let col = notice_color(n.kind);
                let first = n.msg.lines().next().unwrap_or("").to_string();
                let mut clear = false;
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("\u{2715}").on_hover_text("Hide the notice").clicked() {
                        clear = true;
                    }
                    let frame = egui::Frame::group(ui.style()).stroke(Stroke::new(1.2, col)).inner_margin(Vec2::new(6.0, 2.0));
                    frame.show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(first).color(col).small()).truncate())
                            .on_hover_text(&n.msg);
                    });
                });
                if clear {
                    self.notice = None;
                }
            }
        });
    }

    fn info_bar(&self, ui: &mut Ui) {
        let h = 24.0;
        let dark = ui.visuals().dark_mode;
        let Some(sp) = self.cur_spec() else {
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), h),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.label(RichText::new(match self.mode {
                        Mode::Browser => "Choose a folder or specimen file on the left to inspect raw measurements.",
                        _ => "",
                    }).weak().small());
                },
            );
            return;
        };
        let o = &sp.header.orient;
        let pair = |p: Option<(f64, f64)>| p.map(|(a, b)| format!("{}/{}", trim_num(a), trim_num(b))).unwrap_or_else(|| "—".into());
        let p = o.params.p;
        let full_orient = format!(
            "Specimen orientation: {}\nBedding: {}\nFold axis: {}\nOrientation parameters: {} {} {} {}",
            pair(o.spec),
            pair(o.bedding),
            pair(o.fold),
            p[0],
            p[1],
            p[2],
            p[3],
        );
        let pill = |ui: &mut Ui, text: &str, bg: Color32, fg: Color32, tip: &str| {
            let resp = egui::Frame::new()
                .fill(bg)
                .corner_radius(egui::CornerRadius::same(4))
                .inner_margin(egui::Margin::symmetric(6, 1))
                .show(ui, |ui| {
                    ui.label(RichText::new(text).size(11.0).strong().color(fg));
                })
                .response;
            if !tip.is_empty() {
                resp.on_hover_text(tip);
            }
        };
        let (demag_bg, demag_fg) = if dark {
            (Color32::from_rgb(0x1f, 0x35, 0x52), Color32::from_rgb(0x93, 0xc5, 0xfd))
        } else {
            (Color32::from_rgb(0xdb, 0xea, 0xfe), Color32::from_rgb(0x1e, 0x40, 0xaf))
        };
        let (rec_bg, rec_fg) = if dark {
            (Color32::from_rgb(0x26, 0x2a, 0x31), Color32::from_rgb(0xd9, 0xdc, 0xe1))
        } else {
            (Color32::from_rgb(0xe5, 0xe7, 0xeb), Color32::from_rgb(0x1f, 0x29, 0x37))
        };
        let (sel_bg, sel_fg) = if dark {
            (Color32::from_rgb(0x4a, 0x3e, 0x16), Color32::from_rgb(0xfd, 0xe0, 0x47))
        } else {
            (Color32::from_rgb(0xfe, 0xf0, 0x8a), Color32::from_rgb(0x71, 0x3f, 0x12))
        };
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), h),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new(&sp.header.name).strong().size(12.0));
                pill(ui, sp.demag.label(), demag_bg, demag_fg, "Demagnetization / measurement type");
                pill(
                    ui,
                    &format!("Records (n={})", sp.records.len()),
                    rec_bg,
                    rec_fg,
                    &format!("Demag steps: (n={}) · Saved analyses: (n={})", sp.n_demag(), sp.n_analyses()),
                );
                pill(
                    ui,
                    &format!("Selected (n={})", self.sel_cubes.len()),
                    sel_bg,
                    sel_fg,
                    "Selected sub-specimens in the left list",
                );
                ui.separator();
                let compact_orient = format!("Spec {} · Bed {}", pair(o.spec), pair(o.bedding));
                ui.add(egui::Label::new(RichText::new(compact_orient).small().weak().monospace()).truncate())
                    .on_hover_text(full_orient);
            },
        );
    }

    /// Top toolbar of `Set plots`: sub-view tabs, coordinate chips, and a compact Import menu — matching the AMS and TX blueprints.
    fn browser_toolbar(&mut self, ui: &mut Ui) {
        let mut import_susc = false;
        let mut import_ged = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for t in Tab::ALL {
                let tip = match t {
                    Tab::Overview => "Four-pane overview (stereonet, Zijderveld, decay, susceptibility)",
                    Tab::Module => "Normalized magnitude and components vs step",
                    Tab::Xyz => "Vector components X, Y, Z vs step",
                    Tab::Pca => "Principal component analysis (line / great-circle fitting)",
                    Tab::Great => "Great-circle plane intersections and Fisher statistics",
                    Tab::Edit => "Inspect and edit raw specimen records",
                };
                if ui.add(egui::Button::selectable(self.tab == t, t.label())).on_hover_text(tip).clicked() {
                    self.tab = t;
                }
            }
            ui.separator();
            let avail: Vec<bool> = match self.cur_spec() {
                Some(sp) => Coord::ALL.iter().map(|&c| sp.header.orient.available(c)).collect(),
                None => vec![true, false, false, false],
            };
            let eff = self.cur_spec().map(|s| self.eff_coord(s)).unwrap_or(self.coord);
            for (k, c) in Coord::ALL.iter().enumerate() {
                let r = ui.add_enabled(avail[k], egui::Button::selectable(eff == *c, c.label())).on_hover_text(c.long());
                if r.clicked() {
                    self.coord = *c;
                    self.zoom = None;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                info_icon(
                    ui,
                    "Switch views above, pick coordinate system (Spec / Geo / Tilt / Full), or use Import to attach susceptibility or geological orientation JSON data.\nDrag on the stereonet or Zijderveld plot to select or zoom; press Esc to clear selection then reset zooms.",
                );
                let cfg = egui::containers::menu::MenuConfig::new()
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
                egui::containers::menu::MenuButton::new("Import")
                    .config(cfg)
                    .ui(ui, |ui| {
                        if ui.button("Import geological data…").on_hover_text("Read the _geo dependancy JSON of this folder").clicked() {
                            import_ged = true;
                            ui.close();
                        }
                        if ui.button("Import susceptibility…").on_hover_text("Add a susceptibility column from an imported file").clicked() {
                            import_susc = true;
                            ui.close();
                        }
                    });
            });
        });
        if import_ged {
            self.import_ged_all();
        }
        if import_susc {
            self.import_susceptibility(true);
        }
    }


    pub fn records_list(&mut self, ui: &mut Ui) {
        let Some(sp) = self.cur_spec().cloned() else { return };
        let hdr = ui.add(egui::Label::new(RichText::new("#    State").monospace().strong()).sense(Sense::click())).on_hover_text("Click here to deselect all records");
        if hdr.clicked() {
            self.sel = vec![false; sp.records.len()];
            self.lim = (None, None);
            self.reset_analysis();
            self.update_lim_text();
        }
        let mut clicked: Option<(usize, egui::Modifiers)> = None;
        egui::ScrollArea::vertical().id_salt("records").auto_shrink([false, false]).show(ui, |ui| {
            for (i, r) in sp.records.iter().enumerate() {
                let s = self.sel.get(i).copied().unwrap_or(false);
                let mut t = RichText::new(format!("{:<4} {}", i + 1, state_label(&sp, r))).monospace();
                if !r.kind.is_demag() {
                    t = t.color(self.pal().saved);
                }
                let resp = ui.add(egui::Button::selectable(s, t).min_size(Vec2::new(ui.available_width(), 0.0)));
                if resp.clicked() {
                    clicked = Some((i, ui.input(|i| i.modifiers)));
                }
            }
        });
        if let Some((i, m)) = clicked {
            self.click_record(i, m);
        }
    }

    /// The two left trees, each collapsed to a 30 px AMS-style strip when closed; widths are remembered in the prefs.
    fn trees(&mut self, ui: &mut Ui) {
        if !self.prefs.browser_open {
            let vlabel = if self.br_group_by_specimen { "S\np\ne\nc\ns" } else { "F\ni\nl\ne\ns" };
            collapsed_strip(ui, "arm_tree_strip1", "Show the collection tree", vlabel, &mut self.prefs.browser_open);
        } else {
            let r = egui::Panel::left("arm_tree_collection")
                .resizable(true)
                .default_size(self.prefs.browser_w.clamp(150.0, 480.0))
                .min_size(150.0)
                .max_size(480.0)
                .show(ui, |ui| {
                    if self.mode == Mode::Aniso {
                        self.aniso.project.sidebar(ui, self.prefs.sym.default_params, &mut self.prefs.browser_open);
                        if !self.aniso.project.enabled { ui.separator(); crate::trees::collection_tree(self, ui); }
                    } else { crate::trees::collection_tree(self, ui); }
                });
            let w = r.response.rect.width().round();
            if (w - self.prefs.browser_w).abs() > 1.0 {
                self.prefs.browser_w = w;
            }
        }
        // The sub-specimen tree follows whatever file the specimen bar points at on every page except the
        // Anisotropy tab: there the user wants only the specimen bar and the anisotropy panel ("left and
        // rightmost ones", 2026-12-17), so a third column would be dead weight.
        if !matches!(self.mode, Mode::Aniso) {
            if !self.prefs.tree2_open {
                collapsed_strip(ui, "arm_tree_strip2", "Show the sub-specimen tree", "S\nu\nb\ns", &mut self.prefs.tree2_open);
            } else {
                let r = egui::Panel::left("arm_tree_cubes")
                    .resizable(true)
                    .default_size(self.prefs.tree2_w.clamp(140.0, 400.0))
                    .min_size(140.0)
                    .max_size(400.0)
                    .show(ui, |ui| crate::trees::sub_specimen_tree(self, ui));
                let w = r.response.rect.width().round();
                if (w - self.prefs.tree2_w).abs() > 1.0 {
                    self.prefs.tree2_w = w;
                }
            }
        }
    }

    /// One frame behind the panic guard: a step that panics is stopped and reported, the program carries on. The
    /// headless self-test drives the same function (`selftest.rs`).
    pub fn ui_tab(&mut self, ui: &mut Ui) {
        self.frame_guarded(ui);
    }

    pub fn frame_guarded(&mut self, ui: &mut Ui) {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.ui_root(ui)));
        if r.is_err() {
            let msg = crate::crash::take_last().unwrap_or_else(|| "unknown error".into());
            self.info = Some(format!("Something went wrong and the step was stopped; the program is still running and no file was changed.\n\n{msg}"));
            self.tools = Default::default();
        }
    }

    pub fn ui_root(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.plot_marks.clear();
        if !self.embedded {
            self.up.poll();
            if !self.update_started {
                self.update_started = true;
                crate::update::clean_leftovers();
                if self.prefs.update_check && std::env::var_os("ARM_STUDIO_NO_UPDATE_CHECK").is_none() && std::env::var_os("ARM_STUDIO_SCRIPT").is_none() {
                    self.up.check(&ctx, false);
                }
            }
        }
        self.shortcuts(&ctx);
        if self.current_project_sig() != self.br_project_sig {
            self.rebuild_specimen_groups();
        }
        egui::Panel::top("arm_menubar").show(ui, |ui| self.menubar(ui));
        egui::Panel::top("arm_pagetabs").show_separator_line(true).show(ui, |ui| self.page_tab_strip(ui));
        if self.mode == Mode::Browser {
            egui::Panel::top("arm_browser_toolbar").show_separator_line(true).show(ui, |ui| self.browser_toolbar(ui));
            egui::Panel::bottom("arm_infobar").show(ui, |ui| self.info_bar(ui));
        } else if self.mode == Mode::Aniso {
            let pal = self.pal();
            egui::Panel::bottom("arm_aniso_statusbar").show(ui, |ui| crate::aniso_ui::status_bar(&self.aniso, ui, &pal));
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| p.exists())
                .collect()
        });
        if !dropped.is_empty() {
            if self.mode == Mode::Acquisition {
                self.open_acquisition_paths(dropped);
            } else {
                self.open_paths(dropped);
            }
        }
        let empty = self.pv_specs.is_empty() && self.aniso.tensors.is_empty()
            && self.group.specs.is_empty() && self.group.items.is_empty();
        self.curve.specimen_setup(ui, empty);
        // Keep the leftmost filetree visible on every ARM page except Acquisition test (which provides its own Files tree).
        if self.mode != Mode::Acquisition {
            self.trees(ui);
        }
        match self.mode {
            Mode::Browser => self.browser_page(ui),
            Mode::Group => {
                let pal = self.pal();
                self.group.sel_names = self.selected_cube_names();
                let r = crate::group::page(&mut self.group, ui, &mut self.prefs, &pal);
                self.shot_rect = r;
            }
            Mode::Aniso => {
                let pal = self.pal();
                if self.aniso.project.enabled {
                    self.prefs.aniso_project = self.aniso.project.project.as_ref().map(|p| p.path.clone());
                    self.prefs.aniso_project_discovery_done = true;
                    let prefs = self.prefs.clone(); self.aniso.sync_project(&prefs);
                } else {
                    if self.prefs.aniso_project.is_some() { self.prefs.aniso_project_discovery_done = true; }
                    self.prefs.aniso_project = None;
                // the Specimens list follows whatever file the specimen bar points at (user decision 2026-12-17)
                self.aniso.follow_names = self.pv_specs.iter().map(|s| s.header.name.clone()).collect();
                if !self.pv_specs.is_empty() {
                    self.aniso.follow_sel = self.pv_cur.min(self.pv_specs.len() - 1);
                }
                self.aniso.follow_meas = self
                    .pv_specs
                    .get(self.aniso.follow_sel)
                    .map(|sp| sp.records.iter().map(|r| r.dir).collect())
                    .unwrap_or_default();
                }
                let r = crate::aniso_ui::page(&mut self.aniso, ui, &mut self.prefs, &pal, &mut self.aniso_zoom);
                if let Some(k) = self.aniso.picked_ext.take() {
                    if self.aniso.project.enabled {
                        if let Some(name) = self.aniso.follow_names.get(k) { self.aniso.project.cube = name.clone(); }
                    } else {
                    // a row click mirrors into the cube selection exactly like a sub-specimen tree click
                    if k < self.pv_specs.len() {
                        self.sel_cubes.clear();
                        self.sel_cubes.push(k);
                        self.set_cur_cube(k);
                    }
                    }
                }
                self.shot_rect = r;
            }
            Mode::Acquisition => {
                self.curve.ui_subtab(ui);
            }
        }
        let pal = self.pal();
        crate::tools::windows(self, &ctx, &pal);
        self.notice_card(&ctx);
        crate::shot::window(self, &ctx);
        self.messages(&ctx);
        if !self.embedded {
            self.update_window(&ctx);
        }
        self.handle_shot(&ctx);
        // Esc with nothing open: in Aniso mode -> overlays/maximized -> selection -> all zooms (AMS order).
        if self.mode != Mode::Acquisition && ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !egui::Popup::is_any_open(&ctx) {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                if self.mode == Mode::Aniso {
                    if !self.aniso.close_overlays() {
                        if self.aniso.has_selection() {
                            self.aniso.clear_selection();
                        } else if self.aniso.is_any_zoomed(&self.aniso_zoom) {
                            self.aniso.reset_all_zooms(&mut self.aniso_zoom);
                        }
                    }
                } else {
                    // selection first, then the zooms back - the AMS Studio order
                    let had = self.sel.iter().any(|s| *s) || !self.aniso.picked.is_empty();
                    if had {
                        self.clear_selections();
                    } else {
                        for v in self.net_views.values_mut() {
                            v.reset();
                        }
                        self.aniso_zoom.reset();
                        self.zoom = None;
                    }
                }
            }
        }
        crate::script::step(self, &ctx);
        // remember settings, the open file and the window size
        let pg = format!("{}:{}:{}", mode_token(self.mode), tab_token(self.tab), coord_token(self.coord));
        if self.prefs.page.as_deref() != Some(pg.as_str()) {
            self.prefs.page = Some(pg);
        }
        let size = ctx.content_rect().size();
        let sz = [size.x.round(), size.y.round()];
        if !self.embedded && self.last_size != Some(sz) {
            self.last_size = Some(sz);
            self.prefs.win = Some(sz);
        }
        if self.prefs != self.prefs_saved && !ctx.input(|i| i.pointer.any_down()) {
            self.prefs.save();
            self.prefs_saved = self.prefs.clone();
        }
    }

    fn messages(&mut self, ctx: &egui::Context) {
        if let Some(msg) = self.info.clone() {
            let mut close = false;
            let mut browse = false;
            egui::Window::new("ARM Studio").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
                ui.set_max_width(560.0);
                ui.label(&msg);
                ui.add_space(6.0);
                if self.confirm_browse.is_some() {
                    ui.label("Do you want to browse through the saved files?");
                    ui.horizontal(|ui| {
                        if ui.button("Yes").clicked() {
                            browse = true;
                        }
                        if ui.button("No").clicked() {
                            close = true;
                        }
                    });
                } else if ui.button("OK").clicked() {
                    close = true;
                }
            });
            if browse {
                if let Some(d) = self.confirm_browse.take() {
                    self.set_browser_dir(d);
                    self.mode = Mode::Browser;
                    if !self.br_files.is_empty() {
                        self.select_file(0);
                    }
                }
                self.info = None;
            }
            if close {
                self.info = None;
                self.confirm_browse = None;
            }
        }
    }

    /// A short non-blocking notice at the top right (the AMS Studio pattern): it fades by itself.
    pub fn note(&mut self, msg: impl ToString) {
        self.notice = Some(Notice { msg: msg.to_string(), kind: NoticeKind::Info, t0: 0.0 });
    }
    pub fn warn(&mut self, msg: impl ToString) {
        self.notice = Some(Notice { msg: msg.to_string(), kind: NoticeKind::Warn, t0: 0.0 });
    }
    pub fn err(&mut self, msg: impl ToString) {
        self.notice = Some(Notice { msg: msg.to_string(), kind: NoticeKind::Err, t0: 0.0 });
    }

    /// One plot pane as a card matching AMS Studio / Anisotropy: 8 px rounded frame, header with title and (i) icon,
    /// subtle bottom hairline. Returns the inner rectangle the drawing code gets; it is recorded for Save Graphics To File.
    pub fn card(&mut self, ui: &mut Ui, tag: PlotTag, rect: Rect) -> Rect {
        let pal = self.pal();
        plots::card_painter(ui.painter(), rect, &pal);
        let head = Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.min.y + 26.0));
        let (title, hint) = self.card_meta(tag);
        let sep_col = if pal.dark { Color32::from_rgb(0x26, 0x2a, 0x31) } else { pal.grid };
        ui.painter().line_segment(
            [Pos2::new(rect.min.x + 8.0, head.max.y), Pos2::new(rect.right() - 8.0, head.max.y)],
            Stroke::new(1.0, sep_col),
        );
        plots::text_bold(ui.painter(), head.left_center() + Vec2::new(10.0, 0.0), Align2::LEFT_CENTER, title, 12.5, pal.fg);
        let icon_rect = Rect::from_min_max(Pos2::new(rect.right() - 28.0, head.min.y), Pos2::new(rect.right() - 4.0, head.max.y));
        let mut hui = ui.new_child(egui::UiBuilder::new().max_rect(icon_rect).scope_id(ui.scope_id().with(("arm_card_head", tag))));
        hui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            info_icon(ui, &hint);
        });
        // the plot area is the card minus its header strip and a one point border
        let inner = Rect::from_min_max(Pos2::new(rect.min.x + 1.0, head.max.y + 1.0), rect.max - Vec2::new(1.0, 1.0));
        self.plot_marks.push((tag, inner));
        inner
    }

    /// Title and hover explanation of a card, from the state of the window at this moment.
    pub fn card_meta(&self, tag: PlotTag) -> (String, String) {
        let proj = self.prefs.proj.label();
        let cname = self.cur_spec().map(|s| self.eff_coord(s)).unwrap_or(self.coord);
        match tag {
            PlotTag::Stereo => ("Stereonet".into(), format!("The demagnetization path in {} coordinates, projected with {}. Filled markers lie in the lower hemisphere, open ones in the upper; the first step carries a cross. Small circles and squares are the saved PCA lines and great circles.", cname.long(), proj)),
            PlotTag::Zijd => ("Zijderveld".into(), format!("The horizontal and the vertical projection of the same vectors ({} plane, {}), as set in Settings. Drag a rectangle to zoom, click the diagram to restore.", if self.prefs.zijd.vertical_we { "vertical W-E" } else { "vertical N-S" }, if self.prefs.zijd.north_top { "north up" } else { "east up" })),
            PlotTag::Decay => ("M / Mmax decay".into(), "The norm of the natural remanence divided by its largest value, against the step. Log y shows decades; the components and K/Kmax can be added on the Module plot tab.".to_string()),
            PlotTag::Susc => ("Susceptibility".into(), "k against the step, or the table of every record: double-click the pane to switch. The unit is the one set in Settings.".to_string()),
            PlotTag::ModuleTab => ("M / Mmax vs step".into(), "M, Mx, My, Mz and K/Kmax against the step, with a cursor read-out below; click the pane to keep the cross hair. The log axes show decades instead of linear steps.".to_string()),
        }
    }

    /// The module plot series of the Preview window (M alone, or M and the components with MXYZ).
    fn preview_module_show(&self, preview: bool) -> [bool; 5] {
        if preview && self.preview_mxyz {
            [true, true, true, true, false]
        } else {
            [true, false, false, false, false]
        }
    }

    /// One pane of the Save Graphics window drawn again at high dpi: the same code as on screen.
    pub fn draw_mark(&mut self, ui: &mut Ui, tag: PlotTag, inner: Rect) {
        let Some(sp) = self.cur_spec().cloned() else { return };
        let c = self.eff_coord(&sp);
        match tag {
            PlotTag::Stereo => {
                self.net_plot(ui, inner, &sp, c, true, false, 0);
            }
            PlotTag::Zijd => {
                self.zijd_plot(ui, inner, &sp, c, false);
            }
            PlotTag::Decay => {
                let show = self.preview_module_show(true);
                self.module_plot(ui, inner, &sp, c, show, true, [false, self.decay_log_y]);
            }
            PlotTag::Susc => {
                self.susc_plot(ui, inner, &sp, c);
            }
            PlotTag::ModuleTab => {
                self.module_plot(ui, inner, &sp, c, self.module_show, false, [self.module_log_x, self.module_log_y]);
            }
        }
    }

    /// Tracks the 8-second auto-expiry of `self.notice` (drawn inline in `page_tab_strip` so it never covers plots).
    fn notice_card(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time as f64);
        if let Some(n) = self.notice.as_mut() {
            if n.t0 <= 0.5 {
                n.t0 = now;
            } else if now - n.t0 > 8.0 {
                self.notice = None;
            }
        }
    }

    fn handle_shot(&mut self, ctx: &egui::Context) {
        if let Some(kind) = self.shot.take() {
            if let Some(r) = self.shot_rect {
                let slot = self.shot_slot.clone();
                let c2 = ctx.clone();
                ctx.request_screenshot(move |img| {
                    *slot.lock().unwrap() = Some(img);
                    c2.request_repaint();
                });
                self.shot_pending = Some((kind, r, ctx.pixels_per_point()));
            }
        }
        let img = self.shot_slot.lock().unwrap().take();
        if let (Some(img), Some((kind, r, ppp))) = (img, self.shot_pending.take()) {
            let x0 = (r.left() * ppp).max(0.0) as usize;
            let y0 = (r.top() * ppp).max(0.0) as usize;
            let x1 = ((r.right() * ppp) as usize).min(img.size[0]);
            let y1 = ((r.bottom() * ppp) as usize).min(img.size[1]);
            if x1 <= x0 || y1 <= y0 {
                return;
            }
            let w = x1 - x0;
            let h = y1 - y0;
            let mut px = Vec::with_capacity(w * h);
            for y in y0..y1 {
                px.extend_from_slice(&img.pixels[y * img.size[0] + x0..y * img.size[0] + x1]);
            }
            let ci = egui::ColorImage::new([w, h], px);
            match kind {
                Shot::Copy => ctx.copy_image(ci),
                Shot::Export => {
                    let name = self.cur_spec().map(|s| file_stem_for(&s.header.name)).unwrap_or_else(|| "arm-studio".into());
                    let mut dlg = crate::fdialog::FileDialog::new().set_title("Export graphics").add_filter("PNG image (*.png)", &["png"]).set_file_name(format!("{name}_{}.png", self.tab.label().replace(' ', "_")));
                    if let Some(d) = self.prefs.out_dir.clone() {
                        dlg = dlg.set_directory(d);
                    }
                    if let Some(p) = dlg.save_file() {
                        let mut buf = image::RgbaImage::new(w as u32, h as u32);
                        for (i, c) in ci.pixels.iter().enumerate() {
                            let [r, g, b, a] = c.to_srgba_unmultiplied();
                            buf.put_pixel((i % w) as u32, (i / w) as u32, image::Rgba([r, g, b, a]));
                        }
                        if let Err(e) = buf.save(&p) {
                            self.err(format!("{}: {e}", p.display()));
                        }
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ pages

    fn browser_page(&mut self, ui: &mut Ui) {
        egui::CentralPanel::default().frame(egui::Frame::NONE.inner_margin(4.0).fill(ui.visuals().panel_fill)).show(ui, |ui| {
            if self.pv_specs.is_empty() {
                let msg = self.br_error.clone().unwrap_or_else(|| {
                    if self.br_groups.is_empty() && self.br_files.is_empty() {
                        "No specimen files (.rs3) or JR6 files in this folder. Choose another folder on the left.".into()
                    } else {
                        "Click on a file on the left to open it.".into()
                    }
                });
                ui.centered_and_justified(|ui| ui.label(RichText::new(msg).weak()));
                return;
            }
            let rect = ui.available_rect_before_wrap();
            self.shot_rect = Some(rect);
            match self.tab {
                Tab::Overview => self.overview(ui, rect),
                Tab::Module => self.module_tab(ui, rect),
                Tab::Xyz => self.xyz_tab(ui, rect),
                Tab::Pca => self.pca_tab(ui, rect),
                Tab::Great => self.gc_tab(ui, rect),
                Tab::Edit => crate::tools::edit_tab(self, ui),
            }
        });
    }

    // ------------------------------------------------------------ drawing helpers

    /// Demagnetization vectors and their selection in the current coordinate system.
    fn demag_data(&self, sp: &Specimen, c: Coord) -> (Vec<usize>, Vec<V3>, Vec<bool>) {
        let d = sp.demag_indices();
        let v: Vec<V3> = d.iter().map(|&i| sp.vec_in(i, c).unwrap_or(sp.records[i].vector())).collect();
        let s: Vec<bool> = d.iter().map(|&i| self.sel.get(i).copied().unwrap_or(false)).collect();
        (d, v, s)
    }

    /// Spherical projection of the demagnetization path with analyses on top. The window also takes the pointer:
    /// a drag draws a rubber band that selects the markers inside it (the AMS Studio basics).
    pub(crate) fn net_plot(&mut self, ui: &mut Ui, rect: Rect, sp: &Specimen, c: Coord, show_saved: bool, gc_view: bool, zk: u8) {
        let pal = self.pal();
        let p = ui.painter_at(rect);
        // the zoom state of this net (Ctrl + scroll zooms about the pointer; plain scroll and middle-drag pan)
        let mut view = self.net_views.get(&zk).copied().unwrap_or_default();
        let net = plots::net_in_rect(rect, self.prefs.proj, &view);
        let geo = c != Coord::Spec;
        net.frame(&p, &pal, if geo { ["N", "E", "S", "W"] } else { ["+X", "+Y", "-X", "-Y"] });
        plots::hemisphere_legend(&p, rect, &pal);
        let (di, v, s) = self.demag_data(sp, c);
        // what the pointer can touch: (screen position, kind bits, record index, step along the path)
        let mut hits: Vec<(Pos2, u8, usize, usize)> = vec![];
        net.path(&p, &v, pal.weak);
        if show_saved {
            for (i, r) in sp.records.iter().enumerate() {
                if r.kind.is_demag() {
                    continue;
                }
                let Some(d) = sp.dir_in(i, c) else { continue };
                if r.kind == Kind::GreatCircle {
                    net.great_circle(&p, d, pal.saved, 1.4);
                    let (q, down) = net.pos(d);
                    plots::marker(&p, q, 4.5, Marker::Square, pal.saved, down, pal.bg, false);
                    hits.push((q, 2, i, i));
                } else {
                    net.small_circle(&p, d, r.prec, pal.saved, 1.2);
                    let (q, down) = net.pos(d);
                    plots::marker(&p, q, 4.8, Marker::Square, pal.saved, down, pal.bg, false);
                    hits.push((q, 4, i, i));
                }
            }
        }
        for (k, d) in v.iter().enumerate() {
            let (q, down) = net.pos(*d);
            let col = if geo && !s[k] { pal.horiz } else if !s[k] { pal.data } else { pal.sel };
            plots::marker(&p, q, 3.6, Marker::Circle, col, down, pal.bg, s[k]);
            if k == 0 {
                plots::cross(&p, q, 9.0, col);
            }
            hits.push((q, 1, di[k], k));
        }
        let m = sp.header.orient.matrix(c).unwrap_or(I3);
        if let Some(f) = self.pca_result() {
            let d = mat_vec(&m, f.dir);
            net.small_circle(&p, d, f.mad, pal.fit, 1.6);
            let (q, down) = net.pos(d);
            plots::marker(&p, q, 5.0, Marker::Square, pal.fit, down, pal.bg, false);
            hits.push((q, 8, usize::MAX, usize::MAX));
        }
        if gc_view || show_saved {
            match self.gc {
                Some(GcResult::Plane(g)) => {
                    let d = mat_vec(&m, g.pole);
                    net.great_circle(&p, d, pal.fit, 1.8);
                    let (q, down) = net.pos(d);
                    plots::marker(&p, q, 6.0, Marker::Square, pal.fit, down, pal.bg, false);
                    hits.push((q, 8, usize::MAX, usize::MAX));
                }
                Some(GcResult::Mean(f)) => {
                    let d = mat_vec(&m, f.dir);
                    net.small_circle(&p, d, f.a95, pal.fit, 1.6);
                    let (q, down) = net.pos(d);
                    plots::marker(&p, q, 6.0, Marker::Square, pal.fit, down, pal.bg, false);
                    plots::cross(&p, q, 9.0, pal.fit);
                    hits.push((q, 8, usize::MAX, usize::MAX));
                }
                None => {}
            }
        }

        // ---- the pointer basics AMS Studio has: rubber-band drag select and Alt + hover labels
        let mods = ui.input(|i| i.modifiers);
        let resp = ui
            .interact(rect, ui.scope_id().with(("net_band", rect.min.x.to_bits() ^ rect.min.y.to_bits())), Sense::drag())
            .on_hover_text(
                "Drag a rectangle to select the directions inside it (it replaces the current selection). Ctrl picks only the demagnetization directions, Alt only the saved analyses; with no modifier both count. Ctrl + scroll zooms about the pointer, plain scroll and middle-drag pan a zoomed net, Esc resets. Alt + hover labels the nearest marker.",
            );
    if resp.hovered() {
        if let Some(h) = resp.hover_pos() {
            let (zd, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta));
            if (zd - 1.0).abs() > 1e-4 {
                view.zoom_about(rect, h, zd.powf(0.7));
            } else if view.is_zoomed() && scroll != Vec2::ZERO && !(mods.ctrl || mods.command) {
                view.off += scroll;
                view.clamp(rect);
            }
        }
    }
    if resp.dragged_by(egui::PointerButton::Middle) {
        view.off += resp.drag_delta();
        view.clamp(rect);
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    if view.is_zoomed() {
        plots::text(&ui.painter_at(rect), egui::pos2(rect.left() + 8.0, rect.bottom() - 6.0), egui::Align2::LEFT_BOTTOM, format!("zoom \u{d7}{:.1}   Esc resets", view.zoom), 11.0, pal.weak);
    }
    *self.net_views.entry(zk).or_default() = view;
        if resp.drag_started() {
            self.net_press = ui.input(|i| i.pointer.press_origin()).or_else(|| resp.interact_pointer_pos());
        }
        let hover = ui.input(|i| i.pointer.hover_pos());
        if let Some(a) = self.net_press {
            if resp.dragged() {
                if let Some(b) = ui.input(|i| i.pointer.latest_pos()) {
                    plots::band_rect(&p, Rect::from_two_pos(a, b), pal.sel);
                }
            } else if resp.drag_stopped() {
                self.net_press = None;
                if let Some(b) = ui.input(|i| i.pointer.latest_pos()) {
                    let r = Rect::from_two_pos(a, b);
                    if (a - b).length() > 4.0 {
                        let picked = band_pick(&hits, r, band_mask(mods));
                        self.sel.resize(sp.records.len(), false);
                        for i in 0..sp.records.len() {
                            self.sel[i] = picked.contains(&i);
                        }
                    }
                }
            }
        }
        if mods.alt {
            if let Some(nearest) = nearest_hit(&hits, hover) {
                let text = match nearest.1 {
                    1 => format!("{}  step {}", sp.header.name, nearest.3 + 1),
                    2 => format!("{}  great circle", sp.header.name),
                    4 => format!("{}  single-step fit", sp.header.name),
                    _ => format!("{}  fit result", sp.header.name),
                };
                plots::label_box(&p, rect, nearest.0, text, &pal);
            }
        }
    }

    fn zijd_plot(&mut self, ui: &mut Ui, rect: Rect, sp: &Specimen, c: Coord, zoomable: bool) {
        let pal = self.pal();
        let (_, v, s) = self.demag_data(sp, c);
        let m = sp.header.orient.matrix(c).unwrap_or(I3);
        let line = self.pca_result().map(|f| {
            let pts: Vec<V3> = self.limit_points().iter().map(|x| mat_vec(&m, *x)).collect();
            let cen = mat_vec(&m, f.centre);
            let d = mat_vec(&m, f.dir);
            let mut lo = 0.0f64;
            let mut hi = 0.0f64;
            for q in pts.iter().chain(std::iter::once(&[0.0; 3])) {
                let t = dot(sub(*q, cen), d);
                if Anchor::from_boxes(self.include_origin, self.anchor_last) == Anchor::Free && q == &[0.0; 3] {
                    continue;
                }
                lo = lo.min(t);
                hi = hi.max(t);
            }
            (cen, d, lo, hi)
        });
        let data = plots::ZijdData { vecs: &v, selected: &s, line, unit: &sp.m_unit, geo: c != Coord::Spec };
        let p = ui.painter_at(rect);
        let map = plots::zijderveld(&p, rect, &pal, self.prefs.zijd, &data, if zoomable { self.zoom } else { None });
        if zoomable {
            let resp = ui.interact(rect, ui.scope_id().with("zijd_zoom"), Sense::click_and_drag()).on_hover_text("Drag a rectangle to zoom; Click on diagram to restore full view");
            if resp.drag_started() {
                self.zoom_drag = ui.input(|i| i.pointer.press_origin());
            }
            if let (Some(a), Some(b)) = (self.zoom_drag, resp.interact_pointer_pos()) {
                if resp.dragged() {
                    p.rect_stroke(Rect::from_two_pos(a, b), 0.0, Stroke::new(1.0, pal.fg), egui::StrokeKind::Middle);
                }
            }
            if resp.drag_stopped() {
                if let (Some(a), Some(b)) = (self.zoom_drag.take(), resp.interact_pointer_pos()) {
                    if (a - b).length() > 8.0 {
                        let (x0, y0) = map.inv(a);
                        let (x1, y1) = map.inv(b);
                        self.zoom = Some([x0.min(x1), x0.max(x1), y0.min(y1), y0.max(y1)]);
                    }
                }
            } else if resp.clicked() {
                self.zoom = None;
            }
        }
    }

    /// Steps on the x axis: their values, or their order when a step has no number.
    fn x_axis(&self, sp: &Specimen, d: &[usize]) -> (Vec<f64>, Option<Vec<String>>) {
        let vals: Vec<Option<f64>> = d.iter().map(|&i| sp.records[i].value()).collect();
        let distinct = {
            let mut v: Vec<f64> = vals.iter().flatten().copied().filter(|x| x.is_finite()).collect();
            v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            v.windows(2).all(|w| w[0] < w[1])
        };
        let all_letters = d.iter().all(|&i| sp.records[i].kind == Kind::Nrm || sp.records[i].state.parse::<f64>().is_ok());
        if vals.iter().all(|v| v.is_some()) && distinct && all_letters {
            (vals.iter().map(|v| v.unwrap()).collect(), None)
        } else {
            ((0..d.len()).map(|k| k as f64).collect(), Some(d.iter().map(|&i| state_label(sp, &sp.records[i])).collect()))
        }
    }

    fn module_plot(&self, ui: &Ui, rect: Rect, sp: &Specimen, c: Coord, show: [bool; 5], title: bool, log: [bool; 2]) -> Option<plots::Map> {
        let pal = self.pal();
        let (d, v, s) = self.demag_data(sp, c);
        if d.is_empty() {
            return None;
        }
        let (xs, names) = self.x_axis(sp, &d);
        let mmax = v.iter().map(|x| norm(*x)).fold(0.0, f64::max).max(1e-300);
        let m: Vec<(f64, f64)> = xs.iter().zip(&v).map(|(x, q)| (*x, norm(*q) / mmax)).collect();
        let comp = |k: usize| -> Vec<(f64, f64)> { xs.iter().zip(&v).map(|(x, q)| (*x, q[k] / mmax)).collect() };
        let ks: Vec<Option<f64>> = d.iter().map(|&i| sp.records[i].k).collect();
        let kmax = ks.iter().flatten().fold(0.0f64, |a, b| a.max(b.abs()));
        let kpts: Vec<(f64, f64)> = xs.iter().zip(&ks).filter_map(|(x, k)| k.map(|k| (*x, if kmax > 0.0 { k / kmax } else { 0.0 }))).collect();
        let any_comp = show[1] || show[2] || show[3];
        let mut series = vec![];
        let (cx, cy, cz) = (comp(0), comp(1), comp(2));
        if show[4] && !kpts.is_empty() {
            series.push(plots::Series { pts: &kpts, color: pal.weak, line: pal.grid, marker: Marker::Circle, filled: false, selected: None });
        }
        if show[1] {
            series.push(plots::Series { pts: &cx, color: pal.mx, line: pal.mx, marker: Marker::Square, filled: true, selected: None });
        }
        if show[2] {
            series.push(plots::Series { pts: &cy, color: pal.my, line: pal.my, marker: Marker::Triangle, filled: true, selected: None });
        }
        if show[3] {
            series.push(plots::Series { pts: &cz, color: pal.mz, line: pal.mz, marker: Marker::Circle, filled: true, selected: None });
        }
        if show[0] {
            series.push(plots::Series { pts: &m, color: pal.data, line: pal.weak, marker: Marker::Circle, filled: true, selected: Some(&s) });
        }
        let t = format!("Mmax= {} {}", arm_core::vbfmt::eng3(mmax), sp.m_unit);
        let conf = plots::XyConf {
            x_label: sp.step_unit.trim(),
            y_label: if show[4] && !kpts.is_empty() { "M/Mmax (K/Kmax)" } else { "M/Mmax" },
            title: if title { &t } else { "" },
            y_range: Some(if any_comp { (-1.0, 1.0) } else { (0.0, 1.0) }),
            x_range: None,
            x_names: names.as_deref(),
            dashed_grid: !any_comp,
            x_log: log[0],
            y_log: log[1],
        };
        let p = ui.painter_at(rect);
        Some(plots::xy_plot(&p, rect, &pal, &conf, &series))
    }

    fn susc_plot(&mut self, ui: &mut Ui, rect: Rect, sp: &Specimen, c: Coord) {
        let pal = self.pal();
        let resp = ui.interact(rect, ui.scope_id().with("susc"), Sense::click());
        if self.show_table {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(6.0)));
            child.label(RichText::new("Double-click here to display Susceptibility plot").small().weak());
            egui::ScrollArea::both().id_salt("demag_table").show(&mut child, |ui| {
                egui::Grid::new("dtab").striped(true).num_columns(7).show(ui, |ui| {
                    for h in ["#", "State", &format!("M[{}]", sp.m_unit), "Dec", "Inc", "Prec", &format!("K[{}]", sp.k_unit)] {
                        ui.label(RichText::new(h).strong());
                    }
                    ui.end_row();
                    for (i, r) in sp.records.iter().enumerate() {
                        let (d, inc) = fmt_di(sp.dir_in(i, c));
                        ui.label(format!("{}", i + 1));
                        ui.label(state_label(sp, r));
                        ui.label(arm_core::vbfmt::vb_single(r.m));
                        ui.label(d);
                        ui.label(inc);
                        ui.label(format!("{:.1}", r.prec));
                        ui.label(r.k.map(|k| format!("{k:.1}")).unwrap_or_default());
                        ui.end_row();
                    }
                });
            });
        } else {
            let d = sp.demag_indices();
            let (xs, names) = self.x_axis(sp, &d);
            let pts: Vec<(f64, f64)> = xs.iter().zip(&d).filter_map(|(x, &i)| sp.records[i].k.map(|k| (*x, k))).collect();
            let p = ui.painter_at(rect);
            if pts.is_empty() {
                plots::text(&p, rect.center(), Align2::CENTER_CENTER, "No susceptibility data available", 13.0, pal.weak);
                plots::text(&p, rect.center() + Vec2::new(0.0, 18.0), Align2::CENTER_CENTER, "Double click here to display demagnetization values", 11.0, pal.weak);
            } else {
                let kmax = pts.iter().map(|q| q.1).fold(f64::NEG_INFINITY, f64::max);
                let sel: Vec<bool> = d.iter().filter(|&&i| sp.records[i].k.is_some()).map(|&i| self.sel.get(i).copied().unwrap_or(false)).collect();
                let lab = format!("k [{}]", sp.k_unit);
                let conf = plots::XyConf { x_label: sp.step_unit.trim(), y_label: &lab, title: "", y_range: Some((0.0, kmax * 1.05)), x_range: None, x_names: names.as_deref(), dashed_grid: false, x_log: false, y_log: false };
                plots::xy_plot(&p, rect, &pal, &conf, &[plots::Series { pts: &pts, color: pal.data, line: pal.weak, marker: Marker::Circle, filled: true, selected: Some(&sel) }]);
            }
        }
        if resp.double_clicked() {
            self.show_table = !self.show_table;
        }
    }

    fn overview(&mut self, ui: &mut Ui, rect: Rect) {
        let Some(sp) = self.cur_spec().cloned() else { return };
        let c = self.eff_coord(&sp);
        let g = 4.0;
        let w = (rect.width() - g) / 2.0;
        let h = (rect.height() - g) / 2.0;
        let r00 = Rect::from_min_size(rect.min, Vec2::new(w, h));
        let r01 = Rect::from_min_size(rect.min + Vec2::new(w + g, 0.0), Vec2::new(w, h));
        let r10 = Rect::from_min_size(rect.min + Vec2::new(0.0, h + g), Vec2::new(w, h));
        let r11 = Rect::from_min_size(rect.min + Vec2::new(w + g, h + g), Vec2::new(w, h));
        let i00 = self.card(ui, PlotTag::Stereo, r00);
        let i01 = self.card(ui, PlotTag::Zijd, r01);
        let i10 = self.card(ui, PlotTag::Decay, r10);
        let i11 = self.card(ui, PlotTag::Susc, r11);
        self.net_plot(ui, i00, &sp, c, true, false, 1);
        self.zijd_plot(ui, i01, &sp, c, false);
        let show = self.preview_module_show(true);
        self.module_plot(ui, i10, &sp, c, show, true, [false, self.decay_log_y]);
        // The M / MXYZ switch and log y tick sit in the decay card header on Set plots > Overview.
        let head = Rect::from_min_max(Pos2::new(r10.left() + 120.0, r10.top()), Pos2::new(r10.right() - 28.0, r10.top() + 24.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(head).scope_id(ui.scope_id().with("decay_card_head")));
        child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.radio_value(&mut self.preview_mxyz, true, "MXYZ");
            ui.radio_value(&mut self.preview_mxyz, false, "M");
            ui.checkbox(&mut self.decay_log_y, "log y").on_hover_text("Show the M/Mmax axis in decades; values of 0 and less are not drawn");
        });
        self.susc_plot(ui, i11, &sp, c);
    }

    fn module_tab(&mut self, ui: &mut Ui, rect: Rect) {
        let Some(sp) = self.cur_spec().cloned() else { return };
        let c = self.eff_coord(&sp);
        let params_h = 136.0;
        let bar_h = 24.0;
        let plot = Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.bottom() - params_h - bar_h - 8.0));
        let outer = plot;
        let inner = self.card(ui, PlotTag::ModuleTab, outer);
        let map = self.module_plot(ui, inner, &sp, c, self.module_show, false, [self.module_log_x, self.module_log_y]);
        let pal = self.pal();
        // the series and axis choices sit in the header of the card, above what they change
        let head = Rect::from_min_max(outer.min, Pos2::new(outer.right(), outer.min.y + 24.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(head.shrink2(Vec2::new(34.0, 3.0))).scope_id(ui.scope_id().with("module_tab_head")));
        child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.checkbox(&mut self.module_log_y, "log y").on_hover_text("Show the M axis in decades; values of 0 and less are not drawn");
            ui.checkbox(&mut self.module_log_x, "log x").on_hover_text("Show the step axis in decades when the steps have numbers");
            for (k, (l, col)) in [("M", pal.data), ("Mx", pal.mx), ("My", pal.my), ("Mz", pal.mz), ("K", pal.weak)].iter().enumerate() {
                ui.checkbox(&mut self.module_show[k], RichText::new(*l).color(*col));
            }
        });
        // cursor read-out
        let (d, v, _) = self.demag_data(&sp, c);
        let resp = ui.interact(plot, ui.scope_id().with("module_cursor"), Sense::click()).on_hover_text("Move mouse over to read absolute values, hit the left mouse button to enlarge cursor cross hair");
        if resp.clicked() {
            self.big_cross = !self.big_cross;
        }
        let bar = Rect::from_min_size(Pos2::new(rect.left(), plot.bottom() + 4.0), Vec2::new(rect.width(), bar_h));
        ui.painter().rect_filled(bar, 3.0, Color32::from_rgb(0x0b, 0x0d, 0x10));
        let mo = v.first().map(|x| norm(*x)).unwrap_or(0.0);
        let mmax = v.iter().map(|x| norm(*x)).fold(0.0, f64::max);
        let ko = d.first().and_then(|&i| sp.records[i].k);
        let kmax = d.iter().filter_map(|&i| sp.records[i].k).fold(0.0f64, f64::max);
        if let (Some(m), Some(pos)) = (map, resp.hover_pos()) {
            let (x, y) = m.inv(pos);
            let st = Stroke::new(1.0, pal.weak);
            if self.big_cross {
                ui.painter().line_segment([Pos2::new(m.rect.left(), pos.y), Pos2::new(m.rect.right(), pos.y)], st);
                ui.painter().line_segment([Pos2::new(pos.x, m.rect.top()), Pos2::new(pos.x, m.rect.bottom())], st);
            } else {
                plots::cross(ui.painter(), pos, 8.0, pal.weak);
            }
            let green = Color32::from_rgb(0x4c, 0xe0, 0x6a);
            let ks = if kmax > 0.0 { format!("K= {:.1} {}    K/Ko= {}", y * kmax, sp.k_unit, ko.map(|k| format!("{:.3}", y * kmax / k)).unwrap_or("N/A".into())) } else { String::new() };
            let s = format!("{:.1} {}      M= {} {}      M/Mo= {:.3}      {ks}", x, sp.step_unit, arm_core::vbfmt::sci2(y * mmax), sp.m_unit, if mo > 0.0 { y * mmax / mo } else { 0.0 });
            plots::text(ui.painter(), bar.left_center() + Vec2::new(10.0, 0.0), Align2::LEFT_CENTER, s, 13.0, green);
        }
        // demagnetization parameters
        let steps: Vec<(f64, f64, f64, Option<f64>)> = d.iter().zip(&v).map(|(&i, q)| (sp.records[i].value().unwrap_or(f64::NAN), norm(*q), q[0], sp.records[i].k)).collect();
        let last = d.last().map(|&i| sp.records[i].state.clone()).unwrap_or_default();
        let fr = Rect::from_min_max(Pos2::new(rect.left(), bar.bottom() + 4.0), rect.max);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(fr));
        egui::Frame::group(child.style()).show(&mut child, |ui| {
            ui.set_min_size(fr.size() - Vec2::splat(14.0));
            ui.label(RichText::new("Demagnetization parameters").strong());
            let Some(dp) = stats::demag_params(&steps, &last) else { return };
            let u = &sp.m_unit;
            let su = sp.step_unit.trim();
            let e = arm_core::vbfmt::eng3;
            let na = |x: Option<f64>| x.filter(|v| v.is_finite()).map(|v| format!("{v:.1} {su}")).unwrap_or("N/A".into());
            let kk = |x: Option<f64>| x.map(|v| format!("{v:.0} {}", sp.k_unit)).unwrap_or("N/A".into());
            egui::Grid::new("dparams").num_columns(4).spacing([40.0, 3.0]).show(ui, |ui| {
                ui.label(format!("Mo= {} {u}", e(dp.mo)));
                ui.label("");
                ui.label("");
                ui.label("");
                ui.end_row();
                let red = dp.mmax / dp.mo > 1.0;
                ui.label(format!("Mmax= {} {u}", e(dp.mmax)));
                ui.label(RichText::new(format!("Mmax/Mo= {:.3}", dp.mmax / dp.mo)).color(if red { pal.sel } else { ui.visuals().text_color() }));
                ui.label(format!("M(50%)= {}", na(dp.m50)));
                ui.label(format!("Ko= {}", kk(dp.ko)));
                ui.end_row();
                ui.label(format!("Mmin= {} {u}", e(dp.mmin)));
                ui.label(format!("Mmin/Mo= {:.3}", dp.mmin / dp.mo));
                ui.label(format!("M(10%)= {}", na(dp.m10)));
                ui.label(format!("Kmax= {}", kk(dp.kmax)));
                ui.end_row();
                ui.label(format!("M{}= {} {u}", dp.last_state, e(dp.mx)));
                ui.label(format!("M{}/Mo= {:.3}", dp.last_state, dp.mx / dp.mo));
                ui.label(format!("Mx(0%)= {}", na(dp.mx0)));
                ui.label(match (dp.ko, dp.kmax) {
                    (Some(a), Some(b)) if a != 0.0 => format!("Kmax/Ko= {:.3}", b / a),
                    _ => "Kmax/Ko= N/A".into(),
                });
                ui.end_row();
            });
        });
    }

    fn xyz_tab(&mut self, ui: &mut Ui, rect: Rect) {
        let Some(sp) = self.cur_spec().cloned() else { return };
        let c = self.eff_coord(&sp);
        let geo = c != Coord::Spec;
        let (_, v, s) = self.demag_data(&sp, c);
        let g = 4.0;
        let w = (rect.width() - g) / 2.0;
        let h = (rect.height() - g - 26.0) / 2.0;
        let r00 = Rect::from_min_size(rect.min, Vec2::new(w, h));
        let r01 = Rect::from_min_size(rect.min + Vec2::new(w + g, 0.0), Vec2::new(w, h));
        let r10 = Rect::from_min_size(rect.min + Vec2::new(0.0, h + g), Vec2::new(w, h));
        let r11 = Rect::from_min_size(rect.min + Vec2::new(w + g, h + g), Vec2::new(w, h));
        let pal = self.pal();
        let a = self.xyz_angle;
        let right = from_di(a - 90.0, 0.0);
        let unit = sp.m_unit.clone();
        let l = |g1: &'static str, s1: &'static str| if geo { g1 } else { s1 };
        let views: [(Rect, &str, Vec<(f64, f64)>, [String; 4], Color32); 4] = [
            (r00, "FRONT VIEW", v.iter().map(|q| (q[1], -q[2])).collect(), [l("E", "+Y").into(), l("W", "-Y").into(), l("Up", "-Z").into(), l("Down", "+Z").into()], pal.vert),
            (r01, "SIDE VIEW", v.iter().map(|q| (-q[0], -q[2])).collect(), [l("S", "-X").into(), l("N", "+X").into(), l("Up", "-Z").into(), l("Down", "+Z").into()], pal.vert),
            (r10, "TOP VIEW", v.iter().map(|q| (q[1], q[0])).collect(), [l("E", "+Y").into(), l("W", "-Y").into(), l("N", "+X").into(), l("S", "-X").into()], pal.horiz),
            (
                r11,
                "",
                v.iter().map(|q| (dot(*q, right), -q[2])).collect(),
                [format!("{:.0}", wrap360(a - 90.0)), format!("{:.0}", wrap360(a + 90.0)), "Up".into(), "Down".into()],
                pal.vert,
            ),
        ];
        for (r, title, pts, labels, col) in views.iter() {
            plots::card_painter(ui.painter(), *r, &pal);
            let p = ui.painter_at(*r);
            proj_plot(&p, *r, &pal, pts, &s, labels, *col, &unit);
            if !title.is_empty() {
                plots::text_bold(&p, Pos2::new(r.center().x, r.top() + 4.0), Align2::CENTER_TOP, *title, 12.0, pal.fg);
            } else {
                plots::text_bold(&p, Pos2::new(r.center().x, r.top() + 4.0), Align2::CENTER_TOP, format!("{a:.0}"), 13.0, pal.fg);
            }
        }
        // the direction-of-view arrow in the top view
        {
            let p = ui.painter_at(r10);
            let c0 = Pos2::new(r10.left() + 50.0, r10.bottom() - 60.0);
            let dv = from_di(a, 0.0);
            let tip = c0 + Vec2::new(dv[1] as f32, -dv[0] as f32) * 28.0;
            let tail = c0 - Vec2::new(dv[1] as f32, -dv[0] as f32) * 28.0;
            p.arrow(tail, tip - tail, Stroke::new(4.0, Color32::from_rgb(0xf0, 0xd0, 0x20)));
        }
        let sl = Rect::from_min_size(Pos2::new(r11.left(), r11.bottom() + 4.0), Vec2::new(w, 22.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(sl));
        child.horizontal(|ui| {
            ui.label("Direction of view");
            ui.spacing_mut().slider_width = (w - 160.0).max(80.0);
            ui.add(egui::Slider::new(&mut self.xyz_angle, 0.0..=359.0).step_by(1.0).suffix("°"));
        });
    }

    fn limits_panel(&mut self, ui: &mut Ui, gc: bool) {
        let Some(sp) = self.cur_spec().cloned() else { return };
        let d = sp.demag_indices();
        ui.label(RichText::new("Limits").strong());
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 8.0) / 2.0;
            let r1 = ui.add(egui::TextEdit::singleline(&mut self.lim_text.0).desired_width(w));
            let r2 = ui.add(egui::TextEdit::singleline(&mut self.lim_text.1).desired_width(w));
            if r1.lost_focus() || r2.lost_focus() {
                let find = |t: &str| d.iter().copied().find(|&i| sp.records[i].state.eq_ignore_ascii_case(t.trim()) || state_label(&sp, &sp.records[i]).eq_ignore_ascii_case(t.trim()));
                let (a, b) = (find(&self.lim_text.0), find(&self.lim_text.1));
                if a.is_some() || b.is_some() {
                    self.set_limits(a, b);
                }
            }
        });
        let h = (ui.available_height() - if gc { 210.0 } else { 210.0 }).max(80.0);
        let mut pick: Option<(bool, usize)> = None;
        ui.horizontal_top(|ui| {
            let w = (ui.available_width() - 8.0) / 2.0;
            for (k, cur) in [(false, self.lim.0), (true, self.lim.1)] {
                ui.vertical(|ui| {
                    ui.set_width(w);
                    egui::ScrollArea::vertical().id_salt(("lim", k)).max_height(h).auto_shrink([false, false]).show(ui, |ui| {
                        for &i in &d {
                            if ui.add(egui::Button::selectable(cur == Some(i), RichText::new(if sp.records[i].kind == Kind::Nrm { "NRM" } else { sp.records[i].state.as_str() }).monospace()).min_size(Vec2::new(ui.available_width(), 0.0))).clicked() {
                                pick = Some((k, i));
                            }
                        }
                    });
                });
            }
        });
        if let Some((second, i)) = pick {
            if second {
                self.set_limits(self.lim.0.or(Some(i)), Some(i));
            } else {
                self.set_limits(Some(i), self.lim.1.or(Some(i)));
            }
        }
    }

    fn pca_tab(&mut self, ui: &mut Ui, rect: Rect) {
        let Some(sp) = self.cur_spec().cloned() else { return };
        let c = self.eff_coord(&sp);
        let side = 200.0;
        let res_h = 46.0;
        let plot = Rect::from_min_max(rect.min, Pos2::new(rect.right() - side - 6.0, rect.bottom() - res_h - 4.0));
        self.zijd_plot(ui, plot, &sp, c, true);
        let resr = Rect::from_min_max(Pos2::new(rect.left(), plot.bottom() + 4.0), Pos2::new(plot.right(), rect.bottom()));
        let res = self.pca_result();
        let m = sp.header.orient.matrix(c).unwrap_or(I3);
        let (l1, l2) = self.limit_names();
        let su = sp.step_unit.clone();
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(resr));
        egui::Frame::group(child.style()).show(&mut child, |ui| {
            ui.set_min_width(resr.width() - 14.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Principal component").strong());
                if let Some(f) = res {
                    let (d, i) = to_di(mat_vec(&m, f.dir));
                    ui.label(format!("   Dec: {d:.1}°    Inc: {i:.1}°    MAD: {:.1}°    Limit1: {l1}{su}    Limit2: {l2}{su}  {}", f.mad, Anchor::from_boxes(self.include_origin, self.anchor_last).label()));
                }
            });
        });
        let sr = Rect::from_min_max(Pos2::new(plot.right() + 6.0, rect.top()), rect.max);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(sr));
        self.limits_panel(&mut child, false);
        let ui = &mut child;
        let o = ui.checkbox(&mut self.include_origin, "Include ORIGIN").changed();
        let a = ui.checkbox(&mut self.anchor_last, "Anchor to last point").changed();
        if o || a {
            self.pca = None;
        }
        let label = if self.pca.is_some() { "Reverse" } else { "Calculate" };
        if ui.add_sized([ui.available_width(), 28.0], egui::Button::new(label)).clicked() {
            self.calculate_pca();
        }
        ui.add_space(6.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(RichText::new("Name and note").strong());
            egui::Grid::new("pca_name").num_columns(2).show(ui, |ui| {
                ui.label("Name");
                ui.add(egui::TextEdit::singleline(&mut self.pca_name).desired_width(120.0));
                ui.end_row();
                ui.label("Note");
                ui.add(egui::TextEdit::singleline(&mut self.pca_note).desired_width(120.0));
                ui.end_row();
            });
        });
        let can = self.pca.is_some() && self.mode == Mode::Browser;
        if ui.add_enabled(can, egui::Button::new("Append to file").min_size(Vec2::new(ui.available_width(), 28.0))).on_hover_text("Adds the component as a new record to the specimen file").clicked() {
            self.append_pca();
        }
    }

    fn gc_tab(&mut self, ui: &mut Ui, rect: Rect) {
        let Some(sp) = self.cur_spec().cloned() else { return };
        let c = self.eff_coord(&sp);
        let side = 200.0;
        let res_h = 46.0;
        let plot = Rect::from_min_max(rect.min, Pos2::new(rect.right() - side - 6.0, rect.bottom() - res_h - 4.0));
        self.net_plot(ui, plot, &sp, c, false, true, 2);
        let resr = Rect::from_min_max(Pos2::new(rect.left(), plot.bottom() + 4.0), Pos2::new(plot.right(), rect.bottom()));
        let m = sp.header.orient.matrix(c).unwrap_or(I3);
        let (l1, l2) = self.limit_names();
        let gcr = self.gc;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(resr));
        egui::Frame::group(child.style()).show(&mut child, |ui| {
            ui.set_min_width(resr.width() - 14.0);
            ui.horizontal(|ui| match gcr {
                Some(GcResult::Plane(g)) => {
                    let (d, i) = to_di(mat_vec(&m, g.pole));
                    ui.label(RichText::new("Pole to great circle").strong());
                    ui.label(format!("   Dec: {d:.1}°    Inc: {i:.1}°    MAD: {:.1}°    Limit1: {l1}    Limit2: {l2}", g.mad));
                }
                Some(GcResult::Mean(f)) => {
                    let (d, i) = to_di(mat_vec(&m, f.dir));
                    ui.label(RichText::new("Fisher mean").strong());
                    ui.label(format!("   Dec: {d:.1}°    Inc: {i:.1}°    a95: {:.1}°    k: {:.1}    N: {}    Limit1: {l1}    Limit2: {l2}", f.a95, f.k, f.n));
                }
                None => {
                    ui.label(RichText::new("Pole to great circle").strong());
                }
            });
        });
        let sr = Rect::from_min_max(Pos2::new(plot.right() + 6.0, rect.top()), rect.max);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(sr));
        self.limits_panel(&mut child, true);
        let ui = &mut child;
        ui.horizontal(|ui| {
            if ui.checkbox(&mut self.gc_normalized, "Normalized").changed() {
                self.gc = None;
            }
            info_icon(ui, "Without this box every point weighs as much as its intensity (Remasoft's default); with it all points weigh the same.");
        });
        if ui.checkbox(&mut self.gc_fisher, "Fisher mean").changed() {
            self.gc = None;
        }
        if ui.add_sized([ui.available_width(), 28.0], egui::Button::new("Calculate")).clicked() {
            self.calculate_gc();
        }
        ui.add_space(6.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(RichText::new("Name and note").strong());
            egui::Grid::new("gc_name").num_columns(2).show(ui, |ui| {
                ui.label("Name");
                ui.add(egui::TextEdit::singleline(&mut self.gc_name).desired_width(120.0));
                ui.end_row();
                ui.label("Note");
                ui.add(egui::TextEdit::singleline(&mut self.gc_note).desired_width(120.0));
                ui.end_row();
            });
        });
        let can = self.gc.is_some() && self.mode == Mode::Browser;
        if ui.add_enabled(can, egui::Button::new("Append to file").min_size(Vec2::new(ui.available_width(), 28.0))).clicked() {
            self.append_gc();
        }
    }

    // ------------------------------------------------------------ imports into specimens

    pub fn pick_ged(&mut self) -> Vec<arm_core::ged::GedFile> {
        let mut dlg = crate::fdialog::FileDialog::new().set_title("Import geological data").add_filter("GED files (*.ged)", &["ged", "GED"]);
        if let Some(d) = self.prefs.open_dir.clone() {
            dlg = dlg.set_directory(d);
        }
        let Some(files) = dlg.pick_files() else { return vec![] };
        let mut out = vec![];
        for f in files {
            match std::fs::read(&f).map(|b| arm_core::rs3::decode_text(&b)).map_err(|e| e.to_string()).and_then(|t| arm_core::ged::GedFile::parse(&t)) {
                Ok(g) => out.push(g),
                Err(e) => self.err(format!("{}: {e}", f.display())),
            }
        }
        out
    }

    /// Preview: geological data for every virtual specimen whose name starts with a GED name.
    pub fn import_ged_all(&mut self) {
        let geds = self.pick_ged();
        if geds.is_empty() {
            return;
        }
        let mut n = 0;
        for sp in &mut self.pv_specs {
            if geds.iter().any(|g| arm_core::io_extra::apply_ged(sp, g)) {
                n += 1;
            }
        }
        self.note(format!("Geological data imported for {n} of {} specimens (n={n}).", self.pv_specs.len()));
    }

    pub fn import_ged_current(&mut self) {
        let geds = self.pick_ged();
        if geds.is_empty() {
            return;
        }
        let ok = match self.cur_spec_mut() {
            Some(sp) => geds.iter().any(|g| arm_core::io_extra::apply_ged(sp, g)),
            None => false,
        };
        if ok {
            self.edit_dirty = true;
            self.tools.edit_cache = None;
        } else {
            self.info = Some("No specimen name in the geological file(s) matches the beginning of this specimen's name.".into());
        }
    }

    pub fn import_susceptibility(&mut self, all: bool) {
        let mut dlg = crate::fdialog::FileDialog::new().set_title("Import susceptibility (text table: specimen, state, k)").add_filter("Text tables", &["txt", "csv", "dat", "su3", "su1", "klf", "kmi"]).add_filter("All files", &["*"]);
        if let Some(d) = self.prefs.open_dir.clone() {
            dlg = dlg.set_directory(d);
        }
        let Some(files) = dlg.pick_files() else { return };
        let mut text = String::new();
        for f in files {
            if let Ok(b) = std::fs::read(&f) {
                text += &arm_core::rs3::decode_text(&b);
                text.push('\n');
            }
        }
        let mut n = 0;
        if all {
            for sp in &mut self.pv_specs {
                n += arm_core::io_extra::apply_susceptibility(sp, &text);
            }
        } else if let Some(sp) = self.cur_spec_mut() {
            n = arm_core::io_extra::apply_susceptibility(sp, &text);
            self.edit_dirty = n > 0;
            self.tools.edit_cache = None;
        }
        self.info = Some(format!("Susceptibility values imported: n={n} (a full match of specimen name and state is required)."));
    }

    /// Top right of the menu bar: the state of the update check; a click checks again or opens the install window.
    fn update_indicator(&mut self, ui: &mut Ui) {
        use crate::update::{self, State};
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let green = Color32::from_rgb(54, 160, 90);
            let amber = Color32::from_rgb(214, 150, 40);
            match self.up.state.clone() {
                State::Idle => {
                    if ui.add(egui::Button::new(RichText::new(format!("v{}  \u{2022}  check for updates", update::CURRENT)).small().weak()).frame(false)).on_hover_text("Ask github.com whether a newer version exists").clicked() {
                        self.up.check(ui.ctx(), true);
                    }
                }
                State::Checking => {
                    ui.label(RichText::new(format!("v{}  \u{2022}  checking for updates ...", update::CURRENT)).small().weak());
                }
                State::UpToDate => {
                    if ui.add(egui::Button::new(RichText::new(format!("v{}  \u{2022}  up to date", update::CURRENT)).small().weak()).frame(false)).on_hover_text("You have the newest version. Click to check again.").clicked() {
                        self.up.check(ui.ctx(), true);
                    }
                }
                State::Available(r) => {
                    let b = egui::Button::new(RichText::new(format!("\u{2191} Update available: v{}", r.version)).strong().color(Color32::WHITE)).fill(Color32::from_rgb(47, 111, 222));
                    if ui.add(b).on_hover_text(format!("You have v{}. Click to install v{}.", update::CURRENT, r.version)).clicked() {
                        self.up.window = true;
                    }
                }
                State::Downloading => {
                    let (d, t) = (self.up.done.load(std::sync::atomic::Ordering::Relaxed), self.up.total.load(std::sync::atomic::Ordering::Relaxed));
                    let pct = if t > 0 { format!(" {}%", (d * 100 / t).min(100)) } else { String::new() };
                    ui.label(RichText::new(format!("Downloading the update ...{pct}")).small().color(amber));
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                }
                State::Ready(v) => {
                    if ui.add(egui::Button::new(RichText::new(format!("v{v} installed  \u{2022}  restart")).strong().color(Color32::WHITE)).fill(green)).on_hover_text("The new version is in place. Click to restart into it.").clicked() {
                        self.up.window = true;
                    }
                }
                State::Offline(e) => {
                    if ui.add(egui::Button::new(RichText::new(format!("v{}  \u{2022}  update check offline", update::CURRENT)).small().weak()).frame(false)).on_hover_text(format!("{e}\nClick to try again.")).clicked() {
                        self.up.check(ui.ctx(), true);
                    }
                }
                State::Failed(e) => {
                    if ui.add(egui::Button::new(RichText::new("Update failed").small().color(amber)).frame(false)).on_hover_text(format!("{e}\nClick for details.")).clicked() {
                        self.up.window = true;
                    }
                }
            }
        });
    }

    /// The window behind the update button: what is new, the question above its buttons, progress, restart.
    fn update_window(&mut self, ctx: &egui::Context) {
        use crate::update::{self, State};
        if !self.up.window {
            return;
        }
        let state = self.up.state.clone();
        let (mut install, mut later, mut restart, mut retry) = (false, false, false, false);
        let mut open = true;
        egui::Window::new("Update ARM Studio").open(&mut open).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
            ui.set_max_width(600.0);
            match &state {
                State::Available(r) => {
                    ui.label(RichText::new(format!("Version {} is available (you have {}).", r.version, update::CURRENT)).strong());
                    if !r.notes.is_empty() {
                        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| ui.label(RichText::new(&r.notes).small()));
                    }
                    ui.label(RichText::new(format!("Download {} from github.com, check it, replace this program with it and restart. Your data and settings are not touched.", update::mb(r.size))).weak());
                    ui.label("Install it now?");
                    ui.horizontal(|ui| {
                        install = ui.add(egui::Button::new(RichText::new("Install").strong().color(Color32::WHITE)).fill(Color32::from_rgb(47, 111, 222))).clicked();
                        later = ui.button("Later").clicked();
                        if !r.page.is_empty() {
                            ui.hyperlink_to("Release page", &r.page);
                        }
                    });
                }
                State::Downloading => {
                    let (d, t) = (self.up.done.load(std::sync::atomic::Ordering::Relaxed), self.up.total.load(std::sync::atomic::Ordering::Relaxed));
                    ui.label(RichText::new("Downloading the update ...").strong());
                    ui.add(egui::ProgressBar::new(if t > 0 { (d as f32 / t as f32).min(1.0) } else { 0.0 }).show_percentage());
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
                State::Ready(v) => {
                    ui.label(RichText::new(format!("Version {v} is installed.")).strong());
                    if self.edit_dirty {
                        ui.label(RichText::new("The open specimen has edits that are not saved (Edit data > Save).").color(Color32::from_rgb(214, 150, 40)));
                    }
                    ui.label("Restart ARM Studio now to use it?");
                    ui.horizontal(|ui| {
                        restart = ui.add(egui::Button::new(RichText::new("Restart now").strong().color(Color32::WHITE)).fill(Color32::from_rgb(54, 160, 90))).clicked();
                        later = ui.button("Later").clicked();
                    });
                }
                State::Failed(e) => {
                    ui.label(RichText::new("The update was not installed.").strong().color(Color32::from_rgb(214, 90, 90)));
                    ui.label(e);
                    ui.label(RichText::new("This program is unchanged and works as before.").weak());
                    ui.label("Try again?");
                    ui.horizontal(|ui| {
                        retry = ui.button("Try again").clicked();
                        later = ui.button("Close").clicked();
                        ui.hyperlink_to("Download by hand", format!("https://github.com/{}/releases/latest", update::REPO));
                    });
                }
                _ => later = true,
            }
        });
        if !open || (ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !matches!(state, State::Downloading)) {
            later = true;
        }
        if install {
            if let State::Available(r) = state {
                self.up.install(ctx, r);
            }
        } else if retry {
            self.up.check(ctx, true);
            self.up.window = false;
        } else if restart {
            self.up.restart_on_exit = true;
            self.up.window = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if later && !matches!(state, State::Downloading) {
            self.up.window = false;
        }
    }
}

fn trim_num(a: f64) -> String {
    if (a - a.round()).abs() < 1e-9 {
        format!("{}", a.round() as i64)
    } else {
        format!("{a:.1}")
    }
}

/// One orthogonal projection with axes through the origin (XYZ plots).
pub fn proj_plot(p: &egui::Painter, rect: Rect, pal: &Pal, pts: &[(f64, f64)], sel: &[bool], labels: &[String; 4], col: Color32, unit: &str) {
    let inner = rect.shrink2(Vec2::new(34.0, 30.0));
    let mut ext = 0.0f64;
    for (a, b) in pts {
        ext = ext.max(a.abs()).max(b.abs());
    }
    if ext <= 0.0 {
        ext = 1.0;
    }
    let s = ext * 1.08;
    let half = inner.width().min(inner.height()) / 2.0;
    let c = inner.center();
    let k = half as f64 / s;
    let q = |x: f64, y: f64| Pos2::new(c.x + (x * k) as f32, c.y - (y * k) as f32);
    let axis = Stroke::new(1.0, pal.weak);
    p.line_segment([Pos2::new(c.x - half, c.y), Pos2::new(c.x + half, c.y)], axis);
    p.line_segment([Pos2::new(c.x, c.y - half), Pos2::new(c.x, c.y + half)], axis);
    let step = plots::nice_step(2.0 * s, 10);
    let mut t = step;
    while t < s {
        for sg in [-1.0, 1.0] {
            let a = q(sg * t, 0.0);
            p.line_segment([Pos2::new(a.x, a.y - 3.0), Pos2::new(a.x, a.y + 3.0)], axis);
            let b = q(0.0, sg * t);
            p.line_segment([Pos2::new(b.x - 3.0, b.y), Pos2::new(b.x + 3.0, b.y)], axis);
        }
        t += step;
    }
    plots::text(p, Pos2::new(c.x + half + 3.0, c.y), Align2::LEFT_CENTER, &labels[0], 12.0, col);
    plots::text(p, Pos2::new(c.x - half - 3.0, c.y), Align2::RIGHT_CENTER, &labels[1], 12.0, col);
    plots::text(p, Pos2::new(c.x, c.y - half - 2.0), Align2::CENTER_BOTTOM, &labels[2], 12.0, col);
    plots::text(p, Pos2::new(c.x, c.y + half + 2.0), Align2::CENTER_TOP, &labels[3], 12.0, col);
    let ps: Vec<Pos2> = pts.iter().map(|&(x, y)| q(x, y)).collect();
    p.add(egui::Shape::line(ps.clone(), Stroke::new(1.0, col.gamma_multiply(0.7))));
    for (i, z) in ps.iter().enumerate() {
        let ssel = sel.get(i).copied().unwrap_or(false);
        let sc = if ssel { Color32::from_rgb(255, 140, 0) } else { col };
        plots::marker(p, *z, 3.3, Marker::Circle, col, true, pal.bg, ssel);
        if i == 0 {
            plots::cross(p, *z, 8.0, sc);
        }
    }
    plots::text_bold(p, Pos2::new(rect.right() - 8.0, rect.bottom() - 10.0), Align2::RIGHT_CENTER, format!("Unit= {} {unit}", arm_core::vbfmt::sci2(step)), 11.0, pal.fg);
}

/// Find a single `*_ARM_rockmag_dependancy.json` under `root` (depth <= 3), skipping hidden/backup/raw folders.
fn find_arm_project_json(root: &Path) -> Option<PathBuf> {
    fn walk(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
        if depth > 3 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for entry in rd.flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if name.starts_with('.') {
                continue;
            }
            if p.is_dir() {
                if name.contains("backup") || name.ends_with("_raw") || name == "target" || name == "__pycache__" {
                    continue;
                }
                walk(&p, depth + 1, found);
            } else if p.is_file() && arm_curve_ui::project_filename(&p) {
                found.push(p);
            }
        }
    }
    let mut found = Vec::new();
    walk(root, 0, &mut found);
    (found.len() == 1).then(|| found.pop().unwrap())
}

/// Read `(prefix, linked_files, nrm_dir)` from an Acquisition project JSON without pulling in `arm-curve-core`.
fn read_arm_project_links(path: &Path) -> Option<(Option<String>, Vec<(String, String, PathBuf)>, Option<PathBuf>)> {
    let bytes = std::fs::read(path).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let root = path.parent()?;
    let prefix = v.get("prefix").and_then(|x| x.as_str()).map(|s| s.to_ascii_uppercase());
    let mut out = Vec::new();
    if let Some(links) = v.get("links").and_then(|x| x.as_array()) {
        for l in links {
            let Some(id) = l.get("id").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) else { continue };
            let Some(rel) = l.get("path").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) else { continue };
            let tag = match l.get("phase").and_then(|x| x.as_str()) {
                Some("Dc") => "DC aq",
                Some("Ac") => "AC aq",
                Some("Demag") => "AC demag",
                Some("Skip") => continue,
                _ => "ARM",
            };
            let rel_p = Path::new(rel);
            let abs = if rel_p.is_absolute() { rel_p.to_path_buf() } else { root.join(rel_p) };
            if abs.is_file() {
                out.push((id.to_ascii_uppercase(), tag.to_string(), abs));
            }
        }
    }
    let nrm_dir = v
        .get("nrm")
        .and_then(|n| n.get("folder"))
        .and_then(|f| f.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| root.join(s))
        .filter(|d| d.is_dir())
        .or_else(|| {
            let parent = root.parent().unwrap_or(root);
            [
                root.join("NRM"),
                root.join("core_samples_NRM"),
                parent.join("core_samples_NRM"),
                parent.join("NRM"),
            ]
            .into_iter()
            .find(|d| d.is_dir())
        });
    if let (Some(runs), Some(dir)) = (v.get("nrm").and_then(|n| n.get("runs")).and_then(|r| r.as_array()), nrm_dir.as_ref()) {
        for r in runs {
            let Some(id) = r.get("id").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) else { continue };
            let Some(file) = r.get("file").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) else { continue };
            let abs = dir.join(file);
            if abs.is_file() {
                out.push((id.to_ascii_uppercase(), "NRM".to_string(), abs));
            }
        }
    }
    Some((prefix, out, nrm_dir))
}

impl eframe::App for App {
    fn on_exit(&mut self) {
        if self.up.restart_on_exit {
            crate::update::spawn_new();
        }
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        if self.wgpu_rs.is_none() {
            self.wgpu_rs = frame.wgpu_render_state().cloned();
        }
        self.frame_guarded(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arm_core::aniso::RemTensor;
    use arm_core::dir::I3;

    #[test]
    fn step_specimen_works_in_aniso_preview_and_browser() {
        let mut app = App::create(Prefs::default());
        app.mode = Mode::Aniso;
        for n in ["A", "B", "C"] {
            app.aniso.tensors.push(RemTensor {
                name: n.into(),
                tensor: I3,
                k: [1.0, 1.0, 1.0],
                vecs: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                mean: 1.0,
                measurements: vec![],
                misfit: 0.0,
                n_positions: 6,
            });
        }
        assert_eq!(app.aniso.cur, 0);
        app.step_specimen(1);
        assert_eq!(app.aniso.cur, 1);
        app.step_specimen(10);
        assert_eq!(app.aniso.cur, 2);
        app.step_specimen(-1);
        assert_eq!(app.aniso.cur, 1);
        app.step_specimen(-10);
        assert_eq!(app.aniso.cur, 0);
    }

    #[test]
    fn aniso_band_pick_includes_measured_remanences_when_unheld() {
        let hits = vec![
            (Pos2::new(50.0, 50.0), 1u8, 0usize, usize::MAX),
            (Pos2::new(200.0, 200.0), 1u8, 1usize, 0usize),
        ];
        let band = Rect::from_min_max(Pos2::new(40.0, 40.0), Pos2::new(60.0, 60.0));
        assert_eq!(aniso_band_pick(&hits, band, k_axis_mask(egui::Modifiers::NONE)), vec![0]);
        assert!(aniso_band_pick(&hits, band, k_axis_mask(egui::Modifiers::CTRL)).is_empty());
    }

    #[test]
    fn group_statistics_tab_is_hidden_by_default() {
        let mut app = App::create(Prefs::default());
        assert!(!app.prefs.show_group_tab);
        let ctx = egui::Context::default();
        let tab_labels = |a: &mut App| -> Vec<String> {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                    ..Default::default()
                },
                |ui| a.page_tab_strip(ui),
            );
            out.textures_delta.clear();
            out.shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect()
        };
        assert!(!tab_labels(&mut app).iter().any(|t| t == "Group statistics"));
        app.prefs.show_group_tab = true;
        assert!(tab_labels(&mut app).iter().any(|t| t == "Group statistics"));
    }
}
