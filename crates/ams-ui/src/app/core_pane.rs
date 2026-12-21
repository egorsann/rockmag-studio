//! View > Enable core viewer: a pane above the plots with the cube photos on the core. After the option is ticked a
//! window asks for the folder; the photos are searched for below it, however many folders down they are (a folder whose
//! name contains a string, `cube_crops` by default, with cube photos `<ID>_<letter><slice>.png` in it). The photos are
//! decoded into memory by background threads and appear in their places as they arrive; nothing is written to disk.

use super::core_links::{self, Link};
use ams_core::depjson;
use super::{class_color, info_icon, param_info, tools_ui, App, PARAM_GROUPS, W_COREVIEW};
use crate::core_view::{self, Cube};
use ams_core::params::{param_class, N_PARAMS, PARAM_LABELS};
use egui::{Align, Color32, ColorImage, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// Longest side of a decoded photo in memory; the crops are about 1000 px.
const TEX_PX: u32 = 256;
const DEFAULT_NEEDLE: &str = "cube_crops";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DirSource {
    Ams,
    Aarm,
    Airm,
}

/// Direction layers for the Core viewer (`cm_dir_*`), appended after the hyperspectral layers.
/// `(key, menu label, is_k3, is_geographic, source)`
pub(super) const DIR_LAYERS: [(&str, &str, bool, bool, DirSource); 12] = [
    ("cm_dir_spec_bev", "Bird's-eye K1 (photo view)", false, false, DirSource::Ams),
    ("cm_dir_spec_bev_k3", "Bird's-eye K3 (photo view)", true, false, DirSource::Ams),
    ("cm_dir_geo", "Geographic K1", false, true, DirSource::Ams),
    ("cm_dir_geo_k3", "Geographic K3", true, true, DirSource::Ams),
    ("cm_dir_aarm_spec_bev", "AARM — Bird's-eye K1 (photo view)", false, false, DirSource::Aarm),
    ("cm_dir_aarm_spec_bev_k3", "AARM — Bird's-eye K3 (photo view)", true, false, DirSource::Aarm),
    ("cm_dir_aarm_geo", "AARM — Geographic K1", false, true, DirSource::Aarm),
    ("cm_dir_aarm_geo_k3", "AARM — Geographic K3", true, true, DirSource::Aarm),
    ("cm_dir_airm_spec_bev", "AIRM — Bird's-eye K1 (photo view)", false, false, DirSource::Airm),
    ("cm_dir_airm_spec_bev_k3", "AIRM — Bird's-eye K3 (photo view)", true, false, DirSource::Airm),
    ("cm_dir_airm_geo", "AIRM — Geographic K1", false, true, DirSource::Airm),
    ("cm_dir_airm_geo_k3", "AIRM — Geographic K3", true, true, DirSource::Airm),
];

/// A folder with cube photos found below the folder the user pointed at.
#[derive(Clone)]
pub(super) struct Found {
    pub dir: PathBuf,
    /// Path below the search folder.
    pub rel: String,
    /// Cube photos in it.
    pub n: usize,
    /// The specimen id the photos are named after (the part before `_<letter><slice>`), when they agree.
    pub id: String,
}

type ScanResult = (Vec<Found>, Vec<Found>, Option<String>);

/// A specimen of the file tree in the table of the window.
pub(super) struct CvRow {
    path: PathBuf,
    id: String,
    /// Ticked: part of the linking; unticked rows are grayed out and left alone.
    on: bool,
    /// Indexes into `CoreViewState.list`, the closest folder first.
    cands: Vec<usize>,
    /// The closest folder is sure enough to be filled in by the automatic matching.
    top_ok: bool,
    /// What the user chose in the row (`Some(None)` = no link); `None` = not touched.
    manual: Option<Option<PathBuf>>,
    /// The folder of the saved link, when it exists on this machine.
    saved: Option<PathBuf>,
}

pub(super) struct CoreViewState {
    pub on: bool,
    /// The folder the search starts in (what the user picked), and the string the cube folder's name contains.
    pub root: Option<PathBuf>,
    pub needle: String,
    /// The cube photo folder in use.
    pub dir: Option<PathBuf>,
    pub cubes: Vec<Cube>,
    photos: BTreeMap<(u32, char), PathBuf>,
    textures: HashMap<(u32, char), TextureHandle>,
    pub view: core_view::View,
    specimen: String,
    /// The file the cubes were laid out for, and its number of records (a change redoes the layout).
    for_file: Option<(PathBuf, usize)>,
    rx: Option<Receiver<((u32, char), ColorImage)>>,
    total: usize,
    loaded: usize,
    // the window
    pub win: bool,
    scan: Option<Receiver<ScanResult>>,
    /// The search was started without the window (a new specimen): pick the best folder when it ends.
    auto: bool,
    found: Vec<Found>,
    by_content: Vec<Found>,
    suggestion: Option<String>,
    /// The folders offered in the table (the named ones, else every folder with photos, plus the saved links), the
    /// rows of the table, and whether `list` holds every folder with photos rather than the ones named by the string.
    list: Vec<Found>,
    from_content: bool,
    rows: Vec<CvRow>,
    rows_stale: bool,
    /// Match every specimen of the file tree at once (off: only the selected ones).
    pub fit_all: bool,
    /// The window has been opened on its own once this session (it is not opened again for every specimen without a
    /// link; the pane then just says so).
    pub nagged: bool,
    /// A saved link was seen this session (a cancelled window then leaves the viewer on).
    pub had_link: bool,
    /// Links kept by the first version in the preferences folder (`core_links.json`); moved into the specimen's own
    /// dependency file when a specimen uses one.
    pub legacy_links: BTreeMap<String, PathBuf>,
    /// The file the automatic link / search was last tried for (so a missing link does not retry every frame).
    tried: Option<PathBuf>,
    pub note: String,
    /// Height of the pane as a fraction of the plot area.
    pub frac: f32,
    pub export: bool,
    /// What the pointer was over last (the pane's title).
    pub hover: String,
    /// Where the pane was drawn this frame (`Rect::NOTHING` when it is off).
    pub rect: Rect,
    /// The hyperspectral parameters of the AMS dashboard code (read in the background the first time one is wanted).
    pub hy: Option<Arc<crate::hyper::Hyper>>,
    hy_rx: Option<Receiver<Result<crate::hyper::Hyper, String>>>,
    /// Why the hyperspectral parameters are not available (empty when they are, or not asked for yet).
    pub hy_err: String,
    /// What the cubes show: 0 = the photos, k = the k-th hyperspectral parameter; and the key of that parameter (kept in the
    /// preferences; empty = photos).
    pub mode: usize,
    pub mode_key: String,
    /// A mode step asked for before the parameters were read (applied when they arrive).
    hy_step: i32,
    hy_faces: HashMap<(String, usize), Arc<HashMap<(u32, char), crate::hyper::Faces>>>,
    /// One value per cube for a hyperspectral parameter (specimen, key), for the colour-coding of the plots; kept until
    /// the parameters are read again. A cell, because the plot panes only borrow the program.
    hy_cube: std::sync::Mutex<HashMap<(String, String), Arc<HashMap<(u32, char), f64>>>>,
}

impl Default for CoreViewState {
    fn default() -> Self {
        CoreViewState {
            on: false,
            root: None,
            needle: DEFAULT_NEEDLE.to_string(),
            dir: None,
            cubes: vec![],
            photos: BTreeMap::new(),
            textures: HashMap::new(),
            view: core_view::View::default(),
            specimen: String::new(),
            for_file: None,
            rx: None,
            total: 0,
            loaded: 0,
            win: false,
            scan: None,
            auto: false,
            found: vec![],
            by_content: vec![],
            suggestion: None,
            list: vec![],
            from_content: false,
            rows: vec![],
            rows_stale: false,
            fit_all: false,
            nagged: false,
            had_link: false,
            legacy_links: BTreeMap::new(),
            tried: None,
            note: String::new(),
            hy: None,
            hy_rx: None,
            hy_err: String::new(),
            mode: 0,
            mode_key: String::new(),
            hy_step: 0,
            hy_faces: HashMap::new(),
            hy_cube: Default::default(),
            frac: 0.28,
            export: true,
            hover: String::new(),
            rect: Rect::NOTHING,
        }
    }
}

/// `(letter, slice)` of a photo name like `DC26AB002_A12` (the stem), with the part before it.
fn parse_photo(stem: &str) -> Option<(String, char, u32)> {
    let (id, tail) = stem.rsplit_once('_')?;
    let mut ch = tail.chars();
    let letter = ch.next()?.to_ascii_uppercase();
    let digits: String = ch.collect();
    if !matches!(letter, 'A'..='D') || digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((id.to_string(), letter, digits.parse().ok()?))
}

/// The photo formats that are read, in the order that is preferred when one cube has the same photo in several.
/// HEIC / HEIF is not among them (it needs the libheif C library); convert those photos to PNG or JPG first.
const PHOTO_EXT: [&str; 5] = ["png", "tif", "tiff", "jpg", "jpeg"];

/// Position of the file's extension in `PHOTO_EXT`, `None` when it is not a readable photo format.
fn photo_rank(p: &Path) -> Option<usize> {
    let x = p.extension()?.to_string_lossy().to_lowercase();
    PHOTO_EXT.iter().position(|e| *e == x)
}

/// Decodes a photo, turned upright by its EXIF orientation (phone / camera JPEGs and TIFFs carry one).
fn open_photo(path: &Path) -> Option<image::DynamicImage> {
    let mut dec = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.into_decoder().ok()?;
    let orient = image::ImageDecoder::orientation(&mut dec).unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(dec).ok()?;
    img.apply_orientation(orient);
    Some(img)
}

/// The cube photos directly in `dir`: (specimen id, letter, slice, path).
fn photos_in(dir: &Path) -> Vec<(String, char, u32, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    // one photo per cube: when the same cube exists in several formats the preferred format wins
    let mut best: HashMap<(String, char, u32), (usize, PathBuf)> = HashMap::new();
    for e in rd.filter_map(|e| e.ok()) {
        let p = e.path();
        let Some(rank) = photo_rank(&p).filter(|_| p.is_file()) else { continue };
        let Some((id, l, s)) = p.file_stem().and_then(|s| parse_photo(&s.to_string_lossy())) else { continue };
        let slot = best.entry((id.to_uppercase(), l, s)).or_insert((rank, p.clone()));
        if rank < slot.0 || (rank == slot.0 && p < slot.1) {
            *slot = (rank, p);
        }
    }
    let mut out: Vec<_> = best.into_iter().map(|((_, l, s), (_, p))| (p.file_stem().and_then(|f| parse_photo(&f.to_string_lossy())).map(|x| x.0).unwrap_or_default(), l, s, p)).collect();
    out.sort_by(|a, b| a.3.cmp(&b.3));
    out
}

/// A photo folder for specimen `id` derived from its siblings' links. The specimens of one project keep their photos at
/// the same place relative to their files, with their own id in the names (`.../DC26AB002_stitch/DC26AB002_cube_crops`
/// -> `.../DC26AB003_stitch/DC26AB003_cube_crops`). `siblings` are (specimen id, linked folder) pairs. Only a folder that
/// exists now and holds photos named after `id` is returned, so nothing is guessed and it needs no search folder.
fn infer_from_siblings(id: &str, siblings: &[(String, PathBuf)]) -> Option<PathBuf> {
    if id.is_empty() {
        return None;
    }
    for (sid, sdir) in siblings {
        if sid.is_empty() || sid.eq_ignore_ascii_case(id) {
            continue;
        }
        let cand: PathBuf = sdir
            .components()
            .map(|c| match c {
                std::path::Component::Normal(n) => PathBuf::from(n.to_string_lossy().replace(sid.as_str(), id)),
                other => PathBuf::from(other.as_os_str()),
            })
            .collect();
        if cand != *sdir && cand.is_dir() && photos_in(&cand).iter().any(|p| p.0.eq_ignore_ascii_case(id)) {
            return Some(cand);
        }
    }
    None
}

fn most_common(ids: impl Iterator<Item = String>) -> String {
    let mut c: HashMap<String, usize> = HashMap::new();
    for i in ids {
        *c.entry(i).or_default() += 1;
    }
    c.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).map(|x| x.0).unwrap_or_default()
}

