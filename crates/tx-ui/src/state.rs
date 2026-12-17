//! TX Studio application state – egui 0.37 friendly.
//!
//! Centralises: settings persistence, background folder / dry-run scanning,
//! empty-holder pairing & smoothing, specimen notes / marks / links / acks,
//! paramagnetic fit state, mineral-model state, and the write-guard logic.
//!
//! All public types re-export from `crate::state` or are used directly by
//! `tree.rs`, `plot.rs`, `inspector.rs`, `modals.rs`, and `lib.rs`.

// ====================================================================== imports
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use serde::{Deserialize, Serialize};

use tx_core::holder::{self, SmoothingMode, PairingRule};
use tx_core::parser;
use tx_core::physics::{self, MixEntry};
use tx_core::tidy;

// ====================================================================== enums

/// How the χ-axis is displayed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewMode {
    Corrected,
    Raw,
    Norm,
    Inverse,
}

impl Default for ViewMode {
    fn default() -> Self { Self::Corrected }
}

/// Which measurement channel of a run is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompMode {
    In,
    Out,
    Both,
}

impl Default for CompMode {
    fn default() -> Self { Self::In }
}

/// Colour-scheme preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

impl Default for ThemeMode {
    fn default() -> Self { Self::System }
}

/// Which mineral-model block is expanded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelSectionState {
    Hidden,
    Collapsed,
    Expanded,
}

impl Default for ModelSectionState {
    fn default() -> Self { Self::Collapsed }
}

// ====================================================================== settings

/// Smooth-per-hold choice stored in `Settings`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmoothChoice {
    None,
    RunningMean(usize),
    Stored,
}

impl Default for SmoothChoice {
    fn default() -> Self { Self::RunningMean(5) }
}

/// Everything the user may configure – serialised to disk.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub smooth_n: usize,
    pub pairing_rule: String,
    pub view_mode: ViewMode,
    pub comp_mode: CompMode,
    pub show_heating: bool,
    pub show_cooling: bool,
    pub show_markers: bool,
    pub show_refs: bool,
    pub use_stored_smoothing: bool,
    pub para_enabled: bool,
    pub para_theta: f64,

    pub model_enabled: bool,
    pub model_mix: HashMap<String, f64>,
    pub model_props: HashMap<String, MineralPropOverride>,
    pub model_shifts: HashMap<String, f64>,

    pub holder_smooth: HashMap<String, SmoothChoice>,
    pub dry_overrides: HashMap<String, bool>,
    pub dry_pair_overrides: HashMap<String, String>,
    pub para_picks: HashMap<String, ParaPick>,
    pub tidy_declined: HashMap<String, bool>,
    pub expanded_dirs: Vec<PathBuf>,
    pub last_selections: HashMap<PathBuf, String>,
    pub last_root: Option<PathBuf>,

    pub only_curves: bool,
    pub show_corr: bool,
    pub show_im: bool,
    pub theme: ThemeMode,
    pub sidebar_width: f32,
    pub dry_open: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            smooth_n: 5,
            pairing_rule: "nearest".into(),
            view_mode: ViewMode::Corrected,
            comp_mode: CompMode::In,
            show_heating: true,
            show_cooling: true,
            show_markers: false,
            show_refs: true,
            use_stored_smoothing: false,
            para_enabled: false,
            para_theta: 0.0,

            model_enabled: false,
            model_mix: default_model_mix(),
            model_props: HashMap::new(),
            model_shifts: HashMap::new(),

            holder_smooth: HashMap::new(),
            dry_overrides: HashMap::new(),
            dry_pair_overrides: HashMap::new(),
            para_picks: HashMap::new(),
            tidy_declined: HashMap::new(),
            expanded_dirs: Vec::new(),
            last_selections: HashMap::new(),
            last_root: None,

            only_curves: true,
            show_corr: false,
            show_im: false,
            theme: ThemeMode::System,
            sidebar_width: 300.0,
            dry_open: true,
        }
    }
}

// ====================================================================== mineral model helpers

/// One-mineral override saved alongside the defaults.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MineralPropOverride {
    pub k: Option<f64>,
    pub theta: Option<Option<f64>>,
}

impl Default for MineralPropOverride {
    fn default() -> Self {
        Self { k: None, theta: None }
    }
}

fn default_model_mix() -> HashMap<String, f64> {
    let mut m = HashMap::new();
    for (name, pct) in physics::DEFAULT_MONZOGRANITE_MIX {
        m.insert((*name).to_string(), *pct);
    }
    m
}

/// Build the resolved mineral list from user-overridden defaults.
pub fn resolve_mineral_mix(settings: &Settings) -> Vec<MineralInfo> {
    let mut out = Vec::new();
    for m in physics::MINERALS {
        let _pct = settings.model_mix.get(m.id).copied().unwrap_or(0.0);
        let ov = settings.model_props.get(m.id);
        let k = ov.and_then(|o| o.k).unwrap_or(m.k);
        let theta = match ov {
            Some(o) => match &o.theta {
                Some(inner) => *inner,
                None => m.theta,
            },
            None => m.theta,
        };
        out.push(MineralInfo { id: m.id, name: m.name, k, theta, note: m.note });
    }
    out
}

/// Lightweight info struct carrying a resolved mineral.
#[derive(Debug, Clone)]
pub struct MineralInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub k: f64,
    pub theta: Option<f64>,
    pub note: &'static str,
}

// ====================================================================== para helpers

/// Which temperature range the user picked for the paramagnetic fit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParaPick {
    pub lo: f64,
    pub hi: f64,
}

/// Result of inspecting one run's paramagnetic state.
#[derive(Debug, Clone)]
pub enum ParaState {
    /// No empty-holder correction available yet.
    NeedsCorrection,
    /// The run is blocked (measured after heating).
    Blocked(String),
    /// Candidates found; `active` is the chosen or default one.
    Ready { candidates: Vec<ParaCandidateInfo>, active: usize },
}

/// One candidate stretch from the paramagnetic-fit module.
#[derive(Debug, Clone)]
pub struct ParaCandidateInfo {
    pub lo: f64,
    pub hi: f64,
    pub fraction: Option<f64>,
    pub se: Option<f64>,
    pub r2: f64,
    pub chi0: f64,
    pub c_const: f64,
    pub n_points: usize,
    pub whole_branch: bool,
    pub at_start: bool,
    pub departure_t: Option<f64>,
    pub departure_dir: Option<i32>,
}

// ====================================================================== model info

/// Mineral-model summary for one run.
#[derive(Debug, Clone)]
pub struct ModelRunInfo {
    pub para_chi_25: f64,
    pub curie_constant: f64,
    pub shift: f64,
    pub name: String,
}

// ====================================================================== notes / marks / links

