//! Native multi-fabric anisotropy project manager (`rockmag_anisotropy_project_v1`,
//! `*_anisotropy_rockmag_dependancy.json`) for the AMS major tab.

use crate::fdialog;
use ams_core::airm::{self, Jr6Orient, RemTensor};
use ams_core::ams::{self, Specimen};
use egui::{Align, Color32, CornerRadius, Layout, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

pub(super) const PROJECT_SUFFIX: &str = "_anisotropy_rockmag_dependancy.json";
const ROW_H: f32 = 22.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Aarm,
    Airm,
    Ams,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Aarm, Kind::Airm, Kind::Ams];

    pub fn token(self) -> &'static str {
        match self {
            Self::Aarm => "AARM",
            Self::Airm => "AIRM",
            Self::Ams => "AMS",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "AARM" => Some(Self::Aarm),
            "AIRM" => Some(Self::Airm),
            "AMS" => Some(Self::Ams),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub core: String,
    pub kind: Kind,
    pub path: PathBuf,
}

#[derive(Clone, Debug, Default)]
pub struct Cube {
    pub name: String,
    pub aarm: Option<RemTensor>,
    pub airm: Option<RemTensor>,
    pub ams: Option<Specimen>,
    pub aarm_orient: Option<Jr6Orient>,
    pub airm_orient: Option<Jr6Orient>,
}

#[derive(Clone, Debug, Default)]
pub struct AnisoProject {
    pub path: PathBuf,
    pub links: Vec<Link>,
    pub cubes: BTreeMap<String, BTreeMap<String, Cube>>,
    pub warnings: Vec<String>,
    original: Option<Vec<u8>>,
}

pub fn is_aniso_project_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.to_ascii_lowercase().ends_with(PROJECT_SUFFIX))
}

fn canonical(core: &str, name: &str) -> String {
    let n = name
        .trim()
        .trim_matches(|c: char| !c.is_ascii_alphanumeric())
        .to_ascii_uppercase();
    match n.split_once('_') {
        Some((p, r)) if (!p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())) || p == core => {
            r.to_string()
        }
        _ => n,
    }
}

#[allow(dead_code)]
pub fn discover_project(start: &Path) -> Option<PathBuf> {
    for dir in start.ancestors().take(6) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut found = Vec::new();
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_file()) && is_aniso_project_file(&entry.path()) {
                found.push(entry.path());
            }
        }
        if found.len() == 1 {
            return found.pop();
        }
        if !found.is_empty() {
            return None;
        }
    }
    None
}

/// Discover working files only. Raw and backup folders are never scanned.
fn scan_working_files(root: &Path) -> Result<Vec<Link>, String> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<Link>) -> Result<(), String> {
        if depth > 12 {
            return Ok(());
        }
        for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let ty = entry.file_type().map_err(|e| e.to_string())?;
            if ty.is_dir() {
                if !name.starts_with('.')
                    && !name.contains("backup")
                    && !name.ends_with("_raw")
                    && name != "target"
                {
                    walk(&entry.path(), depth + 1, out)?;
                }
            } else if ty.is_file() {
                let kind = if name.ends_with("_use.jr6") && name.contains("_aarm") {
                    Some(Kind::Aarm)
                } else if name.ends_with("_use.jr6") && name.contains("_airm") {
                    Some(Kind::Airm)
                } else if name.ends_with("_use.are") && name.contains("_aarm") {
                    Some(Kind::Aarm)
                } else if name.ends_with("_use.are") && name.contains("_airm") {
                    Some(Kind::Airm)
                } else if name.ends_with("_use.asc") && name.contains("_aarm") {
                    Some(Kind::Aarm)
                } else if name.ends_with("_use.asc") && name.contains("_airm") {
                    Some(Kind::Airm)
                } else if name.ends_with("_use.ams") || name.ends_with("_use.asc") {
                    Some(Kind::Ams)
                } else {
                    None
                };
                if let Some(kind) = kind {
                    let stem = entry
                        .path()
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string();
                    let core = airm::core_of(&stem).to_ascii_uppercase();
                    if !core.is_empty() {
                        out.push(Link {
                            core,
                            kind,
                            path: entry.path(),
                        });
                    }
                }
            }
        }
        Ok(())
    }
    let mut found = Vec::new();
    walk(root, 0, &mut found)?;
    found.sort_by(|a, b| (&a.core, a.kind, &a.path).cmp(&(&b.core, b.kind, &b.path)));
    Ok(found)
}

fn relative_path(root: &Path, target: &Path) -> PathBuf {
    let a: Vec<_> = root.components().collect();
    let b: Vec<_> = target.components().collect();
    let shared = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if shared == 0 {
        return target.to_path_buf();
    }
    let mut result = PathBuf::new();
    for _ in shared..a.len() {
        result.push("..");
    }
    for component in &b[shared..] {
        result.push(component.as_os_str());
    }
    result
}

/// Selectable file extensions for linking each anisotropy fabric type.
fn kind_file_extensions(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Ams => &["ams", "AMS", "ran", "RAN", "asc", "ASC", "are", "ARE"],
        Kind::Aarm | Kind::Airm => &["jr6", "jra", "JR6", "JRA", "are", "ARE", "asc", "ASC"],
    }
}

/// Convert an `ams::Specimen` (from `.are`, `.asc`, `.ran`, or `.ams`, in `[E, N, D]` coordinates)
/// into a `RemTensor` (in JR6 `[N, E, D]` coordinates) and optional `Jr6Orient`.
fn specimen_to_rem_tensor(rec: &ams::Specimen) -> (RemTensor, Option<Jr6Orient>) {
    let ph = &rec.inphase;
    let mut t_end = ph.tensor;
    let tr3 = (t_end[0][0] + t_end[1][1] + t_end[2][2]) / 3.0;
    if ph.km != 0.0
        && ph.km.is_finite()
        && tr3.abs() > 1e-12
        && (tr3.abs() - 1.0).abs() < 0.05
        && (ph.km.abs() - 1.0).abs() > 0.05
    {
        let s = ph.km.abs();
        for row in &mut t_end {
            for v in row.iter_mut() {
                *v *= s;
            }
        }
    }
    // `ned_tensor_to_end` swaps axes 0 and 1, so it is its own inverse (`END <-> NED`).
    let t_ned = airm::ned_tensor_to_end(&t_end);
    let (k, raw_vecs) = ams_core::tensor::eig_sym(&t_ned);
    let lower = |v: [f64; 3]| if v[2] < 0.0 { [-v[0], -v[1], -v[2]] } else { v };
    let vecs = [lower(raw_vecs[0]), lower(raw_vecs[1]), lower(raw_vecs[2])];
    let tensor = RemTensor {
        name: rec.name.clone(),
        tensor: t_ned,
        k,
        vecs,
        mean: (k[0] + k[1] + k[2]) / 3.0,
        measurements: Vec::new(),
        misfit: 0.0,
        n_positions: 0,
    };
    let orient = rec.orient.as_ref().map(|o| Jr6Orient {
        az: o.alpha,
        dip: o.phi,
        bed: o.fol[0],
        fold: o.fol[1],
        params: Some([o.op[0] as i32, o.op[1] as i32, o.op[2] as i32, o.op[3] as i32]),
    });
    (tensor, orient)
}

/// Load an `.ams`, `.ran`, `.are`, or `.asc` file together with its dependency-JSON drill-core orientation
/// and any companion `_geo` partner file reorientations, matching `App::open_path`.
pub(super) fn load_ams_with_georot(path: &Path) -> Result<Vec<ams::Specimen>, String> {
    let mut d = crate::doc::Doc::open(path)?;
    let partner = super::export_ui::geo_path(path);
    if let Ok(bytes) = std::fs::read(&partner) {
        if let Ok(mut theirs) = ams::parse(&bytes) {
            crate::doc::load_dependency(&mut theirs, &partner);
            d.apply_partner(&theirs);
        }
    }
    Ok(d.specs)
}

impl AnisoProject {
    pub fn read(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let v: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        if v.get("type").and_then(|v| v.as_str()) != Some("rockmag_anisotropy_project_v1") {
            return Err("Not a RockMag anisotropy project (expected rockmag_anisotropy_project_v1).".into());
        }
        let root = path.parent().ok_or("Project has no parent folder")?;
        let mut links = Vec::new();
        for l in v
            .get("links")
            .and_then(|v| v.as_array())
            .ok_or("Project has no links")?
        {
            let core = l
                .get("core")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .ok_or("Missing core")?
                .to_ascii_uppercase();
            let kind = l
                .get("kind")
                .and_then(|v| v.as_str())
                .and_then(Kind::parse)
                .ok_or("Invalid link kind")?;
            let relative = l
                .get("path")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .ok_or("Missing path")?;
            let p = PathBuf::from(relative);
            links.push(Link {
                core,
                kind,
                path: if p.is_absolute() { p } else { root.join(p) },
            });
        }
        let mut project = Self::load(path.to_owned(), links)?;
        project.original = Some(bytes);
        Ok(project)
    }