/// Walks below `root` (any depth up to 14, hidden folders skipped). Returns the folders whose name contains `needle`
/// and that hold cube photos, every folder that holds at least three cube photos, and a string to suggest when no
/// name contains `needle`: what the names of those folders have in common once the specimen id is taken off.
fn scan(root: &Path, needle: &str) -> ScanResult {
    let needle = needle.trim().to_lowercase();
    let (mut named, mut content) = (vec![], vec![]);
    let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
    let mut visited = 0usize;
    while let Some((dir, depth)) = stack.pop() {
        visited += 1;
        if visited > 60_000 {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut ids: Vec<String> = vec![];
        let mut cubes: HashSet<(String, char, u32)> = HashSet::new();
        for e in rd.filter_map(|e| e.ok()) {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if !name.starts_with('.') && depth < 14 {
                    stack.push((p, depth + 1));
                }
            } else if photo_rank(&p).is_some() {
                if let Some((id, l, s)) = p.file_stem().and_then(|s| parse_photo(&s.to_string_lossy())) {
                    if cubes.insert((id.to_uppercase(), l, s)) {
                        ids.push(id);
                    }
                }
            }
        }
        let n = cubes.len();
        if n >= 1 {
            let rel = dir.strip_prefix(root).map(|r| r.display().to_string()).ok().filter(|s| !s.is_empty()).unwrap_or_else(|| ".".into());
            let f = Found { dir: dir.clone(), rel, n, id: most_common(ids.into_iter()) };
            let dir_name = dir.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            if !needle.is_empty() && dir_name.contains(&needle) {
                named.push(f.clone());
            }
            if n >= 3 {
                content.push(f);
            }
        }
    }
    named.sort_by(|a, b| a.rel.cmp(&b.rel));
    content.sort_by(|a, b| a.rel.cmp(&b.rel));
    // a string to suggest: the folder names without the specimen id in front of them
    let mut stripped: Vec<String> = vec![];
    for f in &content {
        let name = f.dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let s = name.strip_prefix(&f.id).unwrap_or(&name).trim_start_matches('_').to_string();
        if !s.is_empty() {
            stripped.push(s);
        }
    }
    let suggestion = if stripped.is_empty() { None } else { Some(most_common(stripped.into_iter())) };
    (named, content, suggestion)
}

/// The specimen id of a file: its name up to the first `_` (`DC26AB002_use.ams` -> `DC26AB002`).
pub(super) fn spec_id(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    stem.split('_').next().unwrap_or("").to_string()
}



fn trailing_number(s: &str) -> Option<(String, i64)> {
    let digits: String = s.chars().rev().take_while(|c| c.is_ascii_digit()).collect::<String>().chars().rev().collect();
    if digits.is_empty() {
        return None;
    }
    Some((s[..s.len() - digits.len()].to_string(), digits.parse().ok()?))
}

fn folder_name(f: &Found) -> String {
    f.dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| f.rel.clone())
}

/// How close a cube folder is to a specimen: photos named after it, its id in the folder name or path, then the
/// shared start of the ids and the distance of their trailing numbers (DC26AB003 is closer to DC26AB002 than DC26AB012).
fn score(id: &str, f: &Found) -> i64 {
    let (a, b) = (id.to_lowercase(), f.id.to_lowercase());
    let mut s = 0i64;
    if !a.is_empty() {
        if a == b {
            s += 10_000;
        } else {
            s += a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count() as i64 * 100;
            if let (Some((ha, na)), Some((hb, nb))) = (trailing_number(&a), trailing_number(&b)) {
                if ha == hb {
                    s += 500 - (na - nb).abs().min(400);
                }
            }
        }
        if folder_name(f).to_lowercase().contains(&a) {
            s += 3_000;
        } else if f.rel.to_lowercase().contains(&a) {
            s += 1_500;
        }
    }
    s
}

/// Indexes of `list`, the folder closest to the specimen first.
fn rank(id: &str, list: &[Found]) -> Vec<usize> {
    let mut v: Vec<usize> = (0..list.len()).collect();
    v.sort_by(|&x, &y| score(id, &list[y]).cmp(&score(id, &list[x])).then_with(|| list[x].rel.cmp(&list[y].rel)));
    v
}

/// Photos named after the specimen, or its id in the folder name: sure enough for the automatic matching.
fn confident(id: &str, f: &Found) -> bool {
    !id.is_empty() && (f.id.eq_ignore_ascii_case(id) || folder_name(f).to_lowercase().contains(&id.to_lowercase()))
}

/// The folder a row ends up with: what the user chose, else the saved link, else (when the row is part of the
/// automatic matching) the closest folder if it is sure enough.
fn row_pick(row: &CvRow, list: &[Found], eligible: bool) -> Option<usize> {
    let dir = match &row.manual {
        Some(m) => m.clone(),
        None => row.saved.clone().or_else(|| if eligible && row.top_ok { row.cands.first().map(|&k| list[k].dir.clone()) } else { None }),
    };
    dir.and_then(|d| list.iter().position(|f| f.dir == d))
}

pub(super) fn link_symbol(ui: &mut Ui, linked: bool) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(36.0, 22.0), Sense::hover());
    let col = if linked { Color32::from_rgb(52, 130, 230) } else { ui.visuals().weak_text_color().gamma_multiply(0.7) };
    let (w, h) = (16.0, 10.0);
    // two chain links: joined when there is a link, apart when there is none
    let off = if linked { 5.0 } else { 10.0 };
    for dx in [-off, off] {
        ui.painter().rect_stroke(Rect::from_center_size(Pos2::new(r.center().x + dx, r.center().y), Vec2::new(w, h)), 5.0, Stroke::new(2.2, col), StrokeKind::Inside);
    }
}