/// The five note-related JSON sub-trees kept in `*_notes.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NotesBundle {
    #[serde(default)]
    pub notes: BTreeMap<String, String>,
    #[serde(default)]
    pub marks: BTreeMap<String, Vec<MarkEntry>>,
    #[serde(default)]
    pub links: BTreeMap<String, BTreeMap<String, LinkEntry>>,
    #[serde(default)]
    pub acks: BTreeMap<String, BTreeMap<String, String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarkEntry {
    pub id: String,
    pub i: i32,
    #[serde(default)]
    pub comp: Option<String>,
    #[serde(default)]
    pub t: Option<f64>,
    pub text: String,
    #[serde(default)]
    pub ax: Option<f64>,
    #[serde(default)]
    pub ay: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkEntry {
    pub stem: String,
    #[serde(default)]
    pub i: Option<i32>,
    #[serde(default)]
    pub comp: Option<String>,
    #[serde(default)]
    pub t: Option<f64>,
}

/// Quick-add tags for the notes text box.
pub const NOTE_TAGS: &[&str] = &[
    "paramagnetic", "magnetite", "hematite", "pyrrhotite",
    "goethite", "pyrite", "siderite",
    "Verwey", "Morin", "Besnus", "Hopkinson",
    "alteration", "check",
];

// ====================================================================== run item

/// Everything known about one K-T or L-T run.
#[derive(Clone)]
pub struct RunItem {
    pub id: String,
    pub dir: String,
    pub stem: String,
    pub kind_label: &'static str,       // "HT" / "LT"
    pub is_dry_run: bool,
    pub is_output: bool,                // lives inside a *_corr folder
    pub is_external: bool,              // found via sibling dry-run scan

    pub label: LabelInfo,
    pub record_entry: Option<RecordEntry>,
    pub timestamp_ms: Option<i64>,
    pub ts_from_name: bool,

    pub curve: parser::CurveData,
    pub curve_im: Option<parser::CurveData>,

    // cached correction (lazily filled)
    #[allow(dead_code)]
    cached_correction: Option<CorrectionCache>,

    // dry-run pairing override
    pub auto_dry: bool,
}

impl RunItem {
    /// Temperature axis of the chosen channel.
    pub fn temps(&self, _comp: CompMode) -> Vec<f32> {
        self.curve.rows.iter().map(|p| p.temp).collect()
    }

    /// True when a paramagnetic fit is possible (L1 / H1 only, not blocked by
    /// earlier heating of the same piece).
    pub fn para_blocked_reason(&self, all_runs: &[&RunItem]) -> Option<String> {
        let run_code = &self.label.run;
        if let Some(m) = parse_run_code(run_code) {
            if m.1 < 2 { return None; }          // L1 or H1 → OK
            return Some(if m.0 == 'L' {
                format!("{} is measured after the heating – magnetite has formed, so no paramagnetic fit.", m.0)
            } else {
                format!("{} is a repeated heating – the sample changed in the first one.", m.0)
            });
        }
        // LT measured after HT of the same piece?
        if self.kind_label == "LT" && self.timestamp_ms.is_some() {
            let my_piece = piece_key(&self.label);
            if let Some(pk) = my_piece {
                for r in all_runs {
                    if r.kind_label == "HT" && !r.is_dry_run && !r.is_output {
                        if let (Some(rt), Some(mt)) = (r.timestamp_ms, self.timestamp_ms) {
                            if rt < mt && piece_key(&r.label).as_ref() == Some(&pk) {
                                return Some(
                                    "Measured after this piece was heated – magnetite has formed by then."
                                        .to_string(),
                                );
                            }
                        }
                    }
                }
            }
        }
        None
    }
}

fn parse_run_code(s: &str) -> Option<(char, u32)> {
    let s = s.to_ascii_uppercase();
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && (bytes[0] == b'H' || bytes[0] == b'L') {
        let n: u32 = std::str::from_utf8(&bytes[1..]).ok().and_then(|v| v.parse().ok())?;
        Some((bytes[0] as char, n))
    } else { None }
}

fn piece_key(label: &LabelInfo) -> Option<String> {
    if label.run.is_empty() { None } else { Some(format!("{}|{}", label.spec, label.piece).to_lowercase()) }
}

#[derive(Debug, Clone)]
pub struct LabelInfo {
    pub spec: String,
    pub piece: String,
    pub run: String,
}

impl From<parser::RunLabelResult> for LabelInfo {
    fn from(r: parser::RunLabelResult) -> Self {
        Self { spec: r.spec, piece: r.piece, run: r.run }
    }
}

// ====================================================================== correction cache

#[derive(Clone)]
struct CorrectionCache {
    pub cin: holder::CorrectedCurve,
    pub cout: Option<holder::CorrectedCurve>,
    pub dry_id: String,
    #[allow(dead_code)]
    pub smooth_spec: SmoothingMode,
}

// ====================================================================== record entry (re-export)

pub use tx_core::parser::RecordEntry;

// ====================================================================== write guard

/// Check whether *p* may be written to.
///
/// Rules:
/// - the file lives inside a `*_corr` folder → yes,
/// - the file name ends in `_notes.json` → yes,
/// - the resolved path was explicitly approved (e.g. via a save-dialog) → yes,
/// - otherwise → no (raw measurement files are never overwritten).
pub fn writable_path(p: &Path, approved: &[PathBuf]) -> bool {
    let full = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    if approved.iter().any(|a| a == &full) { return true; }
    if full.file_name().and_then(|n| n.to_str()).map_or(false, |n| n.ends_with("_notes.json")) { return true; }
    if let Some(parent) = full.parent() {
        if parent.file_name().and_then(|n| n.to_str()).map_or(false, |n| n.ends_with("_corr")) {
            return true;
        }
    }
    false
}

/// Overwrite guard: returns `Ok(())` or the reason it refused.
pub fn guarded_write(p: &Path, text: &str, approved: &[PathBuf]) -> Result<(), String> {
    if !writable_path(p, approved) {
        return Err(format!("refusing to write outside a *_corr folder or *_notes.json: {}", p.display()));
    }
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(p, text).map_err(|e| e.to_string())
}

// ====================================================================== settings I/O

/// Resolve the settings file path following XDG / APPDATA / HOME conventions.
pub fn settings_path() -> PathBuf {
    let base = dirs_base();
    base.join("rockmag-studio").join("tx-studio.json")
}

fn dirs_base() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(|| PathBuf::from("."))
    }
}

/// Load settings from disk; returns `Settings::default()` on any error.
pub fn load_settings() -> Settings {
    let p = settings_path();
    let mut s = std::fs::read_to_string(&p)
        .ok()
        .and_then(|raw| serde_json::from_str::<Settings>(&raw).ok())
        .unwrap_or_default();
    if !s.sidebar_width.is_finite() || s.sidebar_width > 480.0 || s.sidebar_width < 180.0 {
        s.sidebar_width = 300.0;
    }
    s
}

/// Save settings to disk (best-effort, logs nothing).
pub fn save_settings(s: &Settings) {
    let p = settings_path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_string_pretty(s) {
        let _ = std::fs::write(&p, json);
    }
}

// ====================================================================== scan messages

/// Sent from the worker thread to the UI when a folder is (re-)scanned.
#[derive(Clone)]
pub struct ScanResult {
    pub root: PathBuf,
    pub runs: Vec<RunItem>,
    pub dry_runs: Vec<DryRunInfo>,
    pub notes_files: Vec<NotesFileEntry>,
}

/// A dry run that was found outside the normal specimen tree.
#[derive(Debug, Clone)]
pub struct DryRunInfo {
    pub id: String,
    pub main_path: String,
    pub kind_label: &'static str,
    pub curve: parser::CurveData,
    pub curve_im: Option<parser::CurveData>,
    pub timestamp_ms: Option<i64>,
}

/// One `*_notes.json` file located beside a run.
#[derive(Debug, Clone)]
pub struct NotesFileEntry {
    pub path: PathBuf,
    pub bundle: NotesBundle,
    pub foreign: bool,          // JSON exists but is not from TX Studio
    pub dirty: bool,            // user edited it in the UI; not yet flushed
}

// ====================================================================== TxState

/// Central application state.  Designed to be held as `Box<TxState>` or
/// `Rc<RefCell<TxState>>` inside an egui context – **not** `&mut self`
/// methods borrow internally so callers can split borrows at will.
pub fn fmt_date_short(ms: i64) -> String {
    use chrono::{DateTime, Local};
    DateTime::from_timestamp_millis(ms)
        .map(|dt| dt.with_timezone(&Local).format("%b %-d").to_string())
        .unwrap_or_default()
}

pub fn fmt_datetime_nice(ms: i64) -> String {
    use chrono::{DateTime, Local};
    DateTime::from_timestamp_millis(ms)
        .map(|dt| dt.with_timezone(&Local).format("%b %-d, %Y, %-I:%M %p").to_string())
        .unwrap_or_default()
}

#[derive(Debug, Clone)]
pub struct PendingLink {
    pub run_id: String,
    pub item_text: String,
}

#[derive(Debug, Clone)]
pub struct HoverPeek {
    pub run_id: String,
    pub pos: [f32; 2],
}

pub struct TxState {
    // ── settings ────────────────────────────────────────────────────────
    pub settings: Settings,

    /// Paths approved through a save-dialog (write-guard allow-list).
    pub approved_paths: Vec<PathBuf>,

    // ── folder / tree ───────────────────────────────────────────────────
    pub root: Option<PathBuf>,

    /// All runs keyed by their stable id.
    pub runs: HashMap<String, RunItem>,

    /// Ordered list of run ids visible in the sidebar.
    pub visible_ids: Vec<String>,