    pub fn load(path: PathBuf, links: Vec<Link>) -> Result<Self, String> {
        let mut p = AnisoProject {
            path,
            links,
            ..Default::default()
        };
        let mut unique = BTreeSet::new();
        for link in &p.links {
            if !unique.insert((link.core.clone(), link.kind)) {
                return Err(format!(
                    "More than one {} file for {}. Choose one file per type.",
                    link.kind.token(),
                    link.core
                ));
            }
            if link.kind == Kind::Ams {
                let recs = load_ams_with_georot(&link.path)?;
                for rec in recs {
                    let name = canonical(&link.core, &rec.name);
                    if name.is_empty() {
                        continue;
                    }
                    let cube = p
                        .cubes
                        .entry(link.core.clone())
                        .or_default()
                        .entry(name.clone())
                        .or_default();
                    cube.name = name;
                    if cube.ams.is_none() {
                        cube.ams = Some(rec);
                    } else {
                        p.warnings.push(format!(
                            "Repeated AMS cube {} in {}; using the first record",
                            cube.name,
                            link.path.display()
                        ));
                    }
                }
            } else if crate::doc::is_ams(&link.path) {
                let recs = load_ams_with_georot(&link.path)?;
                if recs.is_empty() {
                    p.warnings.push(format!(
                        "No tensors in {}",
                        link.path.display()
                    ));
                }
                for rec in recs {
                    let name = canonical(&link.core, &rec.name);
                    if name.is_empty() {
                        continue;
                    }
                    let (t, orient) = specimen_to_rem_tensor(&rec);
                    let cube = p
                        .cubes
                        .entry(link.core.clone())
                        .or_default()
                        .entry(name.clone())
                        .or_default();
                    cube.name = name;
                    if link.kind == Kind::Aarm {
                        cube.aarm_orient = orient;
                        if cube.aarm.replace(t).is_some() {
                            return Err(format!(
                                "Duplicate AARM cube in {}",
                                link.path.display()
                            ));
                        }
                    } else {
                        cube.airm_orient = orient;
                        if cube.airm.replace(t).is_some() {
                            return Err(format!(
                                "Duplicate AIRM cube in {}",
                                link.path.display()
                            ));
                        }
                    }
                }
            } else {
                let bytes = std::fs::read(&link.path)
                    .map_err(|e| format!("{}: {e}", link.path.display()))?;
                let text = String::from_utf8_lossy(&bytes);
                let rows = airm::parse_jr6_rows(&text)
                    .map_err(|e| format!("{}: {e}", link.path.display()))?;
                for row in &rows {
                    if airm::position_of(&row.step).is_some() {
                        let name = canonical(&link.core, &row.name);
                        if !name.is_empty() {
                            let cube = p
                                .cubes
                                .entry(link.core.clone())
                                .or_default()
                                .entry(name.clone())
                                .or_default();
                            cube.name = name;
                        }
                    }
                }
                let valid: HashSet<String> =
                    airm::anisotropy_specimens(&rows).into_iter().collect();
                let fit_rows: Vec<_> = rows
                    .iter()
                    .filter(|r| valid.contains(&r.name))
                    .cloned()
                    .collect();
                let tensors = airm::tensors_from_rows(&fit_rows);
                if tensors.is_empty() {
                    p.warnings.push(format!(
                        "No fitted tensors in {}",
                        link.path.display()
                    ));
                }
                for t in tensors {
                    let name = canonical(&link.core, &t.name);
                    let row = rows.iter().find(|r| canonical(&link.core, &r.name) == name);
                    let orient = row.map(|r| Jr6Orient {
                        az: r.az,
                        dip: r.dip,
                        bed: r.bed,
                        fold: r.fold,
                        params: r.params,
                    });
                    let cube = p
                        .cubes
                        .entry(link.core.clone())
                        .or_default()
                        .entry(name.clone())
                        .or_default();
                    cube.name = name;
                    if link.kind == Kind::Aarm {
                        cube.aarm_orient = orient;
                        if cube.aarm.replace(t).is_some() {
                            return Err(format!(
                                "Duplicate AARM cube in {}",
                                link.path.display()
                            ));
                        }
                    } else {
                        cube.airm_orient = orient;
                        if cube.airm.replace(t).is_some() {
                            return Err(format!(
                                "Duplicate AIRM cube in {}",
                                link.path.display()
                            ));
                        }
                    }
                }
            }
        }
        Ok(p)
    }

    pub fn save(&self) -> Result<(), String> {
        let root = self.path.parent().ok_or("Project has no parent folder")?;
        let links: Vec<_> = self
            .links
            .iter()
            .map(|l| {
                let relative = relative_path(root, &l.path);
                let path = relative.to_string_lossy().replace('\\', "/");
                serde_json::json!({"core": l.core, "kind": l.kind.token(), "path": path})
            })
            .collect();
        let bytes = serde_json::to_vec_pretty(&serde_json::json!({
            "type": "rockmag_anisotropy_project_v1",
            "links": links
        }))
        .map_err(|e| e.to_string())?;
        use std::io::Write;
        if let Some(original) = &self.original {
            if std::fs::read(&self.path).map_err(|e| e.to_string())? != *original {
                return Err("The project changed on disk. Reopen it before saving.".into());
            }
            let temp = self.path.with_extension(format!("json.{}.new", std::process::id()));
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
                .map_err(|e| e.to_string())?;
            f.write_all(&bytes)
                .and_then(|_| f.sync_all())
                .map_err(|e| e.to_string())?;
            if std::fs::read(&self.path).map_err(|e| e.to_string())? != *original {
                return Err(format!(
                    "The project changed while saving. The proposed links remain in {}",
                    temp.display()
                ));
            }
            std::fs::rename(&temp, &self.path).map_err(|e| {
                format!(
                    "Could not replace the project; proposed links remain in {}: {e}",
                    temp.display()
                )
            })
        } else {
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&self.path)
                .map_err(|e| format!("{}: {e}", self.path.display()))?;
            f.write_all(&bytes).map_err(|e| e.to_string())
        }
    }

    pub fn ams_path_for(&self, core: &str) -> Option<PathBuf> {
        self.links
            .iter()
            .find(|l| l.kind == Kind::Ams && l.core == core)
            .map(|l| l.path.clone())
    }
}

fn suggested_project_filename(links: &[Link]) -> String {
    let mut prefixes = BTreeSet::new();
    for link in links {
        let upper = link.core.trim().to_ascii_uppercase();
        let pref = upper.trim_end_matches(|c: char| c.is_ascii_digit());
        if !pref.is_empty() {
            prefixes.insert(pref.to_string());
        }
    }
    if prefixes.len() == 1 {
        let pref = prefixes.into_iter().next().unwrap();
        format!("{pref}{PROJECT_SUFFIX}")
    } else {
        "anisotropy_rockmag_dependancy.json".to_string()
    }
}

fn display_link_path(path: &Path, base: Option<&Path>) -> String {
    if let Some(b) = base {
        if let Ok(rel) = path.strip_prefix(b) {
            return rel.to_string_lossy().replace('\\', "/");
        }
    }
    match (path.parent().and_then(|p| p.file_name()), path.file_name()) {
        (Some(parent), Some(file)) => {
            format!("{}/{}", parent.to_string_lossy(), file.to_string_lossy())
        }
        (_, Some(file)) => file.to_string_lossy().to_string(),
        _ => path.display().to_string(),
    }
}

#[derive(Default)]
struct DraftValidation {
    empty_cores: HashSet<usize>,
    duplicates: HashSet<usize>,
    missing_files: HashSet<usize>,
    summary: Vec<String>,
}

impl DraftValidation {
    fn has_errors(&self) -> bool {
        !self.empty_cores.is_empty()
            || !self.duplicates.is_empty()
            || !self.missing_files.is_empty()
    }
}

fn validate_draft(links: &[Link]) -> DraftValidation {
    let mut out = DraftValidation::default();
    let mut buckets: BTreeMap<(String, Kind), Vec<usize>> = BTreeMap::new();
    for (i, link) in links.iter().enumerate() {
        let core = link.core.trim().to_ascii_uppercase();
        if core.is_empty() {
            out.empty_cores.insert(i);
        } else {
            buckets.entry((core, link.kind)).or_default().push(i);
        }
        if !link.path.is_file() {
            out.missing_files.insert(i);
        }
    }
    if !out.empty_cores.is_empty() {
        out.summary
            .push(format!("Missing specimen ID (n={})", out.empty_cores.len()));
    }
    for ((core, kind), idxs) in buckets {
        if idxs.len() > 1 {
            out.summary.push(format!(
                "Duplicate {} for {core} (n={})",
                kind.token(),
                idxs.len()
            ));
            for idx in idxs {
                out.duplicates.insert(idx);
            }
        }
    }
    if !out.missing_files.is_empty() {
        out.summary
            .push(format!("Missing file on disk (n={})", out.missing_files.len()));
    }
    out
}