impl App {
    /// Starts the search for the cube folder below the saved root (in the background).
    fn cv_start_scan(&mut self, auto: bool) {
        let Some(root) = self.cv.root.clone() else { return };
        let needle = self.cv.needle.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(scan(&root, &needle));
        });
        self.cv.scan = Some(rx);
        self.cv.auto = auto;
        self.cv.found.clear();
        self.cv.by_content.clear();
        self.cv.suggestion = None;
    }

    pub(super) fn cv_open_id(&self) -> String {
        self.doc.as_ref().filter(|d| !d.synthetic).map(|d| spec_id(&d.path)).unwrap_or_default()
    }

    /// What the colour-coding settings need to offer the hyperspectral parameters: their keys, labels and short labels
    /// (empty until they are read) and why there are none (reading, or not found).
    pub(super) fn hy_ui(&self) -> super::HyUi {
        let rows = self.cv.hy.as_ref().map(|h| h.rows.iter().map(|r| (r.key.clone(), r.label.clone(), r.short.clone())).collect()).unwrap_or_default();
        let status = if self.cv.hy_rx.is_some() { "reading the hyperspectral parameters ...".to_string() } else { self.cv.hy_err.clone() };
        let has_iv = self.alt.as_ref().map_or(false, |a| a.1.is_some());
        let dev_note = if self.doc.is_some() { format!("K1 {}; K3 {}.", super::deviation::describe(self.dev_kind[0], has_iv), super::deviation::describe(self.dev_kind[1], has_iv)) } else { String::new() };
        super::HyUi { rows, status, dev_note }
    }

    /// The value of the hyperspectral parameter chosen in `cfg` for every record of the open file (by the record's index),
    /// for colouring the points: the value of the record's cube (see `Hyper::cube_values`). `None` when `cfg` does not
    /// use one, the parameters are not read yet, or the file is not one of the specimens of the table.
    pub(super) fn hy_values(&self, cfg: &crate::plots::ColorCfg) -> Option<Arc<HashMap<usize, f64>>> {
        if !cfg.hyper_on() {
            return None;
        }
        let h = self.cv.hy.as_ref()?;
        let row = h.rows.iter().position(|r| r.key == cfg.hy_key)?;
        let d = self.doc.as_ref().filter(|d| !d.synthetic)?;
        let specimen = spec_id(&d.path);
        let cubes = self.cv.hy_cube.lock().unwrap().entry((specimen.clone(), cfg.hy_key.clone())).or_insert_with(|| Arc::new(h.cube_values(&specimen, row))).clone();
        let mut out = HashMap::new();
        for (i, s) in d.specs.iter().enumerate() {
            let letter = s.name.trim().chars().next().unwrap_or('A').to_ascii_uppercase();
            if let Some(v) = ams_core::core::slice_of(&s.name).and_then(|sl| cubes.get(&(sl, letter))) {
                out.insert(i, *v);
            }
        }
        Some(Arc::new(out))
    }

    /// The photo folder linked to a specimen file: from the `core_viewer` section of its dependency file, else from the
    /// older list in the preferences folder (which is then written into the dependency file).
    fn cv_saved_dir(&self, file: &Path) -> Option<PathBuf> {
        let json = depjson::for_source(file);
        let jdir = json.parent()?;
        match core_links::read(&json) {
            Some(l) => l.resolve(jdir),
            None => {
                let d = self.cv.legacy_links.get(&spec_id(file))?.clone();
                if !d.is_dir() {
                    return None;
                }
                let _ = core_links::write(&json, Some(&Link::new(&d, jdir)));
                Some(d)
            }
        }
    }

    /// Stores (`Some`) or removes (`None`) the link of a specimen file in its dependency file (the `_geo` folder next
    /// to the specimen's files is made when needed); nothing is written when it is the same already.
    fn cv_store_link(&mut self, file: &Path, dir: Option<&Path>) {
        let json = depjson::for_source(file);
        let jdir = json.parent().unwrap_or(Path::new(".")).to_path_buf();
        let new = dir.map(|d| Link::new(d, &jdir));
        if core_links::read(&json) == new {
            return;
        }
        let _ = core_links::write(&json, new.as_ref());
        self.cv.had_link |= new.is_some();
    }

    /// The window with the table, searching at once when a folder is known.
    pub(super) fn cv_open_window(&mut self) {
        self.cv.win = true;
        self.open_win(W_COREVIEW);
        self.cv.rows_stale = true;
        if self.cv.root.is_none() {
            // start where the open file is: its folder and up
            self.cv.root = self.doc.as_ref().filter(|d| !d.synthetic).and_then(|d| d.path.parent().map(|p| p.to_path_buf()));
        }
        self.cv_start_scan(false);
    }

    /// The window was cancelled or closed: when no link exists at all and nothing is shown, the viewer stays off.
    pub(super) fn cv_dismiss(&mut self) {
        self.cv.win = false;
        if self.cv.dir.is_none() && !self.cv.had_link {
            self.cv.on = false;
        }
    }

    /// View > Enable core viewer: the open specimen's saved link is used when there is one, else the window asks.
    pub(super) fn cv_toggle(&mut self) {
        if self.cv.on {
            self.cv.on = false;
            self.cv.textures.clear();
            self.cv.rx = None;
            self.cv.win = false;
            self.cv.tried = None;
            self.save_state();
            return;
        }
        self.cv.on = true;
        self.cv.note.clear();
        self.cv.tried = self.doc.as_ref().filter(|d| !d.synthetic).map(|d| d.path.clone());
        self.cv.for_file = None;
        if !self.cv_try_link() {
            self.cv.dir = None;
            self.cv_open_window();
        }
        self.save_state();
    }

    /// View > Enable core viewer: always the window with the table; the saved link of the open file shows behind it.
    pub(super) fn cv_enable(&mut self) {
        self.cv.on = true;
        self.cv.note.clear();
        self.cv.tried = self.doc.as_ref().filter(|d| !d.synthetic).map(|d| d.path.clone());
        // hiding the viewer drops the decoded photos: they are read again from the saved link
        if self.cv.dir.is_none() || self.cv.textures.is_empty() {
            self.cv_try_link();
        }
        self.cv_open_window();
        self.save_state();
    }

    /// The open file already has a link to its cube photos (the View menu then offers the tick box).
    pub(super) fn cv_current_has_link(&self) -> bool {
        let Some(d) = self.doc.as_ref().filter(|d| !d.synthetic) else { return false };
        core_links::read(&depjson::for_source(&d.path)).is_some() || self.cv.legacy_links.contains_key(&spec_id(&d.path))
    }

    /// Loads the photos of the open specimen from its saved link; false when there is none (or its folder is gone).
    fn cv_try_link(&mut self) -> bool {
        let Some(file) = self.doc.as_ref().filter(|d| !d.synthetic).map(|d| d.path.clone()) else { return false };
        let dir = match self.cv_saved_dir(&file) {
            Some(d) => d,
            None => {
                // no link yet: look straight at the place the sibling specimens keep their photos (no search needed)
                let Some(d) = self.cv_inferred_dir(&file) else { return false };
                self.cv_store_link(&file, Some(&d));
                d
            }
        };
        self.cv.had_link = true;
        self.cv_load(dir);
        true
    }

    /// The folder a specimen without a link would have if it were kept like its siblings (see `infer_from_siblings`),
    /// checked on disk right now.
    fn cv_inferred_dir(&self, file: &Path) -> Option<PathBuf> {
        let mut sib: Vec<(String, PathBuf)> = vec![];
        for p in self.cv_files().iter().chain(std::iter::once(&file.to_path_buf())) {
            if let Some(d) = self.cv_saved_dir(p) {
                sib.push((spec_id(p), d));
            }
        }
        sib.extend(self.cv.legacy_links.iter().filter(|(_, d)| d.is_dir()).map(|(i, d)| (i.clone(), d.clone())));
        infer_from_siblings(&spec_id(file), &sib)
    }

    /// No photos for the open specimen: the pane shows its cubes as empty places.
    fn cv_clear_photos(&mut self) {
        self.cv.photos.clear();
        self.cv.textures.clear();
        self.cv.rx = None;
        self.cv.total = 0;
        self.cv.loaded = 0;
        self.cv.dir = None;
        self.cv.specimen = self.cv_open_id();
    }

    /// The specimens (their main files) of the file tree, else the open file.
    pub(super) fn cv_files(&self) -> Vec<PathBuf> {
        let v = self.tree_specimen_files();
        if !v.is_empty() {
            return v;
        }
        // no folder of specimens opened (a file or several were opened with Open Data File): the specimens are the ones the
        // open file's own folder holds, told apart by their IDs, so the GIS map and the core viewer show all of them
        if let Some(d) = self.doc.as_ref().filter(|d| !d.synthetic) {
            let v = self.folder_specimen_files(&d.path);
            if v.len() > 1 {
                return v;
            }
            return vec![d.path.clone()];
        }
        vec![]
    }

    /// The main files of the specimens that share the folder of `file` (see `ams_core::specset`), remembered for a few seconds.
    fn folder_specimen_files(&self, file: &Path) -> Vec<PathBuf> {
        use std::sync::Mutex;
        use std::time::{Duration, Instant};
        type Cache = HashMap<PathBuf, (Instant, Vec<PathBuf>)>;
        static CACHE: Mutex<Option<Cache>> = Mutex::new(None);
        let Some(dir) = file.parent().map(|d| d.to_path_buf()) else { return vec![] };
        let leaf = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if ams_core::specset::is_result_folder(&leaf) {
            return vec![];
        }
        if let Ok(mut g) = CACHE.lock() {
            if let Some((t, v)) = g.get_or_insert_with(HashMap::new).get(&dir) {
                if t.elapsed() < Duration::from_secs(3) {
                    return v.clone();
                }
            }
        }
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .map(|rd| rd.filter_map(|e| e.ok()).filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| ams_core::specset::Kind::Ams.has(n)).collect())
            .unwrap_or_default();
        names.sort_by_key(|n| n.to_lowercase());
        let raw = ams_core::specset::RawScan { dirs: vec![(dir.clone(), names)] };
        let built = self.set_opts.build(&dir, &raw);
        let out = if built.folders.len() < 2 {
            vec![]
        } else {
            let det = ams_core::specset::detect(&built.folders, Some(&self.last_ident));
            let picks = ams_core::specset::matches(&built.folders, &det.ident.unwrap_or_default());
            built.folders.iter().zip(&picks).filter_map(|(f, p)| p.file().map(|m| f.dir.join(&f.files[m]))).collect()
        };
        if let Ok(mut g) = CACHE.lock() {
            g.get_or_insert_with(HashMap::new).insert(dir, (Instant::now(), out.clone()));
        }
        out
    }

    /// The specimens the automatic matching works for when not every one is fitted at once.
    fn cv_selection(&self) -> Vec<PathBuf> {
        if !self.tree_sel.is_empty() {
            return self.tree_sel.clone();
        }
        self.doc.as_ref().filter(|d| !d.synthetic).map(|d| vec![d.path.clone()]).unwrap_or_default()
    }

    /// The folders offered (found ones plus the saved links of the specimens) and the table rows, closest folder first.
    fn cv_rebuild(&mut self) {
        let files = self.cv_files();
        let root = self.cv.root.clone();
        let mut list = if self.cv.found.is_empty() { self.cv.by_content.clone() } else { self.cv.found.clone() };
        self.cv.from_content = self.cv.found.is_empty();
        let mut saved: Vec<Option<PathBuf>> = vec![];
        for p in &files {
            let dir = self.cv_saved_dir(p);
            // a specimen with no link and no search hit still gets the place its siblings suggest
            let offer = dir.clone().or_else(|| self.cv_inferred_dir(p));
            if let Some(d) = &offer {
                if !list.iter().any(|f| f.dir == *d) {
                    let ph = photos_in(d);
                    let rel = root.as_ref().and_then(|r| d.strip_prefix(r).ok()).map(|r| r.display().to_string()).unwrap_or_else(|| d.display().to_string());
                    list.push(Found { dir: d.clone(), rel, n: ph.len(), id: most_common(ph.iter().map(|x| x.0.clone())) });
                }
            }
            saved.push(dir);
        }
        self.cv.had_link |= saved.iter().any(|s| s.is_some());
        let old: HashMap<PathBuf, (bool, Option<Option<PathBuf>>)> = self.cv.rows.drain(..).map(|r| (r.path, (r.on, r.manual))).collect();
        self.cv.rows = files
            .into_iter()
            .zip(saved)
            .map(|(path, saved)| {
                let id = spec_id(&path);
                let cands = rank(&id, &list);
                let top_ok = cands.first().map_or(false, |&k| confident(&id, &list[k]));
                let (on, manual) = old.get(&path).cloned().unwrap_or((true, None));
                CvRow { path, id, on, cands, top_ok, manual, saved }
            })
            .collect();
        self.cv.list = list;
    }

    /// Decodes the photos of the folder in the background and lays the cubes out for the open file.
    fn cv_load(&mut self, dir: PathBuf) {
        let id = self.cv_open_id();
        let all = photos_in(&dir);
        // only the photos named after this specimen when there are any (a folder may hold several)
        let mine: Vec<_> = if all.iter().any(|p| p.0.eq_ignore_ascii_case(&id)) { all.iter().filter(|p| p.0.eq_ignore_ascii_case(&id)).collect() } else { all.iter().collect() };
        self.cv.specimen = mine.first().map(|p| p.0.clone()).unwrap_or(id);
        self.cv.photos = mine.iter().map(|p| ((p.2, p.1), p.3.clone())).collect();
        self.cv.dir = Some(dir);
        self.cv.textures.clear();
        self.cv.for_file = None;
        self.cv_layout();
        // the workers: four threads take the photos in turn and send them as small pictures
        let specimen = self.cv.specimen.clone();
        let items: Vec<((u32, char), PathBuf, i32)> = self.cv.cubes.iter().filter_map(|c| c.photo.clone().map(|p| ((c.slice, c.letter), p, core_view::photo_turn(&specimen, c.letter, c.slice)))).collect();
        self.cv.total = items.len();
        self.cv.loaded = 0;
        let (tx, rx) = channel();
        self.cv.rx = Some(rx);
        let items = Arc::new(items);
        let next = Arc::new(AtomicUsize::new(0));
        for _ in 0..4 {
            let (items, next, tx) = (items.clone(), next.clone(), tx.clone());
            std::thread::spawn(move || loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                let Some((key, path, turn)) = items.get(i) else { break };
                let Some(img) = open_photo(path) else { continue };
                let mut rgba = img.thumbnail(TEX_PX, TEX_PX).to_rgba8();
                rgba = match turn.rem_euclid(360) {
                    90 => image::imageops::rotate270(&rgba),
                    180 => image::imageops::rotate180(&rgba),
                    270 => image::imageops::rotate90(&rgba),
                    _ => rgba,
                };
                let ci = ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
                if tx.send((*key, ci)).is_err() {
                    break;
                }
            });
        }
    }

    /// The layout of the cubes for the open file (names of its records, the photos found).
    fn cv_layout(&mut self) {
        let Some(d) = &self.doc else { return };
        let names: Vec<String> = d.specs.iter().map(|s| s.name.clone()).collect();
        // the slices that are centred on the core axis come from the dashboard notebook when it is found above the data
        if let Some(dep) = crate::hyper::locate(&d.path) {
            core_view::set_dashboard_positions(crate::hyper::cube_positions(&dep));
        }
        self.cv.cubes = core_view::build(&self.cv.specimen, &names, &self.cv.photos);
        self.cv.for_file = Some((d.path.clone(), d.specs.len()));
    }

    /// Starts reading the hyperspectral parameters (the dashboard code and the feature table next to the data).
    pub(super) fn cv_hyper_load(&mut self, ctx: &egui::Context) {
        if self.cv.hy.is_some() || self.cv.hy_rx.is_some() {
            return;
        }
        let from = self.doc.as_ref().filter(|d| !d.synthetic).map(|d| d.path.clone()).or_else(|| self.cv.root.clone()).or_else(|| self.set.as_ref().map(|s| s.root.clone())).unwrap_or_else(|| self.browser_dir.clone());
        let Some(dep) = crate::hyper::locate(&from) else {
            self.cv.hy_err = "The AMS dashboard code (working_files_doc/Python_doc/dependancies/hyperspectral_dashboard_row_dependancy.py) was not found above the data.".to_string();
            return;
        };
        self.cv.hy_err.clear();
        let (tx, rx) = channel();
        let c2 = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(crate::hyper::Hyper::load(&dep));
            c2.request_repaint();
        });
        self.cv.hy_rx = Some(rx);
    }

    /// What the cubes show next: Ctrl+Shift+E the next parameter, Ctrl+Shift+Q the previous one; the photos come first.
    pub(super) fn cv_mode_step(&mut self, ctx: &egui::Context, dir: i32) {
        if let Some(h) = &self.cv.hy {
            let n = h.rows.len();
            self.cv_mode_apply(dir, n);
        } else if !self.cv.hy_err.is_empty() {
            self.cv_mode_apply(dir, 0);
        } else {
            if self.cv.hy_rx.is_none() {
                self.cv.hy_err.clear();
                self.cv_hyper_load(ctx);
            }
            self.cv.hy_step = dir;
        }
    }

    fn cv_mode_apply(&mut self, dir: i32, n_hy: usize) {
        let modes = (n_hy + DIR_LAYERS.len() + N_PARAMS) as i32 + 1;
        self.cv.mode = (self.cv.mode as i32 + dir).rem_euclid(modes.max(1)) as usize;
        self.cv_mode_set(self.cv.mode);
    }

    /// Sets what the cubes show (0 = photos) and remembers it.
    pub(super) fn cv_mode_set(&mut self, mode: usize) {
        self.cv.mode = mode;
        let n_hy = self.cv.hy.as_ref().map_or(0, |h| h.rows.len());
        self.cv.mode_key = if mode == 0 {
            String::new()
        } else if mode - 1 < n_hy {
            self.cv.hy.as_ref().and_then(|h| h.rows.get(mode - 1)).map(|r| r.key.clone()).unwrap_or_default()
        } else if mode - 1 - n_hy < DIR_LAYERS.len() {
            DIR_LAYERS[mode - 1 - n_hy].0.to_string()
        } else {
            PARAM_LABELS.get(mode - 1 - n_hy - DIR_LAYERS.len()).map(|l| format!("ams:{l}")).unwrap_or_default()
        };
        self.save_state();
    }

    /// Every frame: new photos become textures, a new file gets its link (or a search), the search ends.
    pub(super) fn cv_poll(&mut self, ctx: &egui::Context) {
        // the hyperspectral parameters arrive from their thread
        if let Some(rx) = &self.cv.hy_rx {
            match rx.try_recv() {
                Ok(r) => {
                    self.cv.hy_rx = None;
                    match r {
                        Ok(h) => {
                            let n = h.rows.len();
                            self.cv.hy = Some(Arc::new(h));
                            self.cv.hy_faces.clear();
                            self.cv.hy_cube.lock().unwrap().clear();
                            if let Some(k) = self.cv.hy.as_ref().and_then(|h| h.rows.iter().position(|r| r.key == self.cv.mode_key)) {
                                self.cv.mode = k + 1;
                            } else if let Some(k) = DIR_LAYERS.iter().position(|d| d.0 == self.cv.mode_key) {
                                self.cv.mode = 1 + n + k;
                            } else if let Some(p) = self.cv.mode_key.strip_prefix("ams:").and_then(|l| PARAM_LABELS.iter().position(|&x| x == l)) {
                                self.cv.mode = 1 + n + DIR_LAYERS.len() + p;
                            } else if !self.cv.mode_key.is_empty() {
                                self.cv.mode_key.clear();
                            }
                            let step = std::mem::take(&mut self.cv.hy_step);
                            if step != 0 {
                                self.cv_mode_apply(step, n);
                            }
                        }
                        Err(e) => {
                            self.cv.hy_err = e;
                            if let Some(k) = DIR_LAYERS.iter().position(|d| d.0 == self.cv.mode_key) {
                                self.cv.mode = 1 + k;
                            } else if let Some(p) = self.cv.mode_key.strip_prefix("ams:").and_then(|l| PARAM_LABELS.iter().position(|&x| x == l)) {
                                self.cv.mode = 1 + DIR_LAYERS.len() + p;
                            } else {
                                self.cv.mode = 0;
                            }
                            let step = std::mem::take(&mut self.cv.hy_step);
                            if step != 0 {
                                self.cv_mode_apply(step, 0);
                            }
                        }
                    }
                    ctx.request_repaint();
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
                Err(_) => self.cv.hy_rx = None,
            }
        }
        // a plot coloured by a hyperspectral parameter or SWIR 5-zone classification needs them too, whether or not the viewer is on
        let need_hy = self.color_master.hyper_on() || self.color.iter().any(|c| c.hyper_on()) || self.st_swir5 || (0..3).any(|k| self.cfg(k).swir5);
        if need_hy && self.cv.hy.is_none() && self.cv.hy_rx.is_none() && self.cv.hy_err.is_empty() {
            self.cv_hyper_load(ctx);
        }
        // a remembered parameter is read in as soon as the viewer is on, so the cubes come back as they were
        if self.cv.on && !self.cv.mode_key.is_empty() && self.cv.hy.is_none() && self.cv.hy_rx.is_none() && self.cv.hy_err.is_empty() {
            self.cv_hyper_load(ctx);
        }
        if !self.cv.on {
            return;
        }
        if let Some(rx) = &self.cv.rx {
            let mut n = 0;
            while n < 6 {
                match rx.try_recv() {
                    Ok((key, img)) => {
                        let t = ctx.load_texture(format!("cube-{}{}", key.1, key.0), img, TextureOptions::LINEAR);
                        self.cv.textures.insert(key, t);
                        self.cv.loaded += 1;
                        n += 1;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        ctx.request_repaint_after(std::time::Duration::from_millis(40));
                        break;
                    }
                    Err(_) => {
                        self.cv.rx = None;
                        break;
                    }
                }
            }
            if n == 6 {
                ctx.request_repaint();
            }
        }
        // the search finished
        if let Some(rx) = &self.cv.scan {
            match rx.try_recv() {
                Ok((named, content, sugg)) => {
                    self.cv.scan = None;
                    self.cv.suggestion = sugg;
                    self.cv.found = named;
                    self.cv.by_content = content;
                    self.cv_rebuild();
                    if self.cv.auto {
                        self.cv.auto = false;
                        let id = self.cv_open_id();
                        let top = rank(&id, &self.cv.list).first().copied().filter(|&k| confident(&id, &self.cv.list[k]));
                        match top {
                            Some(k) => {
                                // an established link: kept for the next time
                                let dir = self.cv.list[k].dir.clone();
                                if let Some(file) = self.doc.as_ref().filter(|d| !d.synthetic).map(|d| d.path.clone()) {
                                    self.cv_store_link(&file, Some(&dir));
                                }
                                self.cv_load(dir);
                            }
                            None => {
                                // asked once per session; later specimens without photos only get the hint in the pane
                                if !self.cv.nagged {
                                    self.cv.nagged = true;
                                    self.cv.note = format!("No cube photos named after {id} were found below the chosen folder.");
                                    self.cv.win = true;
                                }
                            }
                        }
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(80)),
                Err(_) => self.cv.scan = None,
            }
        }
        let cur = self.doc.as_ref().filter(|d| !d.synthetic).map(|d| (d.path.clone(), d.specs.len()));
        let Some(cur) = cur else { return };
        if self.cv.dir.is_none() {
            // nothing shown yet (enabled again after a restart, or a specimen without photos): its saved link, else a search
            if cur.0 != self.cv.for_file.as_ref().map(|c| c.0.clone()).unwrap_or_default() || self.cv.for_file.as_ref().map_or(false, |c| c.1 != cur.1) {
                self.cv.specimen = self.cv_open_id();
                self.cv_layout();
            }
            if !self.cv.win && self.cv.scan.is_none() && self.cv.tried.as_ref() != Some(&cur.0) {
                self.cv.tried = Some(cur.0.clone());
                if !self.cv_try_link() {
                    if self.cv.root.is_some() {
                        self.cv_start_scan(true);
                    } else if !self.cv.nagged {
                        self.cv.nagged = true;
                        self.cv_open_window();
                    }
                }
            }
        } else if Some(&cur) != self.cv.for_file.as_ref() {
            let new_file = self.cv.for_file.as_ref().map(|c| &c.0) != Some(&cur.0);
            let id = spec_id(&cur.0);
            if new_file && !id.eq_ignore_ascii_case(&self.cv.specimen) {
                // another specimen: its photos come from its own link (next frame), the old ones go
                self.cv_clear_photos();
                self.cv_layout();
                self.cv.tried = None;
            } else {
                self.cv_layout();
            }
        }
    }

    /// The window: the specimens of the file tree on the left, a link symbol, the cube folder on the right.
    pub(super) fn cv_window(&mut self, ctx: &egui::Context) {
        if !self.cv.win {
            return;
        }
        if self.cv.rows_stale {
            self.cv.rows_stale = false;
            self.cv_rebuild();
        }
        let dark = self.dark;
        let (mut open, mut cancel, mut load, mut choose, mut search) = (true, false, false, false, false);
        let mut use_sugg = false;
        let scr = ctx.content_rect();
        let size = Vec2::new((scr.width() - 40.0).clamp(620.0, 900.0), (scr.height() - 60.0).clamp(520.0, 760.0));
        let scanning = self.cv.scan.is_some();
        let mut needle = self.cv.needle.clone();
        let mut fit_all = self.cv.fit_all;
        let sel = self.cv_selection();
        let mut rows = std::mem::take(&mut self.cv.rows);
        let n_linked = rows.iter().filter(|r| r.on && row_pick(r, &self.cv.list, fit_all || sel.contains(&r.path)).is_some()).count();
        self.base_window(ctx, "Core viewer", W_COREVIEW, size).open(&mut open).resizable(true).show(ctx, |ui| {
            tools_ui::pop_style(ui, 1.2);
            ui.spacing_mut().item_spacing = Vec2::new(12.0, 12.0);
            ui.spacing_mut().button_padding = Vec2::new(12.0, 6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Which folder holds the cube photos?").strong().size(19.0));
                info_icon(ui, "Pick a folder; the cube photos are searched for below it, however many folders down they are. A cube folder is a folder whose name contains the string below (cube_crops by default) and that holds photos named like DC26AB002_A12.png (specimen id, cube letter, slice). PNG, TIFF and JPG / JPEG photos are read (EXIF rotation is applied); HEIC / HEIF is not supported because it needs the libheif C library, so convert those photos to PNG or JPG first (one cube in several formats: PNG, then TIFF, then JPG is used). If no folder name contains the string, the folders that hold cube photos are listed and a string is suggested. The photos are only read: they are decoded into memory, nothing is written.");
            });
            ui.horizontal(|ui| {
                choose = ui.add(egui::Button::new("Choose folder ...").min_size(Vec2::new(170.0, 34.0))).clicked();
                ui.label(RichText::new(self.cv.root.as_ref().map(|r| r.display().to_string()).unwrap_or_else(|| "no folder chosen yet".into())).monospace().small());
            });
            ui.label(RichText::new("The name of the cube folder contains:").strong());
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut needle).desired_width(240.0).hint_text(DEFAULT_NEEDLE).margin(egui::Margin::symmetric(8, 6)));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                search = ui.add_enabled(self.cv.root.is_some(), egui::Button::new(RichText::new("Search").strong()).min_size(Vec2::new(100.0, 34.0))).clicked() || enter;
            });
            if scanning {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Looking for cube photos below the folder ...");
                });
            } else if self.cv.root.is_some() {
                if self.cv.list.is_empty() {
                    ui.label(RichText::new("No folder with cube photos was found below this folder.").color(Color32::from_rgb(214, 90, 90)).strong());
                    ui.label(RichText::new("The photos are named like DC26AB002_A12.png (.png, .tif, .tiff, .jpg and .jpeg are read; HEIC is not: convert those photos to PNG or JPG first). Choose a folder above the cube folder.").weak().small());
                } else if self.cv.from_content {
                    ui.label(RichText::new(format!("No folder name contains \u{201c}{}\u{201d}. The folders that hold cube photos are offered instead (n={}).", needle.trim(), self.cv.list.len())).color(Color32::from_rgb(214, 150, 40)).strong());
                    if let Some(s) = &self.cv.suggestion {
                        if use_sugg_button(ui, s) {
                            use_sugg = true;
                        }
                    }
                } else {
                    ui.label(RichText::new(format!("Cube folders found (n={})", self.cv.list.len())).strong());
                }
            }
            ui.horizontal(|ui| {
                ui.checkbox(&mut fit_all, RichText::new("Fit all specimens in the file tree at once").strong());
                info_icon(ui, "Off: only the specimens you selected in the file tree (the open file when none is selected) get their closest folder filled in automatically. On: every ticked specimen of the file tree does. A folder is only filled in when the photos are named after the specimen or the folder name holds its id. You can pick any folder for any row yourself; a saved link is kept either way.");
            });
            ui.label(RichText::new(format!("Link each specimen to its cube folder (n={}); untick the ones you do not want", rows.len())).strong());
            let h = (ui.available_height() - 74.0 - if self.cv.note.is_empty() { 0.0 } else { 34.0 }).max(100.0);
            egui::ScrollArea::vertical().max_height(h).auto_shrink([false, false]).show(ui, |ui| {
                if rows.is_empty() {
                    ui.label(RichText::new("No specimens are loaded in the file tree. Open a file or a folder of specimens first.").weak());
                }
                egui::Grid::new("cv_table").num_columns(3).spacing([14.0, 10.0]).striped(true).show(ui, |ui| {
                    for (ri, row) in rows.iter_mut().enumerate() {
                        let eligible = fit_all || sel.contains(&row.path);
                        let pick = row_pick(row, &self.cv.list, eligible);
                        ui.horizontal(|ui| {
                            ui.set_min_width(190.0);
                            ui.checkbox(&mut row.on, "");
                            let t = RichText::new(&row.id).size(15.0);
                            ui.label(if row.on { t.strong() } else { t.weak().strikethrough() });
                        });
                        link_symbol(ui, row.on && pick.is_some());
                        ui.add_enabled_ui(row.on, |ui| {
                            let label_of = |k: usize| {
                                let f = &self.cv.list[k];
                                let pos = row.cands.iter().position(|&c| c == k).unwrap_or(0);
                                let tag = if pos == 0 { "Top suggestion".to_string() } else { format!("Next closest ({})", pos + 1) };
                                let other = if !f.id.eq_ignore_ascii_case(&row.id) { format!(", photos of {}", f.id) } else { String::new() };
                                format!("{tag}: {}  (n={}{other})", folder_name(f), f.n)
                            };
                            let text = match pick {
                                Some(k) => label_of(k),
                                None if self.cv.list.is_empty() => "no cube folder found".to_string(),
                                None => "no link".to_string(),
                            };
                            egui::ComboBox::from_id_salt(("cv-row", ri)).width(470.0).selected_text(text).show_ui(ui, |ui| {
                                if ui.selectable_label(pick.is_none(), "no link").clicked() {
                                    row.manual = Some(None);
                                }
                                for &k in &row.cands {
                                    let f = &self.cv.list[k];
                                    if ui.selectable_label(pick == Some(k), label_of(k)).on_hover_text(&f.rel).clicked() {
                                        row.manual = Some(Some(f.dir.clone()));
                                    }
                                }
                            });
                        });
                        ui.end_row();
                    }
                });
            });
            if !self.cv.note.is_empty() {
                ui.label(RichText::new(&self.cv.note).color(Color32::from_rgb(214, 150, 40)));
            }
            ui.horizontal(|ui| {
                tools_ui::fill_width(ui, 900.0);
                cancel = ui.add(egui::Button::new("Cancel").min_size(Vec2::new(0.0, 38.0))).clicked();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let go = egui::Button::new(RichText::new(format!("Link and load the cube photos (n={n_linked})")).strong().color(Color32::WHITE)).fill(if dark { Color32::from_rgb(52, 104, 200) } else { Color32::from_rgb(47, 111, 222) }).min_size(Vec2::new(300.0, 38.0));
                    load = ui.add_enabled(n_linked > 0 && !scanning, go).clicked();
                });
            });
        });
        self.cv.rows = rows;
        self.cv.fit_all = fit_all;
        if use_sugg {
            if let Some(s) = self.cv.suggestion.clone() {
                needle = s;
                search = true;
            }
        }
        self.cv.needle = needle;
        if choose {
            let mut dlg = crate::fdialog::FileDialog::new().set_title("Folder that holds (or is above) the cube photos");
            if let Some(r) = self.cv.root.as_ref().filter(|r| r.is_dir()) {
                dlg = dlg.set_directory(r);
            }
            // headless test hook: AMS_STUDIO_PICK_DIR names the folder instead of the dialog
            let picked = std::env::var_os("AMS_STUDIO_PICK_DIR").map(PathBuf::from).or_else(|| dlg.pick_folder());
            if let Some(p) = picked {
                self.cv.root = Some(p);
                search = true;
            }
        }
        if search {
            self.cv.note.clear();
            self.cv_start_scan(false);
        }
        if load {
            self.cv_link_and_load();
            return;
        }
        if cancel || !open {
            self.cv_dismiss();
            self.save_state();
        }
    }

    /// Keeps the links of the ticked rows (and drops the ones set to "no link"), then shows the open specimen's photos.
    fn cv_link_and_load(&mut self) {
        let sel = self.cv_selection();
        let mut changes: Vec<(PathBuf, Option<PathBuf>)> = vec![];
        for row in self.cv.rows.iter().filter(|r| r.on) {
            match row_pick(row, &self.cv.list, self.cv.fit_all || sel.contains(&row.path)) {
                Some(k) => changes.push((row.path.clone(), Some(self.cv.list[k].dir.clone()))),
                None if matches!(row.manual, Some(None)) => changes.push((row.path.clone(), None)),
                None => {}
            }
        }
        // every link goes into the dependency file of its own specimen (in its _geo folder)
        for (file, dir) in changes {
            self.cv_store_link(&file, dir.as_deref());
        }
        // rows that were only suggested are links now
        self.cv.rows_stale = true;
        self.cv.win = false;
        self.cv.note.clear();
        self.cv.tried = self.doc.as_ref().filter(|d| !d.synthetic).map(|d| d.path.clone());
        if !self.cv_try_link() {
            self.cv_clear_photos();
            self.cv_layout();
        }
        self.save_state();
    }

    /// The pane itself, above the plots.
    /// Where the cubes are drawn inside the pane `rect` (below the header).
    pub(super) fn cv_body(rect: Rect) -> Rect {
        let header_bottom = rect.min.y + super::PANE_TOP + 24.0;
        Rect::from_min_max(Pos2::new(rect.min.x + 4.0, header_bottom + 2.0), Pos2::new(rect.max.x - 4.0, rect.max.y - 4.0))
    }

    /// The photos of the cubes in view, decoded again at the size they are drawn at (`scale` = pixels per point, never more
    /// than the photo has, at most 4096 px) as textures of `ctx2`, for the export. Swaps them in for the thumbnails of the
    /// window; `cv_swap_textures` puts the thumbnails back.
    pub(super) fn cv_hires_textures(&self, ctx2: &egui::Context, rect: Rect, scale: f32) -> HashMap<(u32, char), TextureHandle> {
        let (side, seen) = core_view::cubes_in_view(Self::cv_body(rect), &self.cv.cubes, &self.cv.view);
        let want = ((side * scale).ceil() as u32).clamp(8, 4096);
        let specimen = self.cv.specimen.clone();
        let items: Vec<((u32, char), PathBuf, i32)> = seen.iter().filter_map(|&i| self.cv.cubes.get(i)).filter_map(|c| c.photo.clone().map(|p| ((c.slice, c.letter), p, core_view::photo_turn(&specimen, c.letter, c.slice)))).collect();
        let next = AtomicUsize::new(0);
        let done = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some((key, path, turn)) = items.get(i) else { break };
                    let Some(img) = open_photo(path) else { continue };
                    // a sharper photo than the screen's thumbnail, but never stretched beyond what the file has
                    let img = if img.width().max(img.height()) > want { img.resize(want, want, image::imageops::FilterType::Lanczos3) } else { img };
                    let mut rgba = img.to_rgba8();
                    rgba = match turn.rem_euclid(360) {
                        90 => image::imageops::rotate270(&rgba),
                        180 => image::imageops::rotate180(&rgba),
                        270 => image::imageops::rotate90(&rgba),
                        _ => rgba,
                    };
                    let ci = ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
                    done.lock().unwrap().push((*key, ci));
                });
            }
        });
        done.into_inner().unwrap().into_iter().map(|(k, ci)| (k, ctx2.load_texture(format!("cube-{}{}", k.1, k.0), ci, TextureOptions::LINEAR))).collect()
    }

    /// Exchanges the cube textures with `t` (used around the export's own drawing).
    pub(super) fn cv_swap_textures(&mut self, t: HashMap<(u32, char), TextureHandle>) -> HashMap<(u32, char), TextureHandle> {
        std::mem::replace(&mut self.cv.textures, t)
    }

    /// The view of the cubes (zoom, offset) and the text under the pointer, saved and put back around the export's drawing.
    pub(super) fn cv_export_state(&self) -> (core_view::View, String) {
        (self.cv.view, self.cv.hover.clone())
    }

    pub(super) fn cv_restore_state(&mut self, s: (core_view::View, String)) {
        self.cv.view = s.0;
        self.cv.hover = s.1;
    }

    pub(super) fn cv_pane(&mut self, ui: &mut Ui, rect: Rect, th: &crate::plots::Theme) -> crate::plots::PlotOut {
        let visuals = ui.visuals().clone();
        ui.painter().rect(rect, 8.0, if th.dark { th.canvas() } else { visuals.extreme_bg_color }, Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color), StrokeKind::Inside);
        let header = Rect::from_min_size(rect.min + Vec2::new(6.0, super::PANE_TOP), Vec2::new(rect.width() - 12.0, 24.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(header).layout(Layout::left_to_right(Align::Center)));
        let (mut change, mut reset, mut close) = (false, false, false);
        let mut pick: Option<usize> = None;
        let mut load_hy = false;
        child.menu_button("\u{25b8}", |ui| {
            if ui.button("Link cube folders ...").clicked() {
                change = true;
                ui.close();
            }
            ui.menu_button("Show on the cubes", |ui| {
                let n_hy = self.cv.hy.as_ref().map_or(0, |h| h.rows.len());
                let dark = ui.visuals().dark_mode;
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_min_width(180.0);
                        ui.set_max_width(240.0);
                        if ui.radio(self.cv.mode == 0, "Photos").clicked() {
                            pick = Some(0);
                            ui.close();
                        }
                        match &self.cv.hy {
                            Some(h) => {
                                ui.separator();
                                let mut shown_other = false;
                                for (k, r) in h.rows.iter().enumerate() {
                                    if !r.in_dashboard && !shown_other && k > 0 && h.rows[k - 1].in_dashboard {
                                        shown_other = true;
                                        ui.separator();
                                        ui.label(RichText::new("not printed on the dashboard").weak().small());
                                    }
                                    if ui.radio(self.cv.mode == k + 1, &r.label).on_hover_text(format!("{}   (colour bar: {})", r.key, r.unit)).clicked() {
                                        pick = Some(k + 1);
                                        ui.close();
                                    }
                                }
                            }
                            None => {
                                ui.separator();
                                if !self.cv.hy_err.is_empty() {
                                    ui.label(RichText::new(&self.cv.hy_err).small().color(Color32::from_rgb(214, 90, 90)));
                                } else if self.cv.hy_rx.is_some() {
                                    ui.label(RichText::new("reading the hyperspectral parameters ...").weak().small());
                                } else if ui.button("Hyperspectral parameters ...").on_hover_text("Reads the parameters of the AMS dashboard code (hyperspectral_dashboard_row_dependancy.py) and the spectral feature table next to the data").clicked() {
                                    load_hy = true;
                                    ui.close();
                                }
                            }
                        }
                        ui.separator();
                        ui.label(RichText::new("Direction layers").weak().small());
                        let ds_cols = if dark {
                            [
                                Color32::from_rgb(199, 153, 255), // AMS violet
                                Color32::from_rgb(255, 148, 97),  // AARM coral
                                Color32::from_rgb(85, 199, 245),  // AIRM sky
                            ]
                        } else {
                            [
                                Color32::from_rgb(124, 58, 237),
                                Color32::from_rgb(217, 70, 32),
                                Color32::from_rgb(2, 132, 199),
                            ]
                        };
                        for (row, rlabel) in [
                            (0usize, "Bird's-eye K1"),
                            (1, "Bird's-eye K3"),
                            (2, "Geographic K1"),
                            (3, "Geographic K3"),
                        ] {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;
                                ui.add_sized([92.0, 18.0], egui::Label::new(RichText::new(rlabel).small()));
                                for (src_i, short) in [(0usize, "AMS"), (1, "AARM"), (2, "AIRM")] {
                                    let k = src_i * 4 + row;
                                    let (key, full_label, _, _, _) = DIR_LAYERS[k];
                                    let m_idx = 1 + n_hy + k;
                                    let on = self.cv.mode == m_idx;
                                    let txt = if on {
                                        RichText::new(short).small().strong().color(ds_cols[src_i])
                                    } else {
                                        RichText::new(short).small()
                                    };
                                    if ui
                                        .add(egui::Button::selectable(on, txt))
                                        .on_hover_text(format!("{full_label} ({key})"))
                                        .clicked()
                                    {
                                        pick = Some(m_idx);
                                        ui.close();
                                    }
                                }
                            });
                        }
                        ui.separator();
                        ui.label(RichText::new("Ctrl+Shift+E next, Ctrl+Shift+Q previous").weak().small());
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Rock magnetic parameters (AMS)").weak().small());
                        let draw_group = |ui: &mut Ui, g_idx: usize, pick: &mut Option<usize>| {
                            let (title, items) = PARAM_GROUPS[g_idx];
                            ui.label(RichText::new(title).small().strong());
                            for &p in items {
                                let m_idx = 1 + n_hy + DIR_LAYERS.len() + p;
                                let t = RichText::new(PARAM_LABELS[p]);
                                let t = match class_color(param_class(p), dark) { Some(c) => t.background_color(c).color(Color32::BLACK), None => t };
                                if ui.add(egui::Button::selectable(self.cv.mode == m_idx, t).min_size(Vec2::new(92.0, 0.0))).on_hover_text(param_info(p)).clicked() {
                                    *pick = Some(m_idx);
                                    ui.close();
                                }
                            }
                            ui.add_space(4.0);
                        };
                        ui.horizontal_top(|ui| {
                            ui.vertical(|ui| {
                                ui.set_min_width(96.0);
                                for g in [0, 1, 5, 6] {
                                    draw_group(ui, g, &mut pick);
                                }
                            });
                            ui.add_space(4.0);
                            ui.vertical(|ui| {
                                ui.set_min_width(96.0);
                                for g in [2, 3, 4] {
                                    draw_group(ui, g, &mut pick);
                                }
                            });
                        });
                    });
                });
            });
            if ui.button("Reset zoom").clicked() {
                reset = true;
                ui.close();
            }
            if ui.button("Close the core viewer").clicked() {
                close = true;
                ui.close();
            }
        });
        let title = if self.cv.hover.is_empty() { format!("Core viewer {}", self.cv.specimen) } else { self.cv.hover.clone() };
        let loading = self.cv.total > 0 && self.cv.loaded < self.cv.total;
        let n_hy = self.cv.hy.as_ref().map_or(0, |h| h.rows.len());
        let dir_idx = (self.cv.mode > n_hy).then(|| self.cv.mode - 1 - n_hy).filter(|&k| k < DIR_LAYERS.len());
        let param_idx = (self.cv.mode > n_hy + DIR_LAYERS.len()).then(|| self.cv.mode - 1 - n_hy - DIR_LAYERS.len()).filter(|&k| k < N_PARAMS);
        let right = if let Some(p) = param_idx {
            format!("{}   (Ctrl+Shift+E / Q)", PARAM_LABELS[p])
        } else if let Some(k) = dir_idx {
            format!("{}   (Ctrl+Shift+E / Q)", DIR_LAYERS[k].1)
        } else if self.cv.mode > 0 && self.cv.hy.is_none() {
            "reading the hyperspectral parameters ...".to_string()
        } else if let Some((h, r)) = self.cv.hy.as_ref().filter(|_| self.cv.mode > 0).and_then(|h| h.rows.get(self.cv.mode - 1).map(|r| (h, r))) {
            if h.has_specimen(&self.cv.specimen) {
                format!("{}   (Ctrl+Shift+E / Q)", r.label)
            } else {
                format!("no hyperspectral data for {}", self.cv.specimen)
            }
        } else if !self.cv.hy_err.is_empty() {
            "no hyperspectral data".to_string()
        } else if loading {
            format!("loading photos (n={} of {})", self.cv.loaded, self.cv.total)
        } else if self.cv.dir.is_none() {
            "no cube folder linked".to_string()
        } else {
            format!("cubes (n={}), photos (n={})", self.cv.cubes.len(), self.cv.photos.len())
        };
        child.add_sized([(header.width() - 34.0 - 190.0).max(40.0), 18.0], egui::Label::new(if self.cv.hover.is_empty() { RichText::new(title).weak() } else { RichText::new(title) }).truncate());
        child.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(right).weak().small());
        });
        if load_hy {
            self.cv_hyper_load(ui.ctx());
        }
        if let Some(m) = pick {
            self.cv_mode_set(m);
        }
        if change {
            self.cv_open_window();
        }
        if reset {
            self.cv.view.reset();
        }
        if close {
            self.cv_toggle();
        }
        let body = Self::cv_body(rect);
        let Some(d) = &self.doc else { return Default::default() };
        // a hyperspectral parameter on the cubes (their faces coloured as on the dashboard), else the photos
        let mut hy_faces: Option<Arc<HashMap<(u32, char), crate::hyper::Faces>>> = None;
        let mut hy_row: Option<crate::hyper::RowDef> = None;
        let mut hy_look: Option<crate::hyper::Look> = None;
        let mut dir_draw: Option<core_view::DirDraw> = None;
        let mut param_draw: Option<core_view::ParamDraw> = None;
        if let Some(p) = param_idx {
            let d_scale = self.cv.hy.as_ref().map_or(0.65, |h| h.look.d_scale);
            param_draw = Some(self.cv_build_param_draw(d, p, d_scale));
        } else if let Some(dk) = dir_idx {
            let (_, label, is_k3, is_geo, src) = DIR_LAYERS[dk];
            let d_scale = self.cv.hy.as_ref().map_or(0.65, |h| h.look.d_scale);
            dir_draw = Some(self.cv_build_dir_draw(d, label, is_k3, is_geo, src, d_scale));
        } else if self.cv.mode > 0 {
            if let Some(h) = self.cv.hy.clone() {
                let row = self.cv.mode - 1;
                if let Some(r) = h.rows.get(row) {
                    let key = (self.cv.specimen.clone(), row);
                    let f = self.cv.hy_faces.entry(key).or_insert_with(|| Arc::new(h.faces(&self.cv.specimen, row))).clone();
                    hy_faces = Some(f);
                    hy_row = Some(r.clone());
                    hy_look = Some(h.look.clone());
                }
            }
        }
        let hy = match (&hy_faces, &hy_row, &hy_look) {
            (Some(f), Some(r), Some(l)) => Some(core_view::HyperDraw { faces: f, row: r, look: l }),
            _ => None,
        };
        let mut out = core_view::draw(ui, body, &self.cv.cubes, &self.cv.textures, &d.selected, &d.active, &mut self.cv.view, th, &self.cv.specimen, hy.as_ref(), dir_draw.as_ref(), param_draw.as_ref());
        if let (Some(b), Some(want_pass)) = (&mut out.band, crate::plots::f_test_band_filter(ui)) {
            b.retain(|&i| {
                d.specs.get(i).is_some_and(|s| {
                    let f = if self.out_phase { s.outphase.ftest[0] } else { s.inphase.ftest[0] };
                    crate::plots::main_f_matches(f, want_pass)
                })
            });
        }
        if self.cv.dir.is_none() && !self.cv.win && self.cv.scan.is_none() {
            ui.painter().text(body.center(), egui::Align2::CENTER_CENTER, format!("No cube photos are linked to {}.   \u{25b8} Link cube folders ...", self.cv_open_id()), egui::FontId::proportional(14.0), th.ink());
        }
        self.cv.hover = out.hover.clone().unwrap_or_default();
        out
    }

    fn cv_build_dir_draw(&self, d: &crate::doc::Doc, label: &str, is_k3: bool, is_geo: bool, src: DirSource, d_scale: f32) -> core_view::DirDraw {
        use ams_core::alteration::{self, F_CRITICAL, SUB_F_CRITICAL};
        use ams_core::coords::CoordSys;
        use ams_core::core::slice_of;

        let cs = if is_geo { CoordSys::Geographic } else { CoordSys::Specimen };
        let ref_idx = if is_k3 { 2 } else { 0 };
        let alt = self.alt.as_ref().and_then(|(_, a)| a.as_ref());

        let mut geo_planes: Vec<Vec<(f32, f32)>> = vec![];
        if is_geo {
            for q in &self.st_planes {
                if !q.on || !q.applies_to(Some(&self.cv.specimen)) {
                    continue;
                }
                let (dd, dp) = (q.dip_dir.to_radians(), q.dip.to_radians());
                let strike = [(dd - std::f64::consts::FRAC_PI_2).sin(), (dd - std::f64::consts::FRAC_PI_2).cos(), 0.0];
                let down_dip = [dp.cos() * dd.sin(), dp.cos() * dd.cos(), dp.sin()];
                let pts: Vec<(f32, f32)> = (0..36)
                    .map(|k| {
                        let t = std::f64::consts::PI * k as f64 / 35.0;
                        let (ct, st) = (t.cos(), t.sin());
                        let vx = ct * strike[0] + st * down_dip[0];
                        let vy = ct * strike[1] + st * down_dip[1];
                        let vz = ct * strike[2] + st * down_dip[2];
                        let dec = vx.atan2(vy).to_degrees().rem_euclid(360.0);
                        let inc = vz.clamp(0.0, 1.0).asin().to_degrees();
                        let (px, py) = ams_core::density::project(dec, inc);
                        (px as f32, py as f32)
                    })
                    .collect();
                geo_planes.push(pts);
            }
        }

        if src != DirSource::Ams {
            // Map `(slice, letter)` -> `doc.specs[i]` so geographic rotations reuse the paired AMS `.ams`/`.ged`.
            let mut spec_by_key: HashMap<(u32, char), &ams_core::ams::Specimen> = HashMap::new();
            for sp in &d.specs {
                if let Some(sl) = slice_of(&sp.name) {
                    let letter = sp.name.trim().chars().next().unwrap_or('A').to_ascii_uppercase();
                    spec_by_key.entry((sl, letter)).or_insert(sp);
                }
            }
            let mut entries: Vec<((u32, char), String, [(f64, f64); 3])> = Vec::new();
            let proj_cubes = self.aniso_project.project.as_ref().and_then(|p| {
                let want = self.cv.specimen.trim().to_ascii_uppercase();
                p.cubes
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(&want))
                    .map(|(_, m)| m)
                    .or_else(|| p.cubes.get(&self.aniso_project.core))
            });
            if let Some(cubes) = proj_cubes {
                let shared_core_geo = d
                    .specs
                    .iter()
                    .find_map(|sp| match sp.georot {
                        Some(g @ ams_core::georot::GeoRot::Core(_)) => Some(g),
                        _ => None,
                    })
                    .or_else(|| {
                        cubes.values().find_map(|c| match c.ams.as_ref().and_then(|sp| sp.georot) {
                            Some(g @ ams_core::georot::GeoRot::Core(_)) => Some(g),
                            _ => None,
                        })
                    });
                for (cname, cube) in cubes {
                    let Some(sl) = slice_of(cname) else { continue };
                    let letter = cname.trim().chars().next().unwrap_or('A').to_ascii_uppercase();
                    let (t_opt, jo_opt) = match src {
                        DirSource::Aarm => (&cube.aarm, &cube.aarm_orient),
                        DirSource::Airm => (&cube.airm, &cube.airm_orient),
                        DirSource::Ams => unreachable!(),
                    };
                    let Some(t_raw) = t_opt else { continue };
                    let t = self.aniso_project.effective_rem(t_raw);
                    let ams_sp = spec_by_key.get(&(sl, letter)).copied().or(cube.ams.as_ref());
                    let rot = if is_geo {
                        if let Some(sp) = ams_sp {
                            match (&sp.georot, &sp.orient) {
                                (Some(g), _) => g.matrix(),
                                (None, Some(ro)) => ams_core::orient::geo_rotation(ro),
                                (None, None) => jo_opt
                                    .as_ref()
                                    .filter(|jo| jo.az.abs() > 1e-9 || jo.dip.abs() > 1e-9 || jo.bed.0.abs() > 1e-9 || jo.bed.1.abs() > 1e-9)
                                    .map(|jo| ams_core::airm::jr6_rotation(jo, cs, &self.orient))
                                    .or_else(|| shared_core_geo.map(|g| g.matrix()))
                                    .unwrap_or_else(|| self.orient.rotation(cs)),
                            }
                        } else {
                            jo_opt
                                .as_ref()
                                .filter(|jo| jo.az.abs() > 1e-9 || jo.dip.abs() > 1e-9 || jo.bed.0.abs() > 1e-9 || jo.bed.1.abs() > 1e-9)
                                .map(|jo| ams_core::airm::jr6_rotation(jo, cs, &self.orient))
                                .or_else(|| shared_core_geo.map(|g| g.matrix()))
                                .unwrap_or_else(|| self.orient.rotation(cs))
                        }
                    } else {
                        self.orient.rotation(CoordSys::Specimen)
                    };
                    let mut di = ams_core::airm::tensor_di(&t, &rot);
                    if !is_geo {
                        di = [
                            core_view::specimen_bev(di[0].0, di[0].1),
                            core_view::specimen_bev(di[1].0, di[1].1),
                            core_view::specimen_bev(di[2].0, di[2].1),
                        ];
                    }
                    entries.push(((sl, letter), cname.clone(), di));
                }
            } else if src == DirSource::Airm {
                // Fallback for non-project single-file mode: use companion AIRM loaded by `ARM view`.
                for (ai, t) in self.arm.loaded.tensors.iter().enumerate() {
                    let Some(sl) = slice_of(&t.name) else { continue };
                    let letter = t.name.trim().chars().next().unwrap_or('A').to_ascii_uppercase();
                    let rot = self.arm.spec_rot_end(ai, Some(d), cs, &self.orient);
                    let mut di = ams_core::airm::tensor_di(t, &rot);
                    if !is_geo {
                        di = [
                            core_view::specimen_bev(di[0].0, di[0].1),
                            core_view::specimen_bev(di[1].0, di[1].1),
                            core_view::specimen_bev(di[2].0, di[2].1),
                        ];
                    }
                    entries.push(((sl, letter), t.name.clone(), di));
                }
            }
            let ref_dirs: Vec<(f64, f64)> = entries.iter().map(|(_, _, di)| di[ref_idx]).collect();
            let ref_res: Vec<bool> = vec![true; entries.len()];
            let background: Vec<Option<bool>> = entries
                .iter()
                .map(|(_, nm, _)| alt.map_or(Some(false), |a| a.altered(nm).map(|x| !x)))
                .collect();
            let (devs, ref_kind) = alteration::deviations(&ref_dirs, &ref_res, &background);
            let use_bg = matches!(ref_kind, alteration::RefKind::Background(_));
            let mean_pts: Vec<(f64, f64)> = (0..entries.len())
                .filter(|&i| !use_bg || background[i] == Some(true))
                .map(|i| ref_dirs[i])
                .collect();
            let mean_dec_inc = alteration::axial_mean(&mean_pts).map(|m| {
                let dec = m[0].atan2(m[1]).to_degrees().rem_euclid(360.0);
                let inc = m[2].abs().clamp(0.0, 1.0).asin().to_degrees();
                (dec, inc)
            });
            let mut cubes = HashMap::new();
            for (i, (key, _, di)) in entries.into_iter().enumerate() {
                cubes.insert(
                    key,
                    core_view::DirCube {
                        dev: devs[i],
                        dec_inc: di,
                        resolved: [true; 3],
                        planes: geo_planes.clone(),
                    },
                );
            }
            return core_view::DirDraw {
                label: label.to_string(),
                is_k3,
                d_scale,
                mean_dec_inc,
                cubes,
            };
        }

        let derived = d.derive(self.out_phase, cs, &self.orient);
        let n = d.specs.len().min(derived.len());
        let background: Vec<Option<bool>> = (0..n).map(|i| alt.map_or(Some(false), |a| a.altered(&d.specs[i].name).map(|x| !x))).collect();

        let ref_sub = if is_k3 { 2 } else { 1 };
        let mut all_dirs: Vec<[(f64, f64); 3]> = Vec::with_capacity(n);
        let mut all_res: Vec<[bool; 3]> = Vec::with_capacity(n);
        let mut ref_dirs: Vec<(f64, f64)> = Vec::with_capacity(n);
        let mut ref_res: Vec<bool> = Vec::with_capacity(n);

        for i in 0..n {
            let mut di = derived[i].axes.dec_inc;
            if !is_geo {
                di = [
                    core_view::specimen_bev(di[0].0, di[0].1),
                    core_view::specimen_bev(di[1].0, di[1].1),
                    core_view::specimen_bev(di[2].0, di[2].1),
                ];
            }
            let ph = if self.out_phase { &d.specs[i].outphase } else { &d.specs[i].inphase };
            let r1 = ph.ftest[0] >= F_CRITICAL && ph.ftest[1] >= SUB_F_CRITICAL;
            let r3 = ph.ftest[0] >= F_CRITICAL && ph.ftest[2] >= SUB_F_CRITICAL;
            let r2 = r1 && r3;
            let res = [r1, r2, r3];
            all_dirs.push(di);
            all_res.push(res);
            ref_dirs.push(di[ref_idx]);
            ref_res.push(ph.ftest[0] >= F_CRITICAL && ph.ftest[ref_sub] >= SUB_F_CRITICAL);
        }

        let (devs, ref_kind) = alteration::deviations(&ref_dirs, &ref_res, &background);
        let use_bg = matches!(ref_kind, alteration::RefKind::Background(_));
        let mean_pts: Vec<(f64, f64)> = (0..n)
            .filter(|&i| ref_res[i] && (!use_bg || background[i] == Some(true)))
            .map(|i| ref_dirs[i])
            .collect();
        let mean_dec_inc = alteration::axial_mean(&mean_pts).map(|m| {
            let dec = m[0].atan2(m[1]).to_degrees().rem_euclid(360.0);
            let inc = m[2].abs().clamp(0.0, 1.0).asin().to_degrees();
            (dec, inc)
        });

        let mut cubes = HashMap::new();
        for i in 0..n {
            if let Some(sl) = slice_of(&d.specs[i].name) {
                let letter = d.specs[i].name.trim().chars().next().unwrap_or('A');
                cubes.insert((sl, letter), core_view::DirCube {
                    dev: devs[i],
                    dec_inc: all_dirs[i],
                    resolved: all_res[i],
                    planes: geo_planes.clone(),
                });
            }
        }

        core_view::DirDraw {
            label: label.to_string(),
            is_k3,
            d_scale,
            mean_dec_inc,
            cubes,
        }
    }

    fn cv_build_param_draw(&self, d: &crate::doc::Doc, param: usize, d_scale: f32) -> core_view::ParamDraw {
        use ams_core::core::slice_of;
        use ams_core::params::{param_values_vol, phase_angle, K1_DEV, K3_DEV, PHASE_ANGLE, REF_VOLUME};

        let n = d.specs.len().min(self.derived.len());
        let mut per_cube: Vec<((u32, char), f64)> = Vec::with_capacity(n);
        for i in 0..n {
            if !d.active.get(i).copied().unwrap_or(true) {
                continue;
            }
            let Some(sl) = slice_of(&d.specs[i].name) else { continue };
            let letter = d.specs[i].name.trim().chars().next().unwrap_or('A');
            let val = match param {
                K1_DEV => self.dev.get(i).map_or(f64::NAN, |v| v[0]),
                K3_DEV => self.dev.get(i).map_or(f64::NAN, |v| v[1]),
                PHASE_ANGLE => phase_angle(d.specs[i].inphase.km, d.specs[i].outphase.km),
                _ => {
                    let dr = &self.derived[i];
                    let ph = if self.out_phase { &d.specs[i].outphase } else { &d.specs[i].inphase };
                    let vol = if d.specs[i].volume_cm3 > 0.0 { d.specs[i].volume_cm3 } else { REF_VOLUME };
                    param_values_vol(dr.km, &dr.axes, ph, vol)[param]
                }
            };
            per_cube.push(((sl, letter), val));
        }

        let cfg = crate::plots::ColorCfg { on: true, param, ..crate::plots::ColorCfg::default() };
        let range = cfg.range(per_cube.iter().map(|&(_, v)| v));
        let mut cubes = HashMap::new();
        for (key, val) in per_cube {
            if let Some(col) = cfg.color(val, range) {
                cubes.insert(key, (val, col));
            }
        }
        core_view::ParamDraw {
            label: PARAM_LABELS[param.min(N_PARAMS - 1)].to_string(),
            lo: range.0,
            hi: range.1,
            palette: cfg.palette,
            d_scale,
            cubes,
        }
    }
}