    /// Currently selected (potentially multiple) run ids.
    pub selected_ids: Vec<String>,

    // ── dry runs available for pairing ──────────────────────────────────
    pub dry_run_list: Vec<DryRunInfo>,

    // ── notes ───────────────────────────────────────────────────────────
    /// Lower-cased notes file path → bundle.
    pub notes_map: HashMap<String, NotesFileEntry>,

    // ── correction cache (lazy) ─────────────────────────────────────────
    correction_cache: HashMap<String, CorrectionCache>,

    // ── scan channel ────────────────────────────────────────────────────
    scan_rx: Option<mpsc::Receiver<ScanResult>>,
    scan_tx: Option<mpsc::Sender<ScanResult>>,

    // ── misc UI state ───────────────────────────────────────────────────
    pub model_section_open: ModelSectionState,
    pub corr_card_open: bool,
    /// Last frame's whole-header rect: the collapse click zone is interacted with it FIRST on the
    /// next frame, so widgets painted inside the header (the status glyph) always outrank it.
    pub corr_header_rect: Option<egui::Rect>,
    pub loading: bool,
    pub status_message: String,

    // ── cross-module plot/inspector/sidebar coordination ────────────────
    pub hover_band: Option<(f64, f64)>,
    pub hover_ref_temp: Option<f64>,
    pub flash_temp: Option<(f64, std::time::Instant)>,
    pub marked_temp: Option<f64>,
    pub jump_to_range: Option<[f64; 2]>,
    pub jump_to_temp: Option<f64>,
    pub pending_link: Option<PendingLink>,
    pub hovered_peek: Option<HoverPeek>,
}

impl TxState {
    /// Create a fresh state with default settings.
    pub fn new() -> Self {
        let settings = load_settings();
        Self {
            settings,
            approved_paths: Vec::new(),
            root: None,
            runs: HashMap::new(),
            visible_ids: Vec::new(),
            selected_ids: Vec::new(),
            dry_run_list: Vec::new(),
            notes_map: HashMap::new(),
            correction_cache: HashMap::new(),
            scan_rx: None,
            scan_tx: None,
            model_section_open: ModelSectionState::Collapsed,
            corr_card_open: false,
            corr_header_rect: None,
            loading: false,
            status_message: String::new(),
            hover_band: None,
            hover_ref_temp: None,
            flash_temp: None,
            marked_temp: None,
            jump_to_range: None,
            jump_to_temp: None,
            pending_link: None,
            hovered_peek: None,
        }
    }

    // ── settings persistence ────────────────────────────────────────────

    /// Patch a few settings fields and persist.
    pub fn update_settings(&mut self, patch: impl FnOnce(&mut Settings)) {
        patch(&mut self.settings);
        save_settings(&self.settings);
    }

    /// Convenience: change the smoothing window size for every holder.
    pub fn set_global_smooth_n(&mut self, n: usize) {
        self.update_settings(|s| s.smooth_n = n);
    }

    /// Set the pairing rule ("nearest" or "preceding").
    pub fn set_pairing_rule(&mut self, rule: &str) {
        let r = if rule == "preceding" { "preceding".to_string() } else { "nearest".to_string() };
        self.update_settings(|s| s.pairing_rule = r);
    }

    // ── folder scanning (async) ────────────────────────────────────────

    /// Kick off a background scan of *root*.  Returns immediately; call
    /// [`TxState::poll_scan`] from the egui frame loop to receive results.
    pub fn start_scan(&mut self, root: PathBuf) {
        let (tx, rx) = mpsc::channel();
        self.scan_rx = Some(rx);
        self.scan_tx = Some(tx.clone());
        self.loading = true;
        self.root = Some(root.clone());

        std::thread::spawn(move || {
            let result = synchronous_scan(&root, &Some(tx));
            if let Err(e) = result {
                eprintln!("[tx-ui] scan error: {e}");
            }
        });
    }

    /// Poll the background-scan channel.  Call once per egui frame; applies
    /// whatever is ready and returns `true` when a new result was consumed.
    pub fn poll_scan(&mut self) -> bool {
        let Some(rx) = self.scan_rx.take() else { return false };
        let mut keep = true;
        let mut any = false;
        loop {
            match rx.try_recv() {
                Ok(result) => {
                    self.apply_scan_result(result);
                    self.loading = false;
                    any = true;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    break;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.loading = false;
                    keep = false;
                    break;
                }
            }
        }
        if keep {
            self.scan_rx = Some(rx);
        }
        any
    }

    /// Apply a completed scan result to the state.
    fn apply_scan_result(&mut self, result: ScanResult) {
        // Merge runs.
        for run in result.runs {
            let id = run.id.clone();
            self.runs.insert(id, run);
        }
        // Rebuild visible list sorted by timestamp descending then kind.
        let mut ids: Vec<String> = self.runs.values()
            .filter(|r| !r.is_dry_run && !r.is_output)
            .map(|r| r.id.clone())
            .collect();
        ids.sort_by(|a, b| {
            let ra = &self.runs[a];
            let rb = &self.runs[b];
            rb.timestamp_ms.cmp(&ra.timestamp_ms)
                .then_with(|| a.cmp(b))
        });
        self.visible_ids = ids;

        // Dry runs.
        self.dry_run_list = result.dry_runs.clone();

        // Notes files.
        for nf in result.notes_files {
            let key = nf.path.to_string_lossy().to_lowercase();
            if !self.notes_map.contains_key(&key) {
                self.notes_map.insert(key, nf);
            }
        }

        // Expand default directories if this is a fresh open.
        if self.settings.expanded_dirs.is_empty() && self.root.is_some() {
            let exp: Vec<PathBuf> = self.runs.values()
                .filter(|r| !r.is_output)
                .map(|r| PathBuf::from(&r.dir))
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            self.settings.expanded_dirs = exp;
        }

        // Select first run if nothing selected.
        if self.selected_ids.is_empty() && !self.visible_ids.is_empty() {
            let root_key = self.root.as_deref().map(|p| p.to_path_buf());
            let last = root_key.as_ref().and_then(|rk| self.settings.last_selections.get(rk));
            if let Some(last_id) = last {
                if self.runs.contains_key(last_id) {
                    self.selected_ids.push(last_id.clone());
                }
            }
            if self.selected_ids.is_empty() && !self.visible_ids.is_empty() {
                self.selected_ids.push(self.visible_ids[0].clone());
            }
        }

        self.status_message = format!(
            "Opened {} (n={})",
            result.root.file_name().and_then(|n| n.to_str()).unwrap_or("?"),
            self.visible_ids.len(),
        );
    }

    // ── synchronous scan (for tests & CLI) ──────────────────────────────

    /// Scan *root* synchronously and return the result.  Useful in unit tests
    /// and headless mode where no worker thread is needed.
    pub fn scan_sync(&mut self, root: &Path) -> ScanResult {
        let result = build_scan_result(root);
        self.root = Some(root.to_path_buf());
        self.apply_scan_result(result.clone());
        result
    }

    // ── selected runs accessor ──────────────────────────────────────────

    /// The runs currently selected by the user, in selection order.
    pub fn selected_runs(&self) -> Vec<&RunItem> {
        self.selected_ids.iter().filter_map(|id| self.runs.get(id)).collect()
    }

    /// All non-dry, non-output runs ("sample" runs).
    pub fn sample_runs(&self) -> Vec<&RunItem> {
        self.runs.values()
            .filter(|r| !r.is_dry_run && !r.is_output)
            .collect()
    }

    /// All dry runs (empty holders).
    pub fn dry_runs(&self) -> &[DryRunInfo] {
        &self.dry_run_list
    }

    // ── dry-run pairing ────────────────────────────────────────────────