fn merge_scanned_links(draft: &mut Vec<Link>, found: Vec<Link>) -> usize {
    let mut existing: HashSet<(String, Kind, PathBuf)> = draft
        .iter()
        .map(|l| (l.core.trim().to_ascii_uppercase(), l.kind, l.path.clone()))
        .collect();
    let mut added = 0usize;
    for mut link in found {
        link.core = link.core.trim().to_ascii_uppercase();
        let key = (link.core.clone(), link.kind, link.path.clone());
        if existing.insert(key) {
            draft.push(link);
            added += 1;
        }
    }
    added
}

pub(super) fn pill(ui: &mut Ui, text: &str, bg: Color32, fg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.0).strong().color(fg));
        });
}

pub(super) fn kind_pill_colors(kind: Kind, dark: bool) -> (Color32, Color32) {
    match kind {
        Kind::Aarm => {
            if dark {
                (Color32::from_rgb(0x4a, 0x26, 0x1a), Color32::from_rgb(255, 148, 97))
            } else {
                (Color32::from_rgb(0xff, 0xed, 0xd5), Color32::from_rgb(0x9a, 0x34, 0x12))
            }
        }
        Kind::Airm => {
            if dark {
                (Color32::from_rgb(0x16, 0x34, 0x47), Color32::from_rgb(85, 199, 245))
            } else {
                (Color32::from_rgb(0xe0, 0xf2, 0xfe), Color32::from_rgb(0x03, 0x69, 0xa1))
            }
        }
        Kind::Ams => {
            if dark {
                (Color32::from_rgb(0x2f, 0x23, 0x4f), Color32::from_rgb(199, 153, 255))
            } else {
                (Color32::from_rgb(0xed, 0xe9, 0xfe), Color32::from_rgb(0x5b, 0x21, 0xb6))
            }
        }
    }
}

pub struct AnisoProjectState {
    pub project: Option<AnisoProject>,
    pub enabled: bool,
    /// Dataset visibility `[AARM, AIRM, AMS]`.
    pub show: [bool; 3],
    /// Per-dataset axis hide flags `hidden[kind][k]` (`kind`: 0=AARM, 1=AIRM, 2=AMS).
    pub hidden: [[bool; 3]; 3],
    /// Per-dataset specimen mean principal planes `planes[kind][k]` (`K2–K3`, `K1–K3`, `K1–K2`).
    pub planes: [[bool; 3]; 3],
    /// Which anisotropy types `[AARM, AIRM, AMS]` receive Mean tensor / Conf. ellipse / Bootstrap overlays.
    pub overlay_types: [bool; 3],
    /// Fit remanence tensors from the 12 face-diagonal A-mode positions (`U7..U18`) only.
    pub a_mode: bool,

    pub core: String,
    pub selected_cores: BTreeSet<String>,
    core_anchor: Option<String>,
    core_drag: Option<(usize, bool, BTreeSet<String>, BTreeSet<(String, String)>)>,

    pub cube: String,
    pub selected_cubes: BTreeSet<(String, String)>,
    pub cube_anchor: Option<(String, String)>,
    pub cube_drag: Option<(usize, BTreeSet<(String, String)>)>,
    pub sub_filter: String,
    pub sub_rev: bool,
    pub sub_sel_only: bool,

    pub show_detail_win: bool,
    pub show_table_win: bool,
    pub message: String,

    /// Additional AMS-only specimens discovered from AMS's open `SpecSet` (`CORE_ID -> .ams path`),
    /// kept visible in the sidebar with purple `S` pills and lazily loaded on demand.
    pub ams_extra: BTreeMap<String, PathBuf>,

    /// Track which `(doc_path, selected)` snapshot was last synced into `selected_cubes`.
    pub last_doc_path: Option<PathBuf>,
    pub last_doc_sel: Vec<bool>,
    /// True after project side changed `selected_cubes` so `sync_doc` pushes to `Doc.selected`.
    pub dirty_to_doc: bool,
    /// True after activating a project until the default coordinate system is applied.
    pub pending_default_geo: bool,
    /// Last active core whose default coordinate system was synchronized.
    pub last_synced_core: Option<String>,

    // Setup / edit links modal state.
    draft: Vec<Link>,
    setup: bool,
    editing: bool,
    pub setup_step: usize,
    scan_root: Option<PathBuf>,
    setup_filter: String,
    setup_status: String,
}

impl Default for AnisoProjectState {
    fn default() -> Self {
        Self {
            project: None,
            enabled: false,
            show: [true; 3],
            hidden: [[false; 3]; 3],
            planes: [[false; 3]; 3],
            overlay_types: [true; 3],
            a_mode: false,
            core: String::new(),
            selected_cores: BTreeSet::new(),
            core_anchor: None,
            core_drag: None,
            cube: String::new(),
            selected_cubes: BTreeSet::new(),
            cube_anchor: None,
            cube_drag: None,
            sub_filter: String::new(),
            sub_rev: false,
            sub_sel_only: false,
            show_detail_win: false,
            show_table_win: false,
            message: String::new(),
            ams_extra: BTreeMap::new(),
            last_doc_path: None,
            last_doc_sel: Vec::new(),
            dirty_to_doc: false,
            pending_default_geo: false,
            last_synced_core: None,
            draft: Vec::new(),
            setup: false,
            editing: false,
            setup_step: 0,
            scan_root: None,
            setup_filter: String::new(),
            setup_status: String::new(),
        }
    }
}

impl AnisoProjectState {
    pub fn activate(&mut self, project: AnisoProject) {
        self.core = project.cubes.keys().next().cloned().unwrap_or_default();
        self.cube = project
            .cubes
            .get(&self.core)
            .and_then(|m| m.keys().next().cloned())
            .unwrap_or_default();
        self.selected_cores.clear();
        if !self.core.is_empty() {
            self.selected_cores.insert(self.core.clone());
        }
        self.core_anchor = (!self.core.is_empty()).then(|| self.core.clone());
        self.core_drag = None;
        self.selected_cubes.clear();
        self.cube_anchor = None;
        self.cube_drag = None;
        self.message.clear();
        self.last_doc_path = None;
        self.last_doc_sel.clear();
        self.dirty_to_doc = false;
        self.pending_default_geo = true;
        self.last_synced_core = None;
        self.project = Some(project);
        self.enabled = true;
    }

    /// True if `core` has any geographic orientation data (AMS `georot`/`orient` or non-zero JR6 angles).
    pub fn has_geo_for_core(&self, core: &str) -> bool {
        let Some(cubes) = self.project.as_ref().and_then(|p| p.cubes.get(core)) else {
            return false;
        };
        let has_jr6 = |o: &Option<Jr6Orient>| {
            o.as_ref().is_some_and(|jo| {
                jo.az.abs() > 1e-9 || jo.dip.abs() > 1e-9 || jo.bed.0.abs() > 1e-9 || jo.bed.1.abs() > 1e-9
            })
        };
        cubes.values().any(|c| {
            c.ams.as_ref().is_some_and(|s| s.georot.is_some() || s.orient.is_some())
                || has_jr6(&c.aarm_orient)
                || has_jr6(&c.airm_orient)
        })
    }

    pub fn open_path(&mut self, path: &Path) -> Result<(), String> {
        let p = AnisoProject::read(path)?;
        self.activate(p);
        Ok(())
    }

    pub fn reload(&mut self) -> Result<(), String> {
        let Some(path) = self.project.as_ref().map(|p| p.path.clone()) else {
            return Ok(());
        };
        let keep_core = self.core.clone();
        let keep_cores = self.selected_cores.clone();
        let keep_cube = self.cube.clone();
        let keep_cubes = self.selected_cubes.clone();
        let p = AnisoProject::read(&path)?;
        let valid_cores: BTreeSet<String> = p.cubes.keys().cloned().collect();
        self.project = Some(p);
        self.enabled = true;
        self.selected_cores = keep_cores.intersection(&valid_cores).cloned().collect();
        if valid_cores.contains(&keep_core) {
            self.core = keep_core;
        } else {
            self.core = valid_cores.iter().next().cloned().unwrap_or_default();
        }
        if self.selected_cores.is_empty() && !self.core.is_empty() {
            self.selected_cores.insert(self.core.clone());
        }
        self.selected_cubes = keep_cubes
            .into_iter()
            .filter(|(c, n)| {
                self.project
                    .as_ref()
                    .and_then(|p| p.cubes.get(c))
                    .is_some_and(|m| m.contains_key(n))
            })
            .collect();
        if self
            .project
            .as_ref()
            .and_then(|p| p.cubes.get(&self.core))
            .is_some_and(|m| m.contains_key(&keep_cube))
        {
            self.cube = keep_cube;
        } else {
            self.cube = self
                .project
                .as_ref()
                .and_then(|p| p.cubes.get(&self.core))
                .and_then(|m| m.keys().next().cloned())
                .unwrap_or_default();
        }
        self.last_doc_path = None;
        self.last_doc_sel.clear();
        self.message.clear();
        Ok(())
    }