fn use_sugg_button(ui: &mut Ui, s: &str) -> bool {
    ui.add(egui::Button::new(format!("Search for \u{201c}{s}\u{201d} instead")).min_size(Vec2::new(0.0, 32.0))).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(dir: &str, id: &str, n: usize) -> Found {
        Found { dir: PathBuf::from(dir), rel: dir.to_string(), n, id: id.to_string() }
    }

    #[test]
    fn the_folder_of_the_specimen_is_the_top_suggestion_and_the_neighbours_follow() {
        let list = vec![found("/s/DC26AB012_stitch/DC26AB012_cube_crops", "DC26AB012", 80), found("/s/DC26AB003_stitch/DC26AB003_cube_crops", "DC26AB003", 80), found("/s/DC26AB002_stitch/DC26AB002_cube_crops", "DC26AB002", 89)];
        let r = rank("DC26AB002", &list);
        assert_eq!(r, vec![2, 1, 0]); // exact, then DC26AB003 (number 1 away), then DC26AB012 (10 away)
        assert!(confident("DC26AB002", &list[2]));
        assert!(!confident("DC26AB002", &list[1]));
        // an id with no folder of its own: nothing is sure enough for the automatic matching
        assert!(!confident("DC26AB099", &list[r_top("DC26AB099", &list)]));
    }

    fn r_top(id: &str, list: &[Found]) -> usize {
        rank(id, list)[0]
    }

    #[test]
    fn a_row_takes_its_choice_then_its_saved_link_then_the_automatic_top_folder() {
        let list = vec![found("/a", "X1", 3), found("/b", "X2", 3)];
        let mut row = CvRow { path: PathBuf::from("X1_use.ams"), id: "X1".into(), on: true, cands: vec![0, 1], top_ok: true, manual: None, saved: None };
        assert_eq!(row_pick(&row, &list, false), None); // not selected, not fit-all: left alone
        assert_eq!(row_pick(&row, &list, true), Some(0)); // automatic: top folder
        row.saved = Some(PathBuf::from("/b"));
        assert_eq!(row_pick(&row, &list, true), Some(1)); // the saved link wins over the automatic one
        row.manual = Some(None);
        assert_eq!(row_pick(&row, &list, true), None); // "no link" chosen by hand
        row.manual = Some(Some(PathBuf::from("/a")));
        assert_eq!(row_pick(&row, &list, false), Some(0));
        row.manual = None;
        row.saved = None;
        row.top_ok = false;
        assert_eq!(row_pick(&row, &list, true), None); // closest folder not sure enough
    }

    #[test]
    fn png_tiff_jpg_and_jpeg_are_photos_heic_is_not() {
        for (n, ok) in [("a.png", true), ("a.PNG", true), ("a.tif", true), ("a.TIFF", true), ("a.jpg", true), ("a.JPEG", true), ("a.heic", false), ("a.txt", false)] {
            assert_eq!(photo_rank(Path::new(n)).is_some(), ok, "{n}");
        }
    }

    #[test]
    fn a_folder_is_inferred_from_the_siblings_links_only_when_it_exists_with_the_specimens_photos() {
        let base = std::env::temp_dir().join(format!("cv-infer-test-{}", std::process::id()));
        let scan_dir = base.join("SCAN").join("Kaz_stitch_scan");
        let mk = |id: &str, photos: bool| {
            let d = scan_dir.join(format!("{id}_stitch")).join(format!("{id}_cube_crops"));
            std::fs::create_dir_all(&d).unwrap();
            if photos {
                image::RgbImage::from_pixel(4, 4, image::Rgb([1, 2, 3])).save(d.join(format!("{id}_A1.png"))).unwrap();
            }
            d
        };
        let d13 = mk("ER26PB013", true);
        let d15 = mk("ER26PB015", true);
        mk("ER26PB016", false); // folder exists but holds no photos of its own
        let sib = vec![("ER26PB013".to_string(), d13.clone())];
        assert_eq!(infer_from_siblings("ER26PB015", &sib), Some(d15));
        assert_eq!(infer_from_siblings("ER26PB016", &sib), None); // empty folder: not offered
        assert_eq!(infer_from_siblings("ER26PB099", &sib), None); // no such folder
        assert_eq!(infer_from_siblings("ER26PB013", &sib), None); // the sibling itself is not a candidate
        assert_eq!(infer_from_siblings("", &sib), None);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn one_photo_per_cube_in_the_preferred_format_and_every_format_decodes() {
        let dir = std::env::temp_dir().join(format!("cv-photos-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let img = image::RgbImage::from_pixel(8, 6, image::Rgb([200, 30, 30]));
        for n in ["DC26AB999_A1.jpg", "DC26AB999_A1.png", "DC26AB999_B1.JPEG", "DC26AB999_A2.tiff", "DC26AB999_C3.heic"] {
            if n.ends_with("heic") {
                std::fs::write(dir.join(n), b"x").unwrap();
            } else {
                img.save(dir.join(n)).unwrap();
            }
        }
        let mut got = photos_in(&dir);
        got.sort_by(|a, b| (a.1, a.2).cmp(&(b.1, b.2)));
        let names: Vec<String> = got.iter().map(|g| g.3.file_name().unwrap().to_string_lossy().to_string()).collect();
        assert_eq!(names, ["DC26AB999_A1.png", "DC26AB999_A2.tiff", "DC26AB999_B1.JPEG"]);
        for g in &got {
            let d = open_photo(&g.3).expect("decodes");
            assert_eq!((d.width(), d.height()), (8, 6));
        }
        assert_eq!(scan(&dir, "").1.first().map(|f| f.n), Some(3));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn show_on_cubes_menu_fits_compactly_with_both_columns() {
        let ctx = egui::Context::default();
        let mut frame_t = 0.0f64;
        let hy_labels = [
            ("White mica D2200", true),
            ("Al-OH pos. W2200 shift", true),
            ("ISM, water-rich removed", true),
            ("Fe3+ D900", true),
            ("Fe3+ pos. W900 shift", true),
            ("Chlorite D2250", true),
            ("Chlorite pos. W2250 shift", true),
            ("Zeolite-like H2O D1900", true),
            ("Zeolite H2O W1400 shift", true),
            ("Zeolite H2O W1900 shift", true),
            ("ISM illite->musc.", false),
            ("Epidote D1550", false),
        ];
        let mut step = |events: Vec<egui::Event>| -> (egui::FullOutput, Option<Rect>, Option<Rect>) {
            frame_t += 0.25;
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))), events, time: Some(frame_t), ..Default::default() };
            let mut r_btn = None;
            let mut r_sub = None;
            let mut out = ctx.run_ui(raw, |ui| {
                egui::Area::new(ui.scope_id().with("test_area")).fixed_pos(Pos2::new(320.0, 20.0)).show(ui.ctx(), |ui| {
                    let resp = ui.menu_button("\u{25b8}", |ui| {
                        let _ = ui.button("Link cube folders ...");
                        let sub = ui.menu_button("Show on the cubes", |ui| {
                            ui.horizontal_top(|ui| {
                                ui.vertical(|ui| {
                                    ui.set_min_width(180.0);
                                    ui.set_max_width(240.0);
                                    let _ = ui.radio(false, "Photos");
                                    ui.separator();
                                    let mut shown_other = false;
                                    for (k, &(lbl, in_dash)) in hy_labels.iter().enumerate() {
                                        if !in_dash && !shown_other && k > 0 && hy_labels[k - 1].1 {
                                            shown_other = true;
                                            ui.separator();
                                            ui.label(RichText::new("not printed on the dashboard").weak().small());
                                        }
                                        let _ = ui.radio(k == 0, lbl);
                                    }
                                    ui.separator();
                                    ui.label("Direction layers");
                                    for rlabel in ["Bird's-eye K1", "Bird's-eye K3", "Geographic K1", "Geographic K3"] {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 3.0;
                                            ui.add_sized([92.0, 18.0], egui::Label::new(RichText::new(rlabel).small()));
                                            for short in ["AMS", "AARM", "AIRM"] {
                                                let _ = ui.add(egui::Button::selectable(false, RichText::new(short).small()));
                                            }
                                        });
                                    }
                                    ui.separator();
                                    ui.label(RichText::new("Ctrl+Shift+E next, Ctrl+Shift+Q previous").weak().small());
                                });
                                ui.separator();
                                ui.vertical(|ui| {
                                    ui.label("Rock magnetic parameters (AMS)");
                                    ui.horizontal_top(|ui| {
                                        ui.vertical(|ui| {
                                            ui.set_min_width(96.0);
                                            for g in [0, 1, 5, 6] {
                                                let (title, items) = PARAM_GROUPS[g];
                                                ui.label(title);
                                                for &p in items {
                                                    let _ = ui.add(egui::Button::selectable(false, PARAM_LABELS[p]).min_size(Vec2::new(92.0, 0.0)));
                                                }
                                            }
                                        });
                                        ui.add_space(4.0);
                                        ui.vertical(|ui| {
                                            ui.set_min_width(96.0);
                                            for g in [2, 3, 4] {
                                                let (title, items) = PARAM_GROUPS[g];
                                                ui.label(title);
                                                for &p in items {
                                                    let _ = ui.add(egui::Button::selectable(false, PARAM_LABELS[p]).min_size(Vec2::new(92.0, 0.0)));
                                                }
                                            }
                                        });
                                    });
                                });
                            });
                        });
                        r_sub = Some(sub.response.rect);
                    });
                    r_btn = Some(resp.response.rect);
                });
            });
            out.textures_delta.clear();
            (out, r_btn, r_sub)
        };
        let (_, r1, _) = step(vec![]);
        let p1 = r1.expect("menu button rect").center();
        let _ = step(vec![egui::Event::PointerMoved(p1)]);
        let _ = step(vec![egui::Event::PointerButton { pos: p1, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
        let (_, _, r2) = step(vec![egui::Event::PointerButton { pos: p1, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
        let r2 = r2.or_else(|| step(vec![]).2);
        let p2 = r2.expect("Show on the cubes rect").center();
        let _ = step(vec![egui::Event::PointerMoved(p2)]);
        let _ = step(vec![egui::Event::PointerButton { pos: p2, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
        let _ = step(vec![egui::Event::PointerButton { pos: p2, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
        let (out3, _, _) = step(vec![]);
        let mut found_phase_angle = false;
        let mut max_x = 0.0f32;
        for clipped in &out3.shapes {
            if let egui::epaint::Shape::Text(t) = &clipped.shape {
                let r = t.visual_bounding_rect();
                max_x = max_x.max(r.max.x);
                if t.galley.text() == "Phase_Angle*" {
                    found_phase_angle = true;
                }
            }
        }
        eprintln!("show_on_cubes: found_phase_angle={found_phase_angle}, max_x={max_x}");
        assert!(found_phase_angle, "Phase_Angle* must be visible in Show on the cubes submenu");
        assert!(max_x < 960.0, "submenu must stay compact (<960px from x=320), got max_x={max_x}");
    }

    #[test]
    fn cv_build_dir_draw_builds_aarm_and_airm_birdseye_and_geo_layers() {
        use super::super::aniso_project::{AnisoProject, Cube as ProjCube};
        let mut text = String::new();
        let k_true = [[3.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 1.0]];
        for pos in 1..=6u32 {
            let h = ams_core::airm::position_dir(pos).unwrap();
            let m = ams_core::tensor::mat_vec(&k_true, h);
            text.push_str(&format!(
                "B12       U{pos:<6}  {:>7.3} {:>7.3} {:>7.3}  -2\n",
                m[0] * 100.0,
                m[1] * 100.0,
                m[2] * 100.0
            ));
        }
        let rows = ams_core::airm::parse_jr6_rows(&text).unwrap();
        let t = ams_core::airm::tensors_from_rows(&rows).into_iter().next().unwrap();
        let mut proj = AnisoProject::default();
        proj.cubes.entry("ER001".into()).or_default().insert(
            "B12".into(),
            ProjCube {
                name: "B12".into(),
                aarm: Some(t.clone()),
                airm: Some(t),
                ams: None,
                aarm_orient: Some(ams_core::airm::Jr6Orient { az: 45.0, dip: 10.0, bed: (0.0, 0.0), fold: (0.0, 0.0), params: None }),
                airm_orient: Some(ams_core::airm::Jr6Orient { az: 45.0, dip: 10.0, bed: (0.0, 0.0), fold: (0.0, 0.0), params: None }),
            },
        );
        let ctx = egui::Context::default();
        let mut app = App::create(&ctx, None);
        app.set = None;
        app.sd = Default::default();
        app.aniso_project.activate(proj);
        app.cv.specimen = "ER001".into();
        let doc = crate::doc::Doc {
            path: PathBuf::from("ER001_use.ams"),
            raw: vec![],
            specs: vec![],
            active: vec![],
            selected: vec![],
            modified: false,
            synthetic: true,
            note: None,
        };
        for src in [DirSource::Aarm, DirSource::Airm] {
            for is_geo in [false, true] {
                for is_k3 in [false, true] {
                    let dd = app.cv_build_dir_draw(&doc, "test", is_k3, is_geo, src, 0.65);
                    assert_eq!(dd.cubes.len(), 1, "expected cube B12 for {src:?} geo={is_geo} k3={is_k3}");
                    let dc = dd.cubes.get(&(12, 'B')).expect("key (12, 'B')");
                    assert_eq!(dc.resolved, [true; 3]);
                    assert!(dc.dec_inc[0].0.is_finite() && dc.dec_inc[0].1.is_finite());
                }
            }
        }
    }
}