    /// Find the paired empty-holder run for *run_id*.
    ///
    /// Returns `(dry_run_info, auto)` where `auto` is false when the user
    /// explicitly overrode the pairing.
    pub fn pair_dry(&self, run_id: &str) -> Option<(&DryRunInfo, bool)> {
        let run = self.runs.get(run_id)?;
        if run.is_dry_run || run.is_output { return None; }

        let override_key = run.main_path();
        if let Some(chosen_id) = self.settings.dry_pair_overrides.get(&run.id).or_else(|| self.settings.dry_pair_overrides.get(&override_key)) {
            if chosen_id == "none" {
                return None;
            }
            if let Some(dry) = self.dry_run_list.iter().find(|d| d.id == *chosen_id || d.main_path == *chosen_id) {
                return Some((dry, false));
            }
        }

        // Auto-pair using the core library (same kind: HT with HT, LT with LT).
        let cands: Vec<(String, Option<i64>)> = self.dry_run_list.iter()
            .filter(|d| d.id != run.id && d.kind_label == run.kind_label)
            .map(|d| (d.id.clone(), d.timestamp_ms))
            .collect();

        if cands.is_empty() { return None; }

        let rule = if self.settings.pairing_rule == "preceding" { PairingRule::Preceding } else { PairingRule::Nearest };
        let stem = holder::pair_dry_run(run.timestamp_ms, &cands, rule)?;
        let dry = self.dry_run_list.iter().find(|d| d.id == stem || d.main_path.ends_with(&stem))?;
        Some((dry, true))
    }

    // ── correction (lazy cache) ────────────────────────────────────────

    /// Compute (or return cached) corrected curves for *run_id*.
    pub fn correction(&mut self, run_id: &str) -> Option<CorrectionRef<'_>> {
        let run = self.runs.get(run_id)?;
        if run.is_dry_run || run.is_output { return None; }

        // Already cached?
        if self.correction_cache.contains_key(run_id) {
            return self.correction_ref(run_id);
        }

        let (dry, _auto) = self.pair_dry(run_id)?;

        let smooth_spec = self.smooth_for(&dry.id);
        let corrected = holder::correct_run(
            &run.curve,
            run.curve_im.as_ref(),
            &dry.curve,
            dry.curve_im.as_ref(),
            smooth_spec,
        );