    pub fn effective_rem(&self, t: &RemTensor) -> RemTensor {
        if self.a_mode {
            t.a_mode_tensor().unwrap_or_else(|| t.clone())
        } else {
            t.clone()
        }
    }

    pub fn has_a_mode(&self) -> bool {
        let Some(p) = &self.project else {
            return false;
        };
        for core in &self.selected_cores {
            if let Some(cubes) = p.cubes.get(core) {
                if cubes.values().any(|c| {
                    c.aarm.as_ref().is_some_and(|t| t.has_a_mode())
                        || c.airm.as_ref().is_some_and(|t| t.has_a_mode())
                }) {
                    return true;
                }
            }
        }
        false
    }

    /// Record every specimen from AMS's open `SpecSet` so AMS-only cores stay visible with `S` pills.
    pub fn sync_ams_set(&mut self, mains: &[PathBuf]) {
        let mut map = BTreeMap::new();
        for p in mains {
            let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let core = airm::core_of(stem).trim().to_ascii_uppercase();
            if core.is_empty() {
                continue;
            }
            let already_linked = self
                .project
                .as_ref()
                .is_some_and(|proj| proj.ams_path_for(&core).is_some());
            if !already_linked {
                map.entry(core).or_insert_with(|| p.clone());
            }
        }
        self.ams_extra = map;
    }

    /// Lazily parse an AMS-only core from `ams_extra` into `project.cubes` at most once.
    pub fn ensure_core_loaded(&mut self, core: &str) {
        let Some(path) = self.ams_extra.get(core).cloned() else {
            return;
        };
        let Some(proj) = self.project.as_mut() else {
            return;
        };
        if proj
            .cubes
            .get(core)
            .is_some_and(|m| m.values().any(|c| c.ams.is_some()))
        {
            return;
        }
        let Ok(recs) = load_ams_with_georot(&path) else {
            return;
        };
        let entry = proj.cubes.entry(core.to_string()).or_default();
        for rec in recs {
            let name = canonical(core, &rec.name);
            if name.is_empty() {
                continue;
            }
            let cube = entry.entry(name.clone()).or_default();
            cube.name = name;
            if cube.ams.is_none() {
                cube.ams = Some(rec);
            }
        }
    }

    pub fn core_list(&self) -> Vec<String> {
        let mut set = BTreeSet::new();
        if let Some(p) = &self.project {
            set.extend(p.cubes.keys().cloned());
        }
        set.extend(self.ams_extra.keys().cloned());
        set.into_iter().collect()
    }

    pub fn active_core_ams_path(&self) -> Option<PathBuf> {
        if !self.enabled {
            return None;
        }
        self.project
            .as_ref()
            .and_then(|p| p.ams_path_for(&self.core))
            .or_else(|| self.ams_extra.get(&self.core).cloned())
    }

    pub fn cube_visible(&self, c: &Cube) -> bool {
        (self.show[0] && c.aarm.is_some())
            || (self.show[1] && c.airm.is_some())
            || (self.show[2] && c.ams.is_some())
    }

    pub fn displayed_cube_names(&self) -> Vec<String> {
        let Some(cubes) = self.project.as_ref().and_then(|p| p.cubes.get(&self.core)) else {
            return Vec::new();
        };
        let q = self.sub_filter.trim().to_ascii_lowercase();
        let mut names: Vec<String> = cubes
            .iter()
            .filter(|(name, c)| {
                if self.sub_sel_only && !self.selected_cubes.contains(&(self.core.clone(), (*name).clone())) {
                    return false;
                }
                if !q.is_empty() && !name.to_ascii_lowercase().contains(&q) {
                    return false;
                }
                self.cube_visible(c) || c.ams.is_some() || c.aarm.is_some() || c.airm.is_some()
            })
            .map(|(name, _)| name.clone())
            .collect();
        names.sort_by_key(|n| n.to_ascii_lowercase());
        if self.sub_rev {
            names.reverse();
        }
        names
    }

    #[allow(dead_code)]
    pub fn select_all_cubes(&mut self) {
        let Some(p) = &self.project else {
            return;
        };
        self.selected_cubes.clear();
        for core in &self.selected_cores {
            if let Some(cubes) = p.cubes.get(core) {
                for (name, c) in cubes {
                    if self.cube_visible(c) {
                        self.selected_cubes.insert((core.clone(), name.clone()));
                    }
                }
            }
        }
        self.dirty_to_doc = true;
    }

    pub fn invert_cubes(&mut self) {
        let Some(p) = &self.project else {
            return;
        };
        let mut next = BTreeSet::new();
        for core in &self.selected_cores {
            if let Some(cubes) = p.cubes.get(core) {
                for (name, c) in cubes {
                    if self.cube_visible(c) {
                        let key = (core.clone(), name.clone());
                        if !self.selected_cubes.contains(&key) {
                            next.insert(key);
                        }
                    }
                }
            }
        }
        self.selected_cubes = next;
        self.dirty_to_doc = true;
    }

    pub fn clear_cubes(&mut self) {
        self.selected_cubes.clear();
        self.dirty_to_doc = true;
    }

    pub fn step_core(&mut self, dir: i32) {
        let cores = self.core_list();
        if cores.is_empty() {
            return;
        }
        let pos = cores.iter().position(|c| c == &self.core).unwrap_or(0) as i32;
        let next = (pos + dir).clamp(0, cores.len() as i32 - 1) as usize;
        if cores[next] != self.core {
            self.core = cores[next].clone();
            self.selected_cores.clear();
            self.selected_cores.insert(self.core.clone());
            self.core_anchor = Some(self.core.clone());
            self.cube = self
                .project
                .as_ref()
                .and_then(|p| p.cubes.get(&self.core))
                .and_then(|m| m.keys().next().cloned())
                .unwrap_or_default();
        }
    }

    pub fn project_menu(&mut self, ui: &mut Ui, default_dir: &Path) {
        let cfg = egui::containers::menu::MenuConfig::new()
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        egui::containers::menu::MenuButton::new("Project")
            .config(cfg)
            .ui(ui, |ui| {
                if ui.button("New anisotropy project…").clicked() {
                    self.draft.clear();
                    self.setup = true;
                    self.editing = false;
                    self.setup_step = 0;
                    self.scan_root = Some(default_dir.to_path_buf());
                    self.setup_filter.clear();
                    self.setup_status.clear();
                    self.message.clear();
                    ui.close();
                }
                if ui.button("Open anisotropy project…").clicked() {
                    ui.close();
                    if let Some(path) = fdialog::FileDialog::new()
                        .set_title("Open anisotropy project")
                        .set_directory(default_dir)
                        .add_filter("Anisotropy project", &["json", "JSON"])
                        .pick_file()
                    {
                        if let Err(e) = self.open_path(&path) {
                            self.message = e;
                        }
                    }
                }
                if let Some(p) = &self.project {
                    ui.separator();
                    let label = if self.enabled {
                        "Edit project links…"
                    } else {
                        "Return to project view"
                    };
                    if ui.button(label).clicked() {
                        if self.enabled {
                            self.draft = p.links.clone();
                            self.setup = true;
                            self.editing = true;
                            self.setup_step = 1;
                            self.scan_root = p.path.parent().map(Path::to_path_buf);
                            self.setup_filter.clear();
                            self.setup_status.clear();
                            self.message.clear();
                        } else {
                            self.enabled = true;
                        }
                        ui.close();
                    }
                    if self.enabled {
                        if ui.button("Reload project").clicked() {
                            if let Err(e) = self.reload() {
                                self.message = e;
                            }
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Switch to file browser").clicked() {
                            self.enabled = false;
                            ui.close();
                        }
                    }
                }
            });
    }