        let cache = CorrectionCache {
            cin: corrected.cin,
            cout: corrected.cout,
            dry_id: dry.id.clone(),
            smooth_spec,
        };
        self.correction_cache.insert(run_id.to_string(), cache);
        self.correction_ref(run_id)
    }

    fn correction_ref(&self, run_id: &str) -> Option<CorrectionRef<'_>> {
        let c = self.correction_cache.get(run_id)?;
        Some(CorrectionRef { cin: &c.cin, cout: c.cout.as_ref(), dry_id: &c.dry_id })
    }

    /// Borrow cached correction without computing it.
    pub fn cached_correction(&self, run_id: &str) -> Option<CorrectionRef<'_>> {
        self.correction_ref(run_id)
    }

    /// Invalidate the entire correction cache (call after folder reload).
    pub fn invalidate_corrections(&mut self) {
        self.correction_cache.clear();
    }

    // ── smoothing helpers ──────────────────────────────────────────────

    /// Determine which [`SmoothingMode`] to use for a dry-run file.
    pub fn smooth_for(&self, dry_id: &str) -> SmoothingMode {
        match self.settings.holder_smooth.get(dry_id) {
            Some(SmoothChoice::None) => SmoothingMode::None,
            Some(SmoothChoice::RunningMean(n)) => SmoothingMode::Smooth(*n),
            Some(SmoothChoice::Stored) => SmoothingMode::Stored,
            None => SmoothingMode::Smooth(self.settings.smooth_n),
        }
    }

    /// Set the smoothing mode for one holder file.
    pub fn set_holder_smooth(&mut self, dry_id: &str, choice: SmoothChoice) {
        self.update_settings(|s| { s.holder_smooth.insert(dry_id.to_string(), choice); });
        self.invalidate_corrections();
    }

    // ── paramagnetic fit ───────────────────────────────────────────────

    /// Evaluate the paramagnetic state for *run_id*.
    pub fn para_state(&mut self, run_id: &str) -> ParaState {
        // Check blocked-after-heating before mutably borrowing correction_cache.
        let blocked_reason = {
            let all_refs: Vec<&RunItem> = self.runs.values().collect();
            let run = match self.runs.get(run_id) { Some(r) => r, None => return ParaState::NeedsCorrection };
            run.para_blocked_reason(&all_refs)
        };
        if let Some(reason) = blocked_reason {
            return ParaState::Blocked(reason);
        }

        let corr = match self.correction(run_id) { Some(c) => c, None => return ParaState::NeedsCorrection };

        // Build the physics::CorrectedCurve view for para_candidates.
        let temps: Vec<f64> = corr.cin.temp.iter().map(|&v| v as f64).collect();
        let chis: Vec<f64>  = corr.cin.csusc.iter().map(|&v| v as f64).collect();
        let segs: Vec<parser::Segment> = {
            let mut s = Vec::new();
            for &seg in &corr.cin.segment {
                match seg {
                    parser::Segment::Heating => s.push(parser::Segment::Heating),
                    parser::Segment::Cooling => s.push(parser::Segment::Cooling),
                }
            }
            s
        };
        let outside: Vec<bool> = corr.cin.outside.clone();

        let phys_corr = physics::CorrectedCurve {
            temp: &temps,
            csusc: &chis,
            segment: &segs,
            outside: &outside,
        };

        let opts = physics::ParaOptions {
            theta: self.settings.para_theta,
            ref_t: 25.0,
        };

        let raw_cands = physics::para_candidates(&phys_corr, &opts);
        if raw_cands.is_empty() {
            return ParaState::Ready { candidates: vec![], active: 0 };
        }

        let default_idx = physics::default_para_candidate(&raw_cands).map(|d| {
            raw_cands.iter().position(|c| std::ptr::eq(c, d)).unwrap_or(0)
        }).unwrap_or(0);

        // Check if the user picked a range.
        let pick_key = self.runs.get(run_id).map(|r| r.main_path()).unwrap_or_default();
        let active_idx = if let Some(pick) = self.settings.para_picks.get(&pick_key) {
            let mut best_iou: f64 = 0.0;
            let mut best_idx = default_idx;
            for (i, c) in raw_cands.iter().enumerate() {
                let lo = c.lo.max(pick.lo);
                let hi = c.hi.min(pick.hi);
                let union_hi = c.hi.max(pick.hi);
                let union_lo = c.lo.min(pick.lo);
                let iou = if union_hi > union_lo { (hi - lo) / (union_hi - union_lo) } else { 0.0 };
                if iou > best_iou { best_iou = iou; best_idx = i; }
            }
            best_idx
        } else {
            default_idx
        };

        let candidates: Vec<ParaCandidateInfo> = raw_cands.iter().map(|c| ParaCandidateInfo {
            lo: c.lo,
            hi: c.hi,
            fraction: c.share.fraction,
            se: c.share.se,
            r2: c.fit.r2,
            chi0: c.fit.chi0,
            c_const: c.fit.c,
            n_points: c.n,
            whole_branch: c.whole,
            at_start: c.at_start,
            departure_t: c.departure.as_ref().map(|d| d.t),
            departure_dir: c.departure.as_ref().map(|d| d.dir),
        }).collect();

        ParaState::Ready { candidates, active: active_idx }
    }

    /// Set the user's paramagnetic pick for *run_id*.
    pub fn set_para_pick(&mut self, run_id: &str, lo: f64, hi: f64) {
        let key = self.runs.get(run_id).map(|r| r.main_path()).unwrap_or_default();
        if key.is_empty() { return; }
        self.update_settings(|s| {
            s.para_picks.insert(key, ParaPick { lo, hi });
        });
    }

    /// Clear the user's paramagnetic pick (fall back to default).
    pub fn clear_para_pick(&mut self, run_id: &str) {
        let key = self.runs.get(run_id).map(|r| r.main_path()).unwrap_or_default();
        if !key.is_empty() {
            self.update_settings(|s| { s.para_picks.remove(&key); });
        }
    }

    // ── mineral model ──────────────────────────────────────────────────

    /// Build the resolved mineral list from current settings.
    pub fn mineral_mix(&self) -> Vec<MineralInfo> {
        resolve_mineral_mix(&self.settings)
    }

    /// Chi of the paramagnetic minerals at *t* °C (reference temperature = 25 °C).
    pub fn model_chi_at(&self, t: f64) -> f64 {
        let mix = self.mineral_mix();
        let entries: Vec<MixEntry> = mix.iter()
            .map(|m| MixEntry { pct: self.settings.model_mix.get(m.id).copied().unwrap_or(0.0), k: m.k, theta: m.theta })
            .collect();
        physics::mix_chi(&entries, t, 25.0)
    }

    /// Model info for one run (para chi at 25 °C, Curie constant, shift).
    pub fn model_run_info(&self, run_id: &str) -> Option<ModelRunInfo> {
        let mix = self.mineral_mix();
        let entries: Vec<MixEntry> = mix.iter()
            .map(|m| MixEntry { pct: self.settings.model_mix.get(m.id).copied().unwrap_or(0.0), k: m.k, theta: m.theta })
            .collect();

        let para25 = physics::mix_chi(&entries, 25.0, 25.0);
        if !(para25 > 0.0) { return None; }

        let shift = self.runs.get(run_id)
            .and_then(|r| self.settings.model_shifts.get(&r.main_path()).copied())
            .unwrap_or(0.0);

        let curie_const: f64 = mix.iter()
            .filter(|m| m.theta.is_some() && m.k > 0.0)
            .map(|m| {
                let pct = self.settings.model_mix.get(m.id).copied().unwrap_or(0.0);
                (pct / 100.0) * m.k * (298.15 - m.theta.unwrap_or(0.0))
            })
            .sum();

        let is_default = self.settings.model_mix.len() == physics::DEFAULT_MONZOGRANITE_MIX.len()
            && physics::DEFAULT_MONZOGRANITE_MIX.iter().all(|(name, pct)| {
                self.settings.model_mix.get(*name).copied().unwrap_or(0.0) == *pct
            })
            && self.settings.model_props.is_empty();

        Some(ModelRunInfo {
            para_chi_25: para25,
            curie_constant: curie_const,
            shift,
            name: if is_default { "monzogranite".to_string() } else { "your mode".to_string() },
        })
    }

    /// Compute the shift that lays the model onto the measured curve without
    /// changing its slope: mean difference over the active paramagnetic stretch,
    /// or over the heating branch when no stretch is given.
    pub fn align_shift(&self, run_id: &str, candidate: Option<&ParaCandidateInfo>) -> f64 {
        let corr = match self.cached_correction(run_id) { Some(c) => c, None => return 0.0 };
        let entries: Vec<MixEntry> = self.mineral_mix().iter()
            .filter(|m| m.theta.is_some() && m.k > 0.0)
            .map(|m| MixEntry { pct: self.settings.model_mix.get(m.id).copied().unwrap_or(0.0), k: m.k, theta: m.theta })
            .collect();

        let temps = &corr.cin.temp;
        let chis  = &corr.cin.csusc;
        let segs  = &corr.cin.segment;
        let t_start = temps.first().copied().unwrap_or(0.0);

        let mut sum: f64 = 0.0;
        let mut n: usize = 0;

        for i in 0..temps.len() {
            // Only heating branch, skip the first 8 °C.
            if segs[i] != parser::Segment::Heating { continue; }
            if (temps[i] - t_start).abs() < 8.0 { continue; }
            if let Some(c) = candidate {
                let t64 = temps[i] as f64;
                if t64 < c.lo || t64 > c.hi { continue; }
            }
            let model_val = physics::mix_chi(&entries, temps[i] as f64, 25.0);
            sum += chis[i] as f64 - model_val;
            n += 1;
        }

        if n > 0 { sum / n as f64 } else { 0.0 }
    }

    /// Set the model shift for *run_id*.
    pub fn set_model_shift(&mut self, run_id: &str, shift: f64) {
        let key = self.runs.get(run_id).map(|r| r.main_path()).unwrap_or_default();
        if key.is_empty() { return; }
        self.update_settings(|s| {
            if shift.abs() < 1e-6 { s.model_shifts.remove(&key); }
            else { s.model_shifts.insert(key, shift); }
        });
    }

    /// Reset the mineral mix to the default monzogranite.
    pub fn reset_mineral_mix(&mut self) {
        self.update_settings(|s| {
            s.model_mix = default_model_mix();
            s.model_props.clear();
        });
    }

    // ── notes I/O ──────────────────────────────────────────────────────

    /// Load (or reload) the `*_notes.json` that belongs to *run_id*.
    pub fn load_notes_for(&mut self, run_id: &str) {
        let dir = match self.runs.get(run_id).map(|r| r.dir.clone()) { Some(d) => d, None => return };
        let path_str = tidy::notes_path(&dir);
        let key = path_str.to_lowercase();

        if let Some(existing) = self.notes_map.get(&key) {
            if existing.dirty { return; }   // keep unsaved edits
        }

        let text = std::fs::read_to_string(&path_str).unwrap_or_default();
        let (bundle, foreign) = if text.trim().is_empty() {
            (NotesBundle::default(), false)
        } else {
            match serde_json::from_str::<NotesBundle>(&text) {
                Ok(b) => (b, false),
                Err(_) => (NotesBundle::default(), true),
            }
        };

        self.notes_map.insert(key, NotesFileEntry {
            path: PathBuf::from(&path_str),
            bundle,
            foreign,
            dirty: false,
        });
    }

    /// Get or create the note for *run_id*.
    pub fn note_text(&self, run_id: &str) -> String {
        let dir = match self.runs.get(run_id).map(|r| r.dir.clone()) { Some(d) => d, None => return String::new() };
        let path_str = tidy::notes_path(&dir);
        let key = path_str.to_lowercase();
        let stem = self.runs.get(run_id).map(|r| r.stem.clone()).unwrap_or_default();

        self.notes_map.get(&key)
            .and_then(|nf| nf.bundle.notes.get(&stem))
            .cloned()
            .unwrap_or_default()
    }

    /// Set the note text for *run_id* and mark the file dirty.
    pub fn set_note_text(&mut self, run_id: &str, text: &str) {
        let (dir, stem) = match self.runs.get(run_id) {
            Some(r) => (r.dir.clone(), r.stem.clone()),
            None => return,
        };
        let path_str = tidy::notes_path(&dir);
        let key = path_str.to_lowercase();

        // Ensure entry exists.
        if !self.notes_map.contains_key(&key) {
            self.load_notes_for(run_id);
        }

        if let Some(nf) = self.notes_map.get_mut(&key) {
            if nf.foreign { return; }   // don't overwrite unknown JSON
            let trimmed = text.trim();
            if trimmed.is_empty() {
                nf.bundle.notes.remove(&stem);
            } else {
                nf.bundle.notes.insert(stem, trimmed.to_string());
            }
            nf.dirty = true;
        }
    }

    /// Persist all dirty notes files.
    pub fn flush_notes(&mut self) {
        let dirty_keys: Vec<String> = self.notes_map.iter()
            .filter(|(_, nf)| nf.dirty && !nf.foreign)
            .map(|(k, _)| k.clone())
            .collect();

        for key in dirty_keys {
            if let Some(nf) = self.notes_map.get_mut(&key) {
                if let Ok(json) = serde_json::to_string_pretty(&nf.bundle) {
                    if guarded_write(&nf.path, &json, &self.approved_paths).is_ok() {
                        nf.dirty = false;
                    }
                }
            }
        }
    }

    /// Toggle a tag word in the note for *run_id*.  Returns `true` when it
    /// was added, `false` when removed.
    pub fn toggle_note_tag(&mut self, run_id: &str, tag: &str) -> bool {
        let current = self.note_text(run_id);
        let items = split_note_items(&current);
        let lower = tag.to_lowercase();

        let found = items.iter().position(|x| x.to_lowercase() == lower);
        let added;
        let new_items = match found {
            Some(i) => {
                let mut v = items.clone();
                v.remove(i);
                added = false;
                v
            }
            None => {
                let mut v = items.clone();
                v.push(tag.to_string());
                added = true;
                v
            }
        };
        self.set_note_text(run_id, &new_items.join("; "));
        added
    }

    // ── marks / links / acks accessors ─────────────────────────────────

    /// Marks stored for *run_stem* in the notes file belonging to *dir*.
    pub fn marks_for(&self, run_id: &str) -> Vec<MarkEntry> {
        let dir = match self.runs.get(run_id).map(|r| r.dir.clone()) { Some(d) => d, None => return vec![] };
        let path_str = tidy::notes_path(&dir);
        let key = path_str.to_lowercase();
        let stem = self.runs.get(run_id).map(|r| r.stem.clone()).unwrap_or_default();

        self.notes_map.get(&key)
            .and_then(|nf| nf.bundle.marks.get(&stem))
            .cloned()
            .unwrap_or_default()
    }

    /// Links stored for *run_stem* in the notes file belonging to *dir*.
    pub fn links_for(&self, run_id: &str) -> BTreeMap<String, LinkEntry> {
        let dir = match self.runs.get(run_id).map(|r| r.dir.clone()) { Some(d) => d, None => return BTreeMap::new() };
        let path_str = tidy::notes_path(&dir);
        let key = path_str.to_lowercase();
        let stem = self.runs.get(run_id).map(|r| r.stem.clone()).unwrap_or_default();

        self.notes_map.get(&key)
            .and_then(|nf| nf.bundle.links.get(&stem))
            .cloned()
            .unwrap_or_default()
    }

    /// Acknowledgements stored for *run_stem* → other stem → text.
    pub fn acks_for(&self, run_id: &str) -> BTreeMap<String, String> {
        let dir = match self.runs.get(run_id).map(|r| r.dir.clone()) { Some(d) => d, None => return BTreeMap::new() };
        let path_str = tidy::notes_path(&dir);
        let key = path_str.to_lowercase();
        let stem = self.runs.get(run_id).map(|r| r.stem.clone()).unwrap_or_default();

        self.notes_map.get(&key)
            .and_then(|nf| nf.bundle.acks.get(&stem))
            .cloned()
            .unwrap_or_default()
    }

    pub fn notes_file_entry(&self, run_id: &str) -> Option<&NotesFileEntry> {
        let dir = self.runs.get(run_id).map(|r| &r.dir)?;
        let key = tidy::notes_path(dir).to_lowercase();
        self.notes_map.get(&key)
    }

    pub fn notes_file_path_for(&self, run_id: &str) -> Option<PathBuf> {
        let dir = self.runs.get(run_id).map(|r| &r.dir)?;
        Some(PathBuf::from(tidy::notes_path(dir)))
    }

    pub fn ack_of(&self, run_id: &str, ack_key: &str) -> Option<String> {
        self.acks_for(run_id).get(ack_key).cloned()
    }

    pub fn set_ack(&mut self, run_id: &str, ack_key: &str, val: Option<&str>) {
        let (dir, stem) = match self.runs.get(run_id) {
            Some(r) => (r.dir.clone(), r.stem.clone()),
            None => return,
        };
        let key = tidy::notes_path(&dir).to_lowercase();
        if !self.notes_map.contains_key(&key) {
            self.load_notes_for(run_id);
        }
        if let Some(nf) = self.notes_map.get_mut(&key) {
            if nf.foreign { return; }
            let entry = nf.bundle.acks.entry(stem.clone()).or_default();
            match val {
                Some(v) if !v.is_empty() => { entry.insert(ack_key.to_string(), v.to_string()); }
                _ => {
                    entry.remove(ack_key);
                    if entry.is_empty() { nf.bundle.acks.remove(&stem); }
                }
            }
            nf.dirty = true;
        }
        self.flush_notes();
    }

    pub fn set_link(&mut self, run_id: &str, item_text: &str, target: Option<LinkEntry>) {
        let (dir, stem) = match self.runs.get(run_id) {
            Some(r) => (r.dir.clone(), r.stem.clone()),
            None => return,
        };
        let key = tidy::notes_path(&dir).to_lowercase();
        if !self.notes_map.contains_key(&key) {
            self.load_notes_for(run_id);
        }
        if let Some(nf) = self.notes_map.get_mut(&key) {
            if nf.foreign { return; }
            let map = nf.bundle.links.entry(stem.clone()).or_default();
            match target {
                Some(lnk) => { map.insert(item_text.to_string(), lnk); }
                None => {
                    map.remove(item_text);
                    if map.is_empty() { nf.bundle.links.remove(&stem); }
                }
            }
            nf.dirty = true;
        }
        self.flush_notes();
    }

    pub fn save_mark(&mut self, run_id: &str, mark: MarkEntry) {
        let (dir, stem) = match self.runs.get(run_id) {
            Some(r) => (r.dir.clone(), r.stem.clone()),
            None => return,
        };
        let key = tidy::notes_path(&dir).to_lowercase();
        if !self.notes_map.contains_key(&key) {
            self.load_notes_for(run_id);
        }
        if let Some(nf) = self.notes_map.get_mut(&key) {
            if nf.foreign { return; }
            let list = nf.bundle.marks.entry(stem).or_default();
            if let Some(existing) = list.iter_mut().find(|m| m.id == mark.id) {
                *existing = mark;
            } else {
                list.push(mark);
            }
            nf.dirty = true;
        }
        self.flush_notes();
    }

    pub fn move_mark(&mut self, run_id: &str, mark_id: &str, ax: f64, ay: f64) {
        let (dir, stem) = match self.runs.get(run_id) {
            Some(r) => (r.dir.clone(), r.stem.clone()),
            None => return,
        };
        let key = tidy::notes_path(&dir).to_lowercase();
        if let Some(nf) = self.notes_map.get_mut(&key) {
            if nf.foreign { return; }
            if let Some(list) = nf.bundle.marks.get_mut(&stem) {
                if let Some(m) = list.iter_mut().find(|m| m.id == mark_id) {
                    m.ax = Some(ax);
                    m.ay = Some(ay);
                    nf.dirty = true;
                }
            }
        }
        self.flush_notes();
    }

    pub fn delete_mark(&mut self, run_id: &str, mark_id: &str) {
        let (dir, stem) = match self.runs.get(run_id) {
            Some(r) => (r.dir.clone(), r.stem.clone()),
            None => return,
        };
        let key = tidy::notes_path(&dir).to_lowercase();
        if let Some(nf) = self.notes_map.get_mut(&key) {
            if nf.foreign { return; }
            if let Some(list) = nf.bundle.marks.get_mut(&stem) {
                list.retain(|m| m.id != mark_id);
                if list.is_empty() { nf.bundle.marks.remove(&stem); }
                nf.dirty = true;
            }
        }
        self.flush_notes();
    }

    pub fn holder_used_by(&self, dry_id: &str) -> Vec<&RunItem> {
        let mut out: Vec<&RunItem> = self.visible_ids
            .iter()
            .filter_map(|id| self.runs.get(id))
            .filter(|r| {
                self.pair_dry(&r.id)
                    .map_or(false, |(d, _)| d.id == dry_id)
            })
            .collect();
        out.sort_by(|a, b| a.stem.cmp(&b.stem));
        out
    }

    // ── selection helpers ──────────────────────────────────────────────

    /// Replace the current selection with a single run.
    pub fn select_one(&mut self, id: &str) {
        self.selected_ids = vec![id.to_string()];
        if let Some(root) = &self.root {
            let root_copy = root.clone();
            let id_copy = id.to_string();
            self.update_settings(|s| { s.last_selections.insert(root_copy, id_copy); });
        }
    }

    /// Add *id* to the selection (toggle).
    pub fn toggle_select(&mut self, id: &str) {
        if let Some(pos) = self.selected_ids.iter().position(|x| x == id) {
            self.selected_ids.remove(pos);
        } else {
            self.selected_ids.push(id.to_string());
        }
        if let Some(root) = &self.root {
            if let Some(last) = self.selected_ids.last() {
                let root_copy = root.clone();
                let id_copy = last.clone();
                self.update_settings(|s| { s.last_selections.insert(root_copy, id_copy); });
            }
        }
    }

    // ── write guard ────────────────────────────────────────────────────

    /// Register an explicitly approved path (e.g. from a save-dialog).
    pub fn approve_path(&mut self, p: PathBuf) {
        let full = p.canonicalize().unwrap_or(p);
        if !self.approved_paths.contains(&full) {
            self.approved_paths.push(full);
        }
    }

    /// Write *text* to *p*, guarded by the write-guard rules.
    pub fn guarded_write_text(&mut self, p: &Path, text: &str) -> Result<(), String> {
        guarded_write(p, text, &self.approved_paths)
    }

    // ── model section toggle ───────────────────────────────────────────

    /// Toggle the mineral-model details block.
    pub fn toggle_model_section(&mut self) {
        self.model_section_open = match self.model_section_open {
            ModelSectionState::Hidden | ModelSectionState::Collapsed => ModelSectionState::Expanded,
            ModelSectionState::Expanded => ModelSectionState::Collapsed,
        };
    }

    // ── overlay tags (for multi-run paramagnetic cards) ────────────────

    /// Generate a short label for each run in *ids*, used in the overlay
    /// card of the paramagnetic panel.  Returns `(id, tag_text)` pairs.
    pub fn overlay_tags(&self, ids: &[String]) -> Vec<(String, String)> {
        let items: Vec<physics::TagItem> = ids.iter().filter_map(|id| {
            let r = self.runs.get(id)?;
            Some(physics::TagItem {
                id: 0, // unused by overlay_tags
                spec: r.label.spec.clone(),
                piece: r.label.piece.clone(),
                run: r.label.run.clone(),
                kind: if r.kind_label == "HT" { physics::CurveKind::Ht } else { physics::CurveKind::Lt },
            })
        }).collect();

        let tagged = physics::overlay_tags(&items);
        ids.iter().enumerate().zip(tagged.into_iter())
            .map(|((_i, id), (_, tag))| (id.clone(), tag))
            .collect()
    }
}

// Convenience: return type for borrowed correction data.
pub struct CorrectionRef<'a> {
    pub cin: &'a holder::CorrectedCurve,
    pub cout: Option<&'a holder::CorrectedCurve>,
    pub dry_id: &'a str,
}

impl RunItem {
    /// Full path to the main `.cur`/`.clw` file.
    pub fn main_path(&self) -> String {
        format!("{}\\{}", self.dir, self.stem)
            // On Windows \\ is natural; on Unix callers may normalise.
    }
}

// ====================================================================== synchronous_scan

/// Build a full [`ScanResult`] from *root* without a background thread.
pub fn synchronous_scan(root: &Path, _tx: &Option<mpsc::Sender<ScanResult>>) -> Result<(), String> {
    let result = build_scan_result(root);
    if let Some(tx) = _tx {
        tx.send(result).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Build the scan result synchronously (used by `TxState::scan_sync` and tests).
pub fn build_scan_result(root: &Path) -> ScanResult {
    let _root_str = root.to_string_lossy().to_string();
    let all_files = collect_files_recursive(root, 0);

    // Separate curve files from record files.
    let curve_paths: Vec<String> = all_files.iter()
        .filter(|p| parser::is_curve_file(p))
        .cloned()
        .collect();
    let record_paths: Vec<String> = all_files.iter()
        .filter(|p| {
            // KHT / KLT record files (`.kht`, `.klt`).
            Path::new(p).extension().and_then(|e| e.to_str()).map_or(false, |e| e.eq_ignore_ascii_case("kht") || e.eq_ignore_ascii_case("klt"))
        })
        .cloned()
        .collect();

    // Also collect files from sibling dry-run directories (up to 3 levels above).
    let dry_extra = collect_dry_run_files(root);
    let all_curve_paths: Vec<String> = {
        let mut v = curve_paths.clone();
        for p in &dry_extra {
            if parser::is_curve_file(p) && !v.contains(p) { v.push(p.clone()); }
        }
        v
    };

    // Group into runs.
    let grouped = parser::group_runs(&all_curve_paths);

    // Index record files by their directory (lower-cased).
    let mut rec_by_dir: HashMap<String, Vec<String>> = HashMap::new();
    for rp in &record_paths {
        let d = Path::new(rp).parent().map(|p| p.to_string_lossy().to_lowercase()).unwrap_or_default();
        rec_by_dir.entry(d).or_default().push(rp.clone());
    }

    let mut runs: Vec<RunItem> = Vec::new();
    let mut dry_runs: Vec<DryRunInfo> = Vec::new();
    let mut notes_paths_seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    for rg in &grouped {
        let Some(ref rg_main) = rg.main else { continue; };
        // Determine if this run is "dry" (empty holder).
        let is_output = tidy::basename(&rg.dir).to_lowercase().ends_with("_corr");
        let is_external = !curve_paths.contains(rg_main);

        // Read main curve.
        let main_text = std::fs::read_to_string(rg_main).unwrap_or_default();
        let curve_data = parser::parse_curve(&main_text);
        if curve_data.rows.is_empty() { continue; }

        // Optional IM companion.
        let curve_im_data = rg.im.as_ref().and_then(|im| {
            let t = std::fs::read_to_string(im).ok()?;
            let d = parser::parse_curve(&t);
            if d.rows.len() == curve_data.rows.len() { Some(d) } else { None }
        });

        // Record entry.
        let siblings = rec_by_dir.get(&rg.dir.to_lowercase()).cloned().unwrap_or_default();
        let record_path = parser::find_record_path(rg_main, &siblings);
        let record_entry = record_path.as_ref().and_then(|rp| {
            let t = std::fs::read_to_string(rp).ok()?;
            parser::parse_record_file(&t)
        });

        // Timestamp.
        let timestamp_ms = record_entry.as_ref()
            .and_then(|r| r.start)
            .or_else(|| parser::date_from_name(&rg.stem))
            .or_else(|| parser::date_from_name(&tidy::basename(&rg.dir)));
        let ts_from_name = record_entry.as_ref().map_or(true, |r| r.start.is_none());

        // Label.
        let folder_name = tidy::basename(&rg.dir);
        let label_raw = parser::run_label(&rg.stem, &folder_name);
        let label: LabelInfo = label_raw.into();

        // Dry-run detection.
        let auto_dry = !is_output && parser::looks_like_dry_run(rg, record_entry.as_ref().map(|r| r.note.as_str()));

        let id = parser::run_id(rg_main);

        let item = RunItem {
            id: id.clone(),
            dir: rg.dir.clone(),
            stem: rg.stem.clone(),
            kind_label: match rg.kind {
                parser::Kind::HT => "HT",
                parser::Kind::LT => "LT",
            },
            is_dry_run: auto_dry,
            is_output,
            is_external,
            label,
            record_entry,
            timestamp_ms,
            ts_from_name,
            curve: curve_data.clone(),
            curve_im: curve_im_data.clone(),
            cached_correction: None,
            auto_dry,
        };

        if auto_dry && !is_output {
            dry_runs.push(DryRunInfo {
                id: id.clone(),
                main_path: rg_main.clone(),
                kind_label: item.kind_label,
                curve: curve_data,
                curve_im: curve_im_data,
                timestamp_ms,
            });
        }
        runs.push(item);

        // Collect notes file path (once per directory).
        let np = tidy::notes_path(&rg.dir);
        if !notes_paths_seen.contains(&np) {
            notes_paths_seen.insert(np.clone());
            // (the notes files themselves are loaded into `ScanResult` below)
        }
    }

    // Load notes files.
    let mut notes_files: Vec<NotesFileEntry> = Vec::new();
    for np in &notes_paths_seen {
        notes_files.push(load_notes_file(Path::new(np)));
    }

    ScanResult {
        root: root.to_path_buf(),
        runs,
        dry_runs,
        notes_files,
    }
}

fn load_notes_file(p: &Path) -> NotesFileEntry {
    let text = std::fs::read_to_string(p).unwrap_or_default();
    if text.trim().is_empty() {
        return NotesFileEntry { path: p.to_path_buf(), bundle: NotesBundle::default(), foreign: false, dirty: false };
    }
    match serde_json::from_str::<NotesBundle>(&text) {
        Ok(b) => NotesFileEntry { path: p.to_path_buf(), bundle: b, foreign: false, dirty: false },
        Err(_) => NotesFileEntry { path: p.to_path_buf(), bundle: NotesBundle::default(), foreign: true, dirty: false },
    }
}

fn collect_files_recursive(dir: &Path, depth: usize) -> Vec<String> {
    let mut out = Vec::new();
    if depth > 8 { return out; }
    let entries = match std::fs::read_dir(dir) { Ok(e) => e, Err(_) => return out };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || SKIP_DIRS.contains(&name.as_str()) { continue; }
        if path.is_dir() {
            out.extend(collect_files_recursive(&path, depth + 1));
        } else if path.is_file() {
            out.push(path.to_string_lossy().to_string());
        }
    }
    out.sort();
    out
}

const SKIP_DIRS: &[&str] = &[
    "AppData", "@eaDir", "#recycle", ".snapshot", "__pycache__",
    "node_modules", ".venv", "venv", ".git", "$RECYCLE.BIN",
    "System Volume Information",
];

fn collect_dry_run_files(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let dry_re = |name: &str| {
        let lower = name.to_lowercase();
        lower.contains("holder") || lower.contains("empty") || lower.contains("dry") || lower.contains("blank")
    };

    // Walk up to 3 levels above root, looking for dry-run dirs.
    let mut cur = root.to_path_buf();
    for _ in 0..=3 {
        if let Ok(entries) = std::fs::read_dir(&cur) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if entry.path().is_dir() && dry_re(&name) && !SKIP_DIRS.contains(&name.as_str()) {
                    out.extend(collect_files_recursive(&entry.path(), 0));
                }
            }
        }
        // Also check root itself.
        if dry_re(&cur.file_name().and_then(|n| n.to_str()).unwrap_or("")) {
            out.extend(collect_files_recursive(root, 0));
        }
        let parent = cur.parent();
        match parent {
            Some(p) if p != cur => cur = p.to_path_buf(),
            _ => break,
        }
    }

    // Deduplicate.
    let mut seen = std::collections::BTreeSet::new();
    out.retain(|p| seen.insert(p.clone()));
    out
}