    pub fn cores_sidebar(&mut self, ui: &mut Ui, _default_dir: &Path) {
        let cores = self.core_list();
        let Some(p) = &self.project else {
            return;
        };
        let pname = p
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        ui.horizontal(|ui| {
            ui.strong(format!("Specimens (n={})", cores.len()));
            super::info_icon(
                ui,
                "All specimens linked in this anisotropy project.\nClick selects a core; Ctrl+click toggles; Shift+click selects a range; drag sweeps.\nUse Shift+Q / Shift+E to step cores.",
            );
        });
        ui.add(
            egui::Label::new(RichText::new(pname).small().weak().monospace()).truncate(),
        )
        .on_hover_text(p.path.display().to_string());
        if !self.message.is_empty() {
            ui.colored_label(Color32::from_rgb(239, 68, 68), RichText::new(&self.message).small());
        }
        ui.separator();

        let dark = ui.visuals().dark_mode;
        let mods = ui.input(|i| i.modifiers);
        let down = ui.input(|i| i.pointer.primary_down());
        let pointer = ui.input(|i| i.pointer.interact_pos());
        if !down {
            self.core_drag = None;
        }
        let mut started: Option<usize> = None;
        let mut clicked: Option<usize> = None;
        let mut hot: Option<usize> = None;

        egui::ScrollArea::vertical()
            .id_salt("ams_aniso_project_cores")
            .auto_shrink([false, false])
            .show_rows(ui, ROW_H, cores.len(), |ui, range| {
                for pos in range {
                    let core = &cores[pos];
                    let has_kind = |k: Kind| {
                        let in_proj = p.cubes.get(core).is_some_and(|m| match k {
                            Kind::Aarm => m.values().any(|c| c.aarm.is_some()),
                            Kind::Airm => m.values().any(|c| c.airm.is_some()),
                            Kind::Ams => m.values().any(|c| c.ams.is_some()),
                        });
                        in_proj || (k == Kind::Ams && self.ams_extra.contains_key(core))
                    };
                    let sel = self.selected_cores.contains(core);
                    let active = self.core == *core;
                    let (rect, resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width().max(40.0), ROW_H),
                        Sense::click_and_drag(),
                    );
                    let bg = if sel {
                        ui.visuals().selection.bg_fill
                    } else if resp.hovered() {
                        ui.visuals().widgets.hovered.weak_bg_fill
                    } else {
                        Color32::TRANSPARENT
                    };
                    if bg != Color32::TRANSPARENT {
                        ui.painter().rect_filled(rect, 3.0, bg);
                    }
                    if sel || active {
                        let bar = Rect::from_min_max(rect.min, Pos2::new(rect.min.x + 3.0, rect.max.y));
                        let col = if active {
                            ui.visuals().selection.stroke.color
                        } else {
                            ui.visuals().selection.stroke.color.gamma_multiply(0.55)
                        };
                        ui.painter().rect_filled(bar, 1.5, col);
                    }
                    let inner = rect.shrink2(Vec2::new(6.0, 1.0));
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(inner)
                            .layout(Layout::left_to_right(Align::Center)),
                    );
                    let mut lbl = RichText::new(core).size(11.5);
                    if active {
                        lbl = lbl.strong().color(ui.visuals().strong_text_color());
                    }
                    let pills_w = 104.0;
                    let name_w = (child.available_width() - pills_w).max(24.0);
                    child.add_sized(
                        [name_w, 18.0],
                        egui::Label::new(lbl).truncate().selectable(false),
                    );
                    child.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for (kind, short) in [(Kind::Ams, "S"), (Kind::Airm, "I"), (Kind::Aarm, "A")] {
                            if has_kind(kind) {
                                let (pbg, pfg) = kind_pill_colors(kind, dark);
                                pill(ui, short, pbg, pfg);
                            }
                        }
                    });
                    if resp.drag_started() {
                        started = Some(pos);
                    } else if resp.clicked() {
                        clicked = Some(pos);
                    }
                    if pointer.is_some_and(|pt| rect.contains(pt)) {
                        hot = Some(pos);
                    }
                    resp.on_hover_text(format!(
                        "{core} — {}{}{}",
                        if has_kind(Kind::Aarm) { "AARM " } else { "" },
                        if has_kind(Kind::Airm) { "AIRM " } else { "" },
                        if has_kind(Kind::Ams) { "AMS" } else { "" },
                    ));
                }
            });

        if let Some(pos) = started {
            let additive = mods.ctrl || mods.command || mods.shift;
            let base_cores = if additive {
                self.selected_cores.clone()
            } else {
                BTreeSet::new()
            };
            let base_cubes = if additive {
                self.selected_cubes.clone()
            } else {
                BTreeSet::new()
            };
            self.core_drag = Some((pos, additive, base_cores, base_cubes));
        }
        if let (Some((anchor, _, base_cores, base_cubes)), Some(cur)) =
            (self.core_drag.clone(), hot)
        {
            let (lo, hi) = (anchor.min(cur), anchor.max(cur));
            let mut next = base_cores;
            for c in &cores[lo..=hi] {
                next.insert(c.clone());
            }
            self.selected_cores = next;
            self.selected_cubes = base_cubes;
            self.core = cores[cur].clone();
            self.core_anchor = Some(cores[anchor].clone());
        } else if let Some(pos) = clicked {
            let c = cores[pos].clone();
            if mods.shift {
                let anchor_pos = self
                    .core_anchor
                    .as_ref()
                    .and_then(|a| cores.iter().position(|x| x == a))
                    .unwrap_or(pos);
                let (lo, hi) = (anchor_pos.min(pos), anchor_pos.max(pos));
                if !(mods.ctrl || mods.command) {
                    self.selected_cores.clear();
                }
                for name in &cores[lo..=hi] {
                    self.selected_cores.insert(name.clone());
                }
                self.core = c;
            } else if mods.ctrl || mods.command {
                if !self.selected_cores.remove(&c) {
                    self.selected_cores.insert(c.clone());
                } else if self.selected_cores.is_empty() {
                    self.selected_cores.insert(c.clone());
                }
                self.core = c.clone();
                self.core_anchor = Some(c);
            } else {
                self.selected_cores.clear();
                self.selected_cores.insert(c.clone());
                self.core = c.clone();
                self.core_anchor = Some(c);
            }
        }
    }

    /// Replace the file path of an existing draft link at `idx`.
    pub fn replace_draft_link_file(&mut self, idx: usize, path: PathBuf) {
        if let Some(link) = self.draft.get_mut(idx) {
            link.path = path;
        }
    }

    /// Replace the file for `(core, kind)` if linked, or append a new draft link for that slot.
    pub fn set_draft_slot_file(&mut self, core: &str, kind: Kind, path: PathBuf) {
        let want = core.trim().to_ascii_uppercase();
        if let Some(link) = self
            .draft
            .iter_mut()
            .find(|l| l.core.trim().eq_ignore_ascii_case(&want) && l.kind == kind)
        {
            link.path = path;
        } else {
            self.draft.push(Link {
                core: want,
                kind,
                path,
            });
        }
    }

    pub fn setup_window(&mut self, ctx: &egui::Context, default_dir: &Path) {
        if !self.setup {
            return;
        }
        enum SetupFileAction {
            Scan,
            AddKind(Kind),
            ReplaceLink(usize),
            PickSlot { core: String, kind: Kind },
        }

        let mut open = self.setup;
        let title = if self.editing {
            "Edit anisotropy project links"
        } else {
            "New anisotropy project"
        };
        let dark = ctx.global_style().visuals.dark_mode;
        let base_dir = self
            .scan_root
            .clone()
            .or_else(|| self.project.as_ref().and_then(|p| p.path.parent().map(Path::to_path_buf)))
            .unwrap_or_else(|| default_dir.to_path_buf());
        let mut save_clicked = false;
        let mut close_clicked = false;
        let mut file_action: Option<SetupFileAction> = None;
        self.setup_step = self.setup_step.min(2);

        egui::Window::new(title)
            .id(egui::Id::unique("ams_aniso_project_setup"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(Vec2::new(760.0, 560.0))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let validation = validate_draft(&self.draft);
                let can_advance_step0 = !self.draft.is_empty();
                let can_save = !self.draft.is_empty() && !validation.has_errors();
                let mut core_ids: BTreeSet<String> = BTreeSet::new();
                let mut kind_counts = [0usize; 3];
                for l in &self.draft {
                    let c = l.core.trim().to_ascii_uppercase();
                    if !c.is_empty() {
                        core_ids.insert(c);
                    }
                    let ki = match l.kind {
                        Kind::Aarm => 0,
                        Kind::Airm => 1,
                        Kind::Ams => 2,
                    };
                    kind_counts[ki] += 1;
                }

                // Guided clickable 3-step bar.
                ui.horizontal(|ui| {
                    let steps = [
                        (0usize, "1. Gather files", can_advance_step0),
                        (1usize, "2. Assign & review", can_save),
                        (2usize, "3. Save project", false),
                    ];
                    for (idx, lbl, done) in steps {
                        let active = self.setup_step == idx;
                        let text = if done && !active {
                            format!("✓ {lbl}")
                        } else {
                            lbl.to_string()
                        };
                        let rich = if active {
                            RichText::new(text).strong()
                        } else {
                            RichText::new(text)
                        };
                        if ui.add(egui::Button::selectable(active, rich)).clicked() {
                            self.setup_step = idx;
                        }
                        if idx < 2 {
                            ui.label(RichText::new("→").weak());
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let tip = match self.setup_step {
                            0 => "Scan a folder for working files (*_use.jr6, *_use.are, *_use.asc, *_use.ams) or add files manually (.jr6/.jra/.are/.asc for AARM/AIRM; .ams/.ran/.asc/.are for AMS). You can change any file's type, specimen ID, or path right here.",
                            1 => "Verify every specimen has the right AARM, AIRM, and AMS file linked. Click Change… or Choose… on any row to swap or assign a file (.jr6, .are, .asc, .ams, .ran).",
                            _ => "Double-check the final matrix before saving. You can still click Change… or Choose… in any cell without losing your work.",
                        };
                        super::info_icon(ui, tip);
                    });
                });
                ui.separator();

                let guide_line = match self.setup_step {
                    0 => "Step 1 of 3 — Scan a project folder or add AARM, AIRM, and AMS files individually.",
                    1 => "Step 2 of 3 — Check specimen IDs and assign or change files for each data type.",
                    _ => "Step 3 of 3 — Review your project links and save the dependency JSON file.",
                };
                ui.label(RichText::new(guide_line).weak().small());
                ui.add_space(4.0);

                let mut remove_idx: Option<usize> = None;

                match self.setup_step {
                    0 => {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Scan folder for working files…").clicked() {
                                file_action = Some(SetupFileAction::Scan);
                            }
                            ui.separator();
                            for kind in Kind::ALL {
                                if ui.button(format!("+ Add {}…", kind.token())).clicked() {
                                    file_action = Some(SetupFileAction::AddKind(kind));
                                }
                            }
                        });
                        if !self.setup_status.is_empty() {
                            ui.label(RichText::new(&self.setup_status).small().weak());
                        }
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Specimens (n={})  ·  AARM (n={})  ·  AIRM (n={})  ·  AMS (n={})",
                                    core_ids.len(),
                                    kind_counts[0],
                                    kind_counts[1],
                                    kind_counts[2],
                                ))
                                .small()
                                .weak(),
                            );
                        });
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical()
                            .id_salt("ams_aniso_setup_step0")
                            .max_height(350.0)
                            .show(ui, |ui| {
                                if self.draft.is_empty() {
                                    ui.add_space(16.0);
                                    ui.vertical_centered(|ui| {
                                        ui.label(
                                            RichText::new("No files added yet.")
                                                .strong(),
                                        );
                                        ui.label(
                                            RichText::new("Click \"Scan folder for working files…\" above to auto-detect AARM, AIRM, and AMS files, or add files one type at a time.")
                                                .weak()
                                                .small(),
                                        );
                                    });
                                    return;
                                }
                                for i in 0..self.draft.len() {
                                    let missing = validation.missing_files.contains(&i);
                                    ui.horizontal(|ui| {
                                        egui::ComboBox::from_id_salt(("aniso_setup_kind", i))
                                            .width(72.0)
                                            .selected_text(self.draft[i].kind.token())
                                            .show_ui(ui, |ui| {
                                                for k in Kind::ALL {
                                                    ui.selectable_value(&mut self.draft[i].kind, k, k.token());
                                                }
                                            });
                                        ui.add(
                                            egui::TextEdit::singleline(&mut self.draft[i].core)
                                                .desired_width(110.0)
                                                .hint_text("Specimen ID"),
                                        );
                                        let rel = display_link_path(&self.draft[i].path, Some(&base_dir));
                                        let lbl = RichText::new(rel).monospace().small();
                                        let lbl = if missing {
                                            lbl.color(Color32::from_rgb(239, 68, 68))
                                        } else {
                                            lbl
                                        };
                                        let avail = (ui.available_width() - 108.0).max(80.0);
                                        ui.add_sized(
                                            [avail, 18.0],
                                            egui::Label::new(lbl).truncate(),
                                        )
                                        .on_hover_text(self.draft[i].path.display().to_string());
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if ui.small_button("×").on_hover_text("Remove file").clicked() {
                                                remove_idx = Some(i);
                                            }
                                            if ui.small_button("Change…").on_hover_text("Choose a different file for this entry").clicked() {
                                                file_action = Some(SetupFileAction::ReplaceLink(i));
                                            }
                                        });
                                    });
                                }
                            });
                    }
                    1 => {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Scan more…").clicked() {
                                file_action = Some(SetupFileAction::Scan);
                            }
                            for kind in Kind::ALL {
                                if ui.button(format!("+ Add {}…", kind.token())).clicked() {
                                    file_action = Some(SetupFileAction::AddKind(kind));
                                }
                            }
                            if self.draft.len() > 4 {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if !self.setup_filter.is_empty() && ui.small_button("×").clicked() {
                                        self.setup_filter.clear();
                                    }
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.setup_filter)
                                            .hint_text("Filter specimens or files")
                                            .desired_width(185.0),
                                    );
                                });
                            }
                        });
                        if validation.has_errors() {
                            let msg = validation.summary.join(" · ");
                            ui.colored_label(
                                Color32::from_rgb(239, 68, 68),
                                RichText::new(format!("Fix before saving: {msg}")).small().strong(),
                            );
                        }

                        let q = self.setup_filter.trim().to_ascii_lowercase();
                        let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
                        for (i, link) in self.draft.iter().enumerate() {
                            let key = if link.core.trim().is_empty() {
                                "(missing ID)".to_string()
                            } else {
                                link.core.trim().to_ascii_uppercase()
                            };
                            if !q.is_empty()
                                && !key.to_ascii_lowercase().contains(&q)
                                && !link.path.to_string_lossy().to_ascii_lowercase().contains(&q)
                            {
                                continue;
                            }
                            groups.entry(key).or_default().push(i);
                        }

                        egui::ScrollArea::vertical()
                            .id_salt("ams_aniso_setup_groups")
                            .max_height(340.0)
                            .show(ui, |ui| {
                                if groups.is_empty() {
                                    ui.label(
                                        RichText::new("No matching specimens. Use Back or add files above.")
                                            .weak(),
                                    );
                                    return;
                                }
                                for (core, idxs) in groups {
                                    egui::Frame::group(ui.style())
                                        .fill(ui.visuals().extreme_bg_color)
                                        .stroke(Stroke::new(
                                            1.0,
                                            ui.visuals().widgets.noninteractive.bg_stroke.color,
                                        ))
                                        .corner_radius(CornerRadius::same(6))
                                        .inner_margin(Margin::same(6))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.strong(&core);
                                                for kind in Kind::ALL {
                                                    let n = idxs
                                                        .iter()
                                                        .filter(|&&i| self.draft[i].kind == kind)
                                                        .count();
                                                    let (bg, fg, txt) = if n == 1 {
                                                        let (b, f) = kind_pill_colors(kind, dark);
                                                        (b, f, format!("✓ {}", kind.token()))
                                                    } else if n > 1 {
                                                        (
                                                            Color32::from_rgb(0x6b, 0x1d, 0x1d),
                                                            Color32::from_rgb(0xfc, 0xa5, 0xa5),
                                                            format!("! {} (n={n})", kind.token()),
                                                        )
                                                    } else {
                                                        (
                                                            if dark {
                                                                Color32::from_rgb(0x23, 0x27, 0x30)
                                                            } else {
                                                                Color32::from_rgb(0xe5, 0xe7, 0xeb)
                                                            },
                                                            ui.visuals().weak_text_color(),
                                                            format!("— {}", kind.token()),
                                                        )
                                                    };
                                                    pill(ui, &txt, bg, fg);
                                                }
                                            });
                                            for kind in Kind::ALL {
                                                let matching: Vec<usize> = idxs
                                                    .iter()
                                                    .copied()
                                                    .filter(|&i| self.draft[i].kind == kind)
                                                    .collect();
                                                if matching.is_empty() {
                                                    ui.horizontal(|ui| {
                                                        let (b, f) = if dark {
                                                            (Color32::from_rgb(0x23, 0x27, 0x30), ui.visuals().weak_text_color())
                                                        } else {
                                                            (Color32::from_rgb(0xe5, 0xe7, 0xeb), ui.visuals().weak_text_color())
                                                        };
                                                        pill(ui, kind.token(), b, f);
                                                        ui.label(RichText::new("Not linked").weak().small().italics());
                                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                            if ui.small_button("Choose…").on_hover_text(format!("Choose a {} file for {core}", kind.token())).clicked() {
                                                                file_action = Some(SetupFileAction::PickSlot {
                                                                    core: core.clone(),
                                                                    kind,
                                                                });
                                                            }
                                                        });
                                                    });
                                                } else {
                                                    for i in matching {
                                                        let bad = validation.empty_cores.contains(&i)
                                                            || validation.duplicates.contains(&i)
                                                            || validation.missing_files.contains(&i);
                                                        ui.horizontal(|ui| {
                                                            let (pbg, pfg) = kind_pill_colors(self.draft[i].kind, dark);
                                                            pill(ui, self.draft[i].kind.token(), pbg, pfg);
                                                            ui.add(
                                                                egui::TextEdit::singleline(&mut self.draft[i].core)
                                                                    .desired_width(105.0)
                                                                    .hint_text("ID"),
                                                            );
                                                            let rel = display_link_path(
                                                                &self.draft[i].path,
                                                                Some(&base_dir),
                                                            );
                                                            let lbl = RichText::new(rel).monospace().small();
                                                            let lbl = if bad {
                                                                lbl.color(Color32::from_rgb(239, 68, 68))
                                                            } else {
                                                                lbl
                                                            };
                                                            let avail = (ui.available_width() - 108.0).max(80.0);
                                                            ui.add_sized(
                                                                [avail, 18.0],
                                                                egui::Label::new(lbl).truncate(),
                                                            )
                                                            .on_hover_text(self.draft[i].path.display().to_string());
                                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                                if ui.small_button("×").on_hover_text("Remove link").clicked() {
                                                                    remove_idx = Some(i);
                                                                }
                                                                if ui.small_button("Change…").on_hover_text(format!("Choose a different {} file for {core}", kind.token())).clicked() {
                                                                    file_action = Some(SetupFileAction::ReplaceLink(i));
                                                                }
                                                            });
                                                        });
                                                    }
                                                }
                                            }
                                        });
                                    ui.add_space(4.0);
                                }
                            });
                    }
                    _ => {
                        let dest_name = if self.editing {
                            self.project
                                .as_ref()
                                .map(|p| p.path.display().to_string())
                                .unwrap_or_else(|| suggested_project_filename(&self.draft))
                        } else {
                            suggested_project_filename(&self.draft)
                        };
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Project file:").strong());
                            ui.monospace(dest_name);
                        });
                        ui.label(
                            RichText::new(format!(
                                "Ready to link (n={}) specimen(s) across (n={}) file(s). Click Change… or Choose… below to adjust any file before saving.",
                                core_ids.len(),
                                self.draft.len()
                            ))
                            .small()
                            .weak(),
                        );
                        if validation.has_errors() {
                            let msg = validation.summary.join(" · ");
                            ui.colored_label(
                                Color32::from_rgb(239, 68, 68),
                                RichText::new(format!("Fix before saving: {msg}")).small().strong(),
                            );
                        }
                        ui.add_space(6.0);
                        egui::ScrollArea::both()
                            .id_salt("ams_aniso_setup_review_grid")
                            .max_height(315.0)
                            .show(ui, |ui| {
                                egui::Grid::new("ams_aniso_setup_final_grid")
                                    .striped(true)
                                    .spacing([12.0, 6.0])
                                    .show(ui, |ui| {
                                        ui.strong("Specimen");
                                        for kind in Kind::ALL {
                                            ui.strong(kind.token());
                                        }
                                        ui.end_row();
                                        for core in &core_ids {
                                            ui.strong(core);
                                            for kind in Kind::ALL {
                                                let slot_idx = self.draft.iter().position(|l| {
                                                    l.core.trim().eq_ignore_ascii_case(core) && l.kind == kind
                                                });
                                                ui.horizontal(|ui| {
                                                    if let Some(i) = slot_idx {
                                                        let fname = self.draft[i]
                                                            .path
                                                            .file_name()
                                                            .unwrap_or_default()
                                                            .to_string_lossy()
                                                            .to_string();
                                                        let bad = validation.missing_files.contains(&i)
                                                            || validation.duplicates.contains(&i);
                                                        let lbl = RichText::new(fname).monospace().small();
                                                        let lbl = if bad {
                                                            lbl.color(Color32::from_rgb(239, 68, 68))
                                                        } else {
                                                            lbl
                                                        };
                                                        ui.add_sized([120.0, 18.0], egui::Label::new(lbl).truncate())
                                                            .on_hover_text(self.draft[i].path.display().to_string());
                                                        if ui.small_button("Change…").on_hover_text(format!("Replace {} file for {core}", kind.token())).clicked() {
                                                            file_action = Some(SetupFileAction::ReplaceLink(i));
                                                        }
                                                    } else {
                                                        ui.label(RichText::new("—").weak());
                                                        if ui.small_button("Choose…").on_hover_text(format!("Assign a {} file for {core}", kind.token())).clicked() {
                                                            file_action = Some(SetupFileAction::PickSlot {
                                                                core: core.clone(),
                                                                kind,
                                                            });
                                                        }
                                                    }
                                                });
                                            }
                                            ui.end_row();
                                        }
                                    });
                            });
                    }
                }

                if let Some(i) = remove_idx {
                    self.draft.remove(i);
                }

                ui.separator();
                if !self.message.is_empty() {
                    ui.colored_label(
                        Color32::from_rgb(239, 68, 68),
                        RichText::new(&self.message).small(),
                    );
                }
                ui.horizontal(|ui| {
                    if self.setup_step > 0 && ui.button("← Back").clicked() {
                        self.setup_step -= 1;
                    }
                    if ui.button("Cancel").clicked() {
                        close_clicked = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.setup_step < 2 {
                            let next_label = if self.setup_step == 0 {
                                "Next: Assign & review →"
                            } else {
                                "Next: Save project →"
                            };
                            let next_enabled = if self.setup_step == 0 {
                                can_advance_step0
                            } else {
                                can_save
                            };
                            if ui
                                .add_enabled(next_enabled, egui::Button::new(next_label))
                                .clicked()
                            {
                                self.setup_step += 1;
                            }
                        } else if ui
                            .add_enabled(
                                can_save,
                                egui::Button::new(if self.editing {
                                    "Save project links"
                                } else {
                                    "Save project…"
                                }),
                            )
                            .clicked()
                        {
                            save_clicked = true;
                        }
                    });
                });
            });

        if let Some(act) = file_action {
            match act {
                SetupFileAction::Scan => {
                    if let Some(dir) = fdialog::FileDialog::new()
                        .set_title("Scan folder for working anisotropy files")
                        .set_directory(&base_dir)
                        .pick_folder()
                    {
                        self.scan_root = Some(dir.clone());
                        match scan_working_files(&dir) {
                            Ok(found) => {
                                let added = merge_scanned_links(&mut self.draft, found);
                                self.setup_status = format!("Added (n={added}) working file link(s).");
                                self.message.clear();
                            }
                            Err(e) => self.message = e,
                        }
                    }
                }
                SetupFileAction::AddKind(kind) => {
                    let ext = kind_file_extensions(kind);
                    if let Some(files) = fdialog::FileDialog::new()
                        .set_title(format!("Add {} file(s)", kind.token()))
                        .set_directory(&base_dir)
                        .add_filter(kind.token(), ext)
                        .pick_files()
                    {
                        let added = merge_scanned_links(
                            &mut self.draft,
                            files
                                .into_iter()
                                .map(|path| {
                                    let stem = path
                                        .file_stem()
                                        .unwrap_or_default()
                                        .to_string_lossy()
                                        .to_string();
                                    Link {
                                        core: airm::core_of(&stem).to_ascii_uppercase(),
                                        kind,
                                        path,
                                    }
                                })
                                .collect(),
                        );
                        self.setup_status = format!("Added (n={added}) {} file(s).", kind.token());
                    }
                }
                SetupFileAction::ReplaceLink(idx) => {
                    if let Some(link) = self.draft.get(idx) {
                        let kind = link.kind;
                        let ext = kind_file_extensions(kind);
                        let start_dir = link.path.parent().unwrap_or(&base_dir);
                        if let Some(path) = fdialog::FileDialog::new()
                            .set_title(format!("Change {} file for {}", kind.token(), link.core))
                            .set_directory(start_dir)
                            .add_filter(kind.token(), ext)
                            .pick_file()
                        {
                            self.replace_draft_link_file(idx, path);
                            self.setup_status = format!("Updated {} file.", kind.token());
                            self.message.clear();
                        }
                    }
                }
                SetupFileAction::PickSlot { core, kind } => {
                    let ext = kind_file_extensions(kind);
                    if let Some(path) = fdialog::FileDialog::new()
                        .set_title(format!("Choose {} file for {core}", kind.token()))
                        .set_directory(&base_dir)
                        .add_filter(kind.token(), ext)
                        .pick_file()
                    {
                        self.set_draft_slot_file(&core, kind, path);
                        self.setup_status = format!("Linked {} file for {core}.", kind.token());
                        self.message.clear();
                    }
                }
            }
        }
        if save_clicked {
            let links: Vec<Link> = self
                .draft
                .iter()
                .cloned()
                .map(|mut l| {
                    l.core = l.core.trim().to_ascii_uppercase();
                    l
                })
                .collect();
            let target = if self.editing {
                self.project.as_ref().map(|p| p.path.clone())
            } else {
                let suggested = suggested_project_filename(&links);
                fdialog::FileDialog::new()
                    .set_title("Save anisotropy project")
                    .set_directory(&base_dir)
                    .set_file_name(&suggested)
                    .add_filter("Anisotropy project", &["json"])
                    .save_file()
            };
            if let Some(path) = target {
                match AnisoProject::load(path, links) {
                    Ok(mut proj) => {
                        if self.editing {
                            proj.original = self.project.as_ref().and_then(|p| p.original.clone());
                        }
                        if let Err(e) = proj.save() {
                            self.message = e;
                        } else {
                            self.activate(proj);
                            open = false;
                        }
                    }
                    Err(e) => self.message = e,
                }
            }
        }
        if close_clicked {
            open = false;
        }
        self.setup = open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggested_filename_and_validation() {
        let links = vec![
            Link {
                core: "ER26PB002".into(),
                kind: Kind::Aarm,
                path: PathBuf::from("/tmp/missing_aarm.jr6"),
            },
            Link {
                core: "ER26PB002".into(),
                kind: Kind::Aarm,
                path: PathBuf::from("/tmp/missing_aarm2.jr6"),
            },
        ];
        assert_eq!(
            suggested_project_filename(&links),
            "ER26PB_anisotropy_rockmag_dependancy.json"
        );
        let v = validate_draft(&links);
        assert!(v.has_errors());
        assert_eq!(v.duplicates.len(), 2);
        assert_eq!(v.missing_files.len(), 2);
    }

    #[test]
    fn project_round_trip_with_relative_paths() {
        let dir = std::env::temp_dir().join(format!(
            "ams-aniso-proj-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let jr6 = dir.join("AB001_AIRM_use.jr6");
        let mut text = String::new();
        let k_true = [[3.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 1.0]];
        for pos in 1..=6u32 {
            let h = airm::position_dir(pos).unwrap();
            let m = ams_core::tensor::mat_vec(&k_true, h);
            text.push_str(&format!(
                "B12       U{pos:<6}  {:>7.3} {:>7.3} {:>7.3}  -2\n",
                m[0] * 100.0,
                m[1] * 100.0,
                m[2] * 100.0
            ));
        }
        std::fs::write(&jr6, text).unwrap();
        let proj_path = dir.join("AB_anisotropy_rockmag_dependancy.json");
        let proj = AnisoProject::load(
            proj_path.clone(),
            vec![Link {
                core: "AB001".into(),
                kind: Kind::Airm,
                path: jr6,
            }],
        )
        .unwrap();
        proj.save().unwrap();
        let reopened = AnisoProject::read(&proj_path).unwrap();
        assert_eq!(reopened.links.len(), 1);
        assert!(reopened.cubes["AB001"]["B12"].airm.is_some());
    }

    #[test]
    fn project_links_are_and_asc_for_all_anisotropy_kinds() {
        let dir = std::env::temp_dir().join(format!(
            "ams-aniso-are-asc-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        // Synthetic .are (64-byte header + 1 x 64-byte record)
        let mut are = vec![b' '; 64];
        are[0] = 3;
        are[1] = 0;
        are[48..60].copy_from_slice(b"6  0  6  0  ");
        let mut rec = vec![0u8; 64];
        rec[..12].fill(b' ');
        rec[..3].copy_from_slice(b"A01");
        rec[16..20].copy_from_slice(&200.0f32.to_le_bytes());
        // (nn, ee, dd, ne, ed, nd) -> K1 strictly along North (Dec=0, Inc=0)
        for (i, v) in [1.3f32, 1.0, 0.7, 0.0, 0.0, 0.0].iter().enumerate() {
            rec[20 + 4 * i..24 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        are.extend(rec);
        let are_path = dir.join("ZZ01_AARM_use.are");
        std::fs::write(&are_path, are).unwrap();

        let asc_text = "\
A01              ANISOTROPY OF SUSCEPTIBILITY    Program Safyr7
********
Azi     0      O.P. :   6   0   6   0                 Nom. vol. 10.00
Dip     0      Demag. fac. :  NO   Holder  0.00E+00   Act. vol. 10.00
  Field         Mean      Standard              Tests for anisotropy
  [A/m]         susc.     err. [%]             F        F12        F23
 400 F1       1.000E-03    0.0500            120.5       12.3       18.4
          Normed principal                     95% confidence angles
          susceptibilities                   E12        E23        E13
   1.2000      1.0000      0.8000            0.4        0.3        0.2
+- 0.0010      0.0010      0.0010
                  Principal directions             Normed tensor
Specimen  D          0      90       0        1.2000   1.0000   0.8000
system    I          0       0      90        0.0000   0.0000   0.0000
";
        let asc_airm = dir.join("ZZ01_AIRM_use.asc");
        let asc_ams = dir.join("ZZ01_AMS_use.asc");
        std::fs::write(&asc_airm, asc_text).unwrap();
        std::fs::write(&asc_ams, asc_text).unwrap();

        // File extension pickers must include .are and .asc
        assert!(kind_file_extensions(Kind::Aarm).contains(&"are"));
        assert!(kind_file_extensions(Kind::Aarm).contains(&"asc"));
        assert!(kind_file_extensions(Kind::Airm).contains(&"are"));
        assert!(kind_file_extensions(Kind::Airm).contains(&"asc"));
        assert!(kind_file_extensions(Kind::Ams).contains(&"asc"));
        assert!(kind_file_extensions(Kind::Ams).contains(&"are"));

        let proj_path = dir.join("ZZ_anisotropy_rockmag_dependancy.json");
        let proj = AnisoProject::load(
            proj_path.clone(),
            vec![
                Link { core: "ZZ01".into(), kind: Kind::Aarm, path: are_path },
                Link { core: "ZZ01".into(), kind: Kind::Airm, path: asc_airm },
                Link { core: "ZZ01".into(), kind: Kind::Ams, path: asc_ams },
            ],
        )
        .unwrap();
        let cube = &proj.cubes["ZZ01"]["A01"];
        let aarm = cube.aarm.as_ref().expect("AARM loaded from .are");
        assert!(cube.airm.is_some(), "AIRM loaded from .asc");
        assert!(cube.ams.is_some(), "AMS loaded from .asc");
        // Verify NED coordinate frame: K1 must lie along North [1, 0, 0]
        assert!(aarm.vecs[0][0].abs() > 0.99, "K1 vector should be North: {:?}", aarm.vecs[0]);
        assert!((aarm.mean - 200e-6).abs() < 1e-8, "Km should scale from 1e-6: {}", aarm.mean);

        proj.save().unwrap();
        let reopened = AnisoProject::read(&proj_path).unwrap();
        assert_eq!(reopened.links.len(), 3);
    }

    #[test]
    fn ams_extra_specimens_stay_visible_when_aarm_and_airm_toggled_off() {
        let mut st = AnisoProjectState::default();
        st.activate(AnisoProject {
            path: PathBuf::from("ER_anisotropy_rockmag_dependancy.json"),
            ..Default::default()
        });
        st.project.as_mut().unwrap().cubes.insert("ER26PB002".into(), BTreeMap::new());
        st.sync_ams_set(&[
            PathBuf::from("/data/ER26PB001_use.ams"),
            PathBuf::from("/data/ER26PB003_use.ams"),
        ]);
        st.show = [false, false, true];
        assert_eq!(
            st.core_list(),
            vec!["ER26PB001", "ER26PB002", "ER26PB003"],
            "all specimens must remain listed regardless of AARM/AIRM toggles"
        );
    }

    #[test]
    fn setup_wizard_renders_all_three_steps_and_supports_file_changes_at_every_step() {
        let dir = std::env::temp_dir().join(format!(
            "ams-setup-wizard-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let a1 = dir.join("ER001_AARM_a.jr6");
        let a2 = dir.join("ER001_AARM_b.jr6");
        let i1 = dir.join("ER001_AIRM_a.jr6");
        std::fs::write(&a1, "").unwrap();
        std::fs::write(&a2, "").unwrap();
        std::fs::write(&i1, "").unwrap();

        let mut st = AnisoProjectState::default();
        st.setup = true;
        st.draft = vec![Link {
            core: "ER001".into(),
            kind: Kind::Aarm,
            path: a1,
        }];
        st.replace_draft_link_file(0, a2.clone());
        assert_eq!(st.draft[0].path, a2);
        st.set_draft_slot_file("ER001", Kind::Airm, i1.clone());
        assert_eq!(st.draft.len(), 2);
        assert_eq!(st.draft[1].path, i1);

        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 720.0));
        for step in 0..3 {
            st.setup_step = step;
            let mut texts = Vec::new();
            for _ in 0..2 {
                let mut out = ctx.run_ui(
                    egui::RawInput { screen_rect: Some(screen), ..Default::default() },
                    |ui| {
                        st.setup_window(ui.ctx(), &dir);
                    },
                );
                out.textures_delta.clear();
                texts = out
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
                        _ => None,
                    })
                    .collect();
            }
            assert!(
                texts.iter().any(|t| t.contains("Step ") && t.contains("of 3")),
                "step {step}: guidance header must be visible"
            );
            assert!(
                texts.iter().any(|t| t == "Change…"),
                "step {step}: must allow changing existing files directly"
            );
            if step >= 1 {
                assert!(
                    texts.iter().any(|t| t == "Choose…"),
                    "step {step}: must allow choosing files for unlinked types"
                );
            }
        }
    }
}