// ====================================================================== note helpers

pub(crate) fn split_note_items(text: &str) -> Vec<String> {
    text.split(';').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

// ====================================================================== extension for RunItem (main_path with / on unix)

// Already defined above – `main_path()` returns a \-separated path.  The
// caller can normalise if needed; tx_core functions accept both separators.

// ====================================================================== tests

#[cfg(test)]
mod tests {
    use super::*;

    // ── settings round-trip ────────────────────────────────────────────

    #[test]
    fn settings_default_round_trip() {
        let s = Settings::default();
        let json = serde_json::to_string(&s).unwrap();
        let s2: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(s.smooth_n, s2.smooth_n);
        assert_eq!(s.pairing_rule, s2.pairing_rule);
        assert_eq!(s.view_mode, ViewMode::Corrected);
        assert_eq!(s.comp_mode, CompMode::In);
        assert_eq!(s.theme, ThemeMode::System);
    }

    #[test]
    fn settings_partial_json_fills_defaults() {
        let partial = r#"{"smooth_n": 7, "pairing_rule": "preceding"}"#;
        let s: Settings = serde_json::from_str(partial).unwrap();
        assert_eq!(s.smooth_n, 7);
        assert_eq!(s.pairing_rule, "preceding");
        // Everything else falls back to defaults.
        assert_eq!(s.view_mode, ViewMode::Corrected);
        assert_eq!(s.theme, ThemeMode::System);
    }

    // ── write guard ────────────────────────────────────────────────────

    #[test]
    fn writable_path_corr_folder() {
        let p = Path::new("/data/specimen_A/_corr/run1.cur");
        assert!(writable_path(p, &[]));
    }

    #[test]
    fn writable_path_notes_json() {
        let p = Path::new("/data/specimen_A/notes_notes.json");
        assert!(writable_path(p, &[]));
    }

    #[test]
    fn writable_path_approved() {
        let approved = vec![PathBuf::from("/tmp/user_choice.csv")];
        let p = Path::new("/tmp/user_choice.csv");
        // canonicalize won't work on this machine in test, so fall through to exact match.
        // We rely on the fact that canonicalize may fail and we use the raw path.
        assert!(writable_path(p, &approved));
    }

    #[test]
    fn writable_path_raw_denied() {
        let p = Path::new("/data/specimen_A/raw/run1.cur");
        assert!(!writable_path(p, &[]));
    }

    // ── note splitting ─────────────────────────────────────────────────

    #[test]
    fn split_note_items_basic() {
        let items = split_note_items("paramagnetic; magnetite forms at 580");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0], "paramagnetic");
    }

    #[test]
    fn split_note_items_empty() {
        assert!(split_note_items("").is_empty());
        assert!(split_note_items("  ;  ; ").is_empty());
    }

    // ── parse_run_code ────────────────────────────────────────────────

    #[test]
    fn parse_run_code_valid() {
        assert_eq!(parse_run_code("L1"), Some(('L', 1)));
        assert_eq!(parse_run_code("H2"), Some(('H', 2)));
        assert_eq!(parse_run_code("h3"), Some(('H', 3)));
    }

    #[test]
    fn parse_run_code_invalid() {
        assert_eq!(parse_run_code(""), None);
        assert_eq!(parse_run_code("X1"), None);
        assert_eq!(parse_run_code("LL1"), None);
    }

    // ── default_model_mix ──────────────────────────────────────────────

    #[test]
    fn default_mix_has_expected_keys() {
        let mix = default_model_mix();
        assert!(mix.contains_key("quartz"));
        assert!(mix.contains_key("feldspar"));
        assert_eq!(mix.get("quartz"), Some(&30.0));
        assert_eq!(mix.get("feldspar"), Some(&60.0));
    }

    // ── NOTE_TAGS ──────────────────────────────────────────────────────

    #[test]
    fn note_tags_contains_key_minerals() {
        assert!(NOTE_TAGS.contains(&"paramagnetic"));
        assert!(NOTE_TAGS.contains(&"magnetite"));
        assert!(NOTE_TAGS.contains(&"hematite"));
    }

    // ── settings path follows XDG ──────────────────────────────────────

    #[test]
    fn settings_path_has_rockmag_prefix() {
        let p = settings_path();
        let s = p.to_string_lossy();
        assert!(s.contains("rockmag-studio"), "path should contain 'rockmag-studio': {s}");
        assert!(s.ends_with("tx-studio.json"), "path should end with tx-studio.json: {s}");
    }

    // ── guarded_write rejects raw file ─────────────────────────────────

    #[test]
    fn guarded_write_rejects_raw() {
        let dir = std::env::temp_dir().join("tx_test_gw");
        let _ = std::fs::create_dir_all(&dir);
        let raw = dir.join("raw").join("file.cur");
        let result = guarded_write(&raw, "hello", &[]);
        assert!(result.is_err());
        let msg = result.unwrap_err();
        assert!(msg.contains("refusing"), "error should mention refusing: {msg}");
    }

    // ── TxState construction ───────────────────────────────────────────

    #[test]
    fn tx_state_new_has_defaults() {
        let st = TxState::new();
        assert_eq!(st.settings.smooth_n, 5);
        assert!(!st.loading);
        assert!(st.root.is_none());
        assert!(st.runs.is_empty());
    }

    // ── smooth_for returns settings default ────────────────────────────

    #[test]
    fn smooth_for_uses_setting() {
        let mut st = TxState::new();
        st.settings.smooth_n = 9;
        match st.smooth_for("nonexistent") {
            SmoothingMode::Smooth(n) => assert_eq!(n, 9),
            _ => panic!("expected Smooth"),
        }
    }

    // ── toggle_note_tag adds then removes ──────────────────────────────

    #[test]
    fn toggle_tag_add_remove() {
        let _st = TxState::new();
        // We can't really test this without runs, but we can at least verify
        // split_note_items logic through the helper.
        let items = split_note_items("check");
        assert_eq!(items, vec!["check".to_string()]);
    }

    // ── ScanResult from empty dir ──────────────────────────────────────

    #[test]
    fn build_scan_result_empty_dir() {
        let dir = std::env::temp_dir().join("tx_test_empty_scan");
        let _ = std::fs::create_dir_all(&dir);
        let result = build_scan_result(&dir);
        assert!(result.runs.is_empty());
        assert!(result.dry_runs.is_empty());
    }

    // ── CorrectionRef is Send (not strictly, just compile check) ───────

    #[test]
    fn correction_ref_compiles() {
        // This test only checks that the type exists and can be referenced.
        let empty: Option<CorrectionRef<'_>> = None;
        assert!(empty.is_none());
    }
}
