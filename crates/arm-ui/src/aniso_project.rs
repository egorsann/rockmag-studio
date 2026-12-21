//! Anisotropy project links, kept with the data and resolved relative to the project.
use std::{collections::{BTreeMap, BTreeSet, HashSet}, path::{Path, PathBuf}};
use arm_core::aniso::{self, AmsSpecimen, RemTensor};
use arm_core::orient::{OrientParams, Orientation};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind { Aarm, Airm, Ams }
impl Kind {
    pub fn token(self) -> &'static str { match self { Self::Aarm => "AARM", Self::Airm => "AIRM", Self::Ams => "AMS" } }
    fn parse(s: &str) -> Option<Self> { match s { "AARM" => Some(Self::Aarm), "AIRM" => Some(Self::Airm), "AMS" => Some(Self::Ams), _ => None } }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link { pub core: String, pub kind: Kind, pub path: PathBuf }
#[derive(Default)]
pub struct Cube { pub name: String, pub aarm: Option<RemTensor>, pub airm: Option<RemTensor>, pub ams: Option<AmsSpecimen>, pub aarm_orient: Option<Orientation>, pub airm_orient: Option<Orientation> }
#[derive(Default)]
pub struct Project { pub path: PathBuf, pub links: Vec<Link>, pub cubes: BTreeMap<String, BTreeMap<String, Cube>>, pub warnings: Vec<String>, original: Option<Vec<u8>> }

fn canonical(core: &str, name: &str) -> String {
    let n = name.trim().trim_matches(|c: char| !c.is_ascii_alphanumeric()).to_uppercase();
    match n.split_once('_') {
        Some((p, r)) if (!p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())) || p == core => r.to_string(),
        _ => n,
    }
}
pub fn discover_project(start: &Path) -> Option<PathBuf> {
    for dir in start.ancestors().take(6) {
        let entries = match std::fs::read_dir(dir) { Ok(v) => v, Err(_) => continue };
        let mut found = Vec::new();
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_file()) && entry.file_name().to_string_lossy().to_ascii_lowercase().ends_with("_anisotropy_rockmag_dependancy.json") { found.push(entry.path()); }
        }
        if found.len() == 1 { return found.pop(); }
        if !found.is_empty() { return None; }
    }
    None
}
/// Discover working files only. Raw and backup folders are never scanned.
fn scan_working_files(root: &Path) -> Result<Vec<Link>, String> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<Link>) -> Result<(), String> {
        if depth > 12 { return Ok(()); }
        for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name().to_string_lossy().to_lowercase();
            let ty = entry.file_type().map_err(|e| e.to_string())?;
            if ty.is_dir() {
                if !name.starts_with('.') && !name.contains("backup") && !name.ends_with("_raw") && name != "target" {
                    walk(&entry.path(), depth + 1, out)?;
                }
            } else if ty.is_file() {
                let kind = if name.ends_with("_use.jr6") && name.contains("_aarm") { Some(Kind::Aarm) }
                    else if name.ends_with("_use.jr6") && name.contains("_airm") { Some(Kind::Airm) }
                    else if name.ends_with("_use.ams") { Some(Kind::Ams) } else { None };
                if let Some(kind) = kind {
                    let stem = entry.path().file_stem().unwrap_or_default().to_string_lossy().to_string();
                    let core = aniso::core_of(&stem).to_uppercase();
                    if !core.is_empty() { out.push(Link { core, kind, path: entry.path() }); }
                }
            }
        }
        Ok(())
    }
    let mut found = Vec::new(); walk(root, 0, &mut found)?;
    let cores: std::collections::BTreeSet<_> = found.iter().filter(|l| l.kind != Kind::Ams).map(|l| l.core.clone()).collect();
    found.retain(|l| l.kind != Kind::Ams || cores.contains(&l.core));
    found.sort_by(|a,b| (&a.core,a.kind,&a.path).cmp(&(&b.core,b.kind,&b.path)));
    Ok(found)
}
fn relative_path(root: &Path, target: &Path) -> PathBuf {
    let a: Vec<_> = root.components().collect();
    let b: Vec<_> = target.components().collect();
    let shared = a.iter().zip(&b).take_while(|(x,y)| x == y).count();
    if shared == 0 { return target.to_path_buf(); }
    let mut result = PathBuf::new();
    for _ in shared..a.len() { result.push(".."); }
    for component in &b[shared..] { result.push(component.as_os_str()); }
    result
}
impl Project {
    pub fn read(path: &Path, default_params: [i32; 4]) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let v: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if v.get("type").and_then(|v| v.as_str()) != Some("rockmag_anisotropy_project_v1") { return Err("Not a RockMag anisotropy project".into()); }
        let root = path.parent().ok_or("Project has no parent folder")?;
        let mut links = vec![];
        for l in v.get("links").and_then(|v| v.as_array()).ok_or("Project has no links")? {
            let core = l.get("core").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).ok_or("Missing core")?.to_uppercase();
            let kind = l.get("kind").and_then(|v| v.as_str()).and_then(Kind::parse).ok_or("Invalid link kind")?;
            let relative = l.get("path").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).ok_or("Missing path")?;
            let p = PathBuf::from(relative);
            links.push(Link { core, kind, path: if p.is_absolute() { p } else { root.join(p) } });
        }
        let mut project = Self::load(path.to_owned(), links, default_params)?;
        project.original = Some(bytes);
        Ok(project)
    }
    pub fn load(path: PathBuf, links: Vec<Link>, default_params: [i32; 4]) -> Result<Self, String> {
        let mut p = Project { path, links, ..Default::default() };
        let mut unique = std::collections::BTreeSet::new();
        for link in &p.links {
            if !unique.insert((link.core.clone(), link.kind)) { return Err(format!("More than one {} file for {}. Choose one file per type.", link.kind.token(), link.core)); }
            if link.kind == Kind::Ams {
                let recs = aniso::read_ams_file(&link.path).map_err(|e| format!("{}: {e}", link.path.display()))?;
                for rec in recs {
                    let name = canonical(&link.core, &rec.name); if name.is_empty() { continue; }
                    let cube = p.cubes.entry(link.core.clone()).or_default().entry(name.clone()).or_default();
                    cube.name = name; if cube.ams.is_none() { cube.ams = Some(rec); } else { p.warnings.push(format!("Repeated AMS cube {} in {}; using the first record", cube.name, link.path.display())); }
                }
            } else {
                let bytes = std::fs::read(&link.path).map_err(|e| format!("{}: {e}", link.path.display()))?;
                let rows = arm_core::jr6::parse_rows(&arm_core::rs3::decode_text(&bytes)).map_err(|e| format!("{}: {e}", link.path.display()))?;
                for row in &rows {
                    if aniso::position_of(&row.step).is_some() {
                        let name = canonical(&link.core, &row.name);
                        if !name.is_empty() { let cube = p.cubes.entry(link.core.clone()).or_default().entry(name.clone()).or_default(); cube.name = name; }
                    }
                }
                let valid = aniso::anisotropy_specimens(&rows);
                let fit_rows: Vec<_> = rows.iter().filter(|r| valid.contains(&r.name)).cloned().collect();
                let tensors = aniso::tensors_from_rows(&fit_rows);
                if tensors.is_empty() { p.warnings.push(format!("No fitted tensors in {}", link.path.display())); }
                for t in tensors {
                    let name = canonical(&link.core, &t.name); let row = rows.iter().find(|r| canonical(&link.core, &r.name) == name);
                    let orient = row.map(|r| { let nz = |x: (f64,f64)| if x == (0.,0.) { None } else { Some(x) }; Orientation { params: OrientParams { p: r.params.unwrap_or(default_params) }, spec: nz((r.az,r.dip)), bedding: nz(r.bed), fold: nz(r.fold) } });
                    let cube = p.cubes.entry(link.core.clone()).or_default().entry(name.clone()).or_default(); cube.name = name;
                    if link.kind == Kind::Aarm { cube.aarm_orient = orient; } else { cube.airm_orient = orient; }
                    let slot = if link.kind == Kind::Aarm { &mut cube.aarm } else { &mut cube.airm };
                    if slot.replace(t).is_some() { return Err(format!("Duplicate cube in {}", link.path.display())); }
                }
            }
        }
        Ok(p)
    }
    pub fn save(&self) -> Result<(), String> {
        let root = self.path.parent().ok_or("Project has no parent folder")?;
        let links: Vec<_> = self.links.iter().map(|l| { let relative = relative_path(root, &l.path); let path = relative.to_string_lossy().replace('\\', "/"); serde_json::json!({"core":l.core,"kind":l.kind.token(),"path":path}) }).collect();
        let bytes = serde_json::to_vec_pretty(&serde_json::json!({"type":"rockmag_anisotropy_project_v1","links":links})).map_err(|e| e.to_string())?;
        use std::io::Write;
        if let Some(original) = &self.original {
            if std::fs::read(&self.path).map_err(|e| e.to_string())? != *original { return Err("The project changed on disk. Reopen it before saving.".into()); }
            let temp = self.path.with_extension(format!("json.{}.new", std::process::id()));
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp).map_err(|e| e.to_string())?;
            f.write_all(&bytes).and_then(|_| f.sync_all()).map_err(|e| e.to_string())?;
            if std::fs::read(&self.path).map_err(|e| e.to_string())? != *original { return Err(format!("The project changed while saving. The proposed links remain in {}", temp.display())); }
            std::fs::rename(&temp, &self.path).map_err(|e| format!("Could not replace the project; proposed links remain in {}: {e}", temp.display()))
        } else {
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&self.path).map_err(|e| format!("{}: {e}", self.path.display()))?;
            f.write_all(&bytes).map_err(|e| e.to_string())
        }
    }
}

pub struct Workspace {
    pub project: Option<Project>, draft: Vec<Link>, setup: bool, editing: bool,
    scan_root: Option<PathBuf>, setup_filter: String, setup_status: String,
    pub enabled: bool, pub core: String, pub cube: String, pub synced_core: String,
    pub show: [bool; 3], initialised: bool, pub message: String,
    pub selected_cores: std::collections::BTreeSet<String>,
    pub selected_cubes: std::collections::BTreeSet<(String, String)>,
    core_anchor: Option<String>, cube_anchor: Option<(String, String)>,
    core_drag: Option<(usize, bool, std::collections::BTreeSet<String>, std::collections::BTreeSet<(String, String)>)>,
}
impl Default for Workspace {
    fn default() -> Self {
        Self { project: None, draft: Vec::new(), setup: false, editing: false, scan_root: None, setup_filter: String::new(), setup_status: String::new(), enabled: false, core: String::new(), cube: String::new(), synced_core: String::new(), show: [true; 3], initialised: false, message: String::new(), selected_cores: Default::default(), selected_cubes: Default::default(), core_anchor: None, cube_anchor: None, core_drag: None }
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
        format!("{pref}_anisotropy_rockmag_dependancy.json")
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
        (Some(parent), Some(file)) => format!("{}/{}", parent.to_string_lossy(), file.to_string_lossy()),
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
        !self.empty_cores.is_empty() || !self.duplicates.is_empty() || !self.missing_files.is_empty()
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
        out.summary.push(format!("Missing specimen ID (n={})", out.empty_cores.len()));
    }
    for ((core, kind), idxs) in buckets {
        if idxs.len() > 1 {
            out.summary.push(format!("Duplicate {} for {core} (n={})", kind.token(), idxs.len()));
            for idx in idxs {
                out.duplicates.insert(idx);
            }
        }
    }
    if !out.missing_files.is_empty() {
        out.summary.push(format!("Missing file on disk (n={})", out.missing_files.len()));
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
impl Workspace {
    fn cube_is_visible(&self, c: &Cube) -> bool {
        (self.show[0] && c.aarm.is_some()) || (self.show[1] && c.airm.is_some()) || (self.show[2] && c.ams.is_some())
    }
    pub fn visible_names_of(&self, core: &str) -> Vec<String> {
        self.project
            .as_ref()
            .and_then(|p| p.cubes.get(core))
            .map(|cubes| cubes.iter().filter(|(_, c)| self.cube_is_visible(c)).map(|(name, _)| name.clone()).collect())
            .unwrap_or_default()
    }
    pub fn visible_names(&self) -> Vec<String> {
        self.visible_names_of(&self.core)
    }
    pub fn ordered_visible_cube_keys(&self) -> Vec<(String, String)> {
        let Some(p) = &self.project else { return Vec::new(); };
        let mut out = Vec::new();
        for core in &self.selected_cores {
            if let Some(cubes) = p.cubes.get(core) {
                for (name, c) in cubes {
                    if self.cube_is_visible(c) {
                        out.push((core.clone(), name.clone()));
                    }
                }
            }
        }
        out
    }
    pub fn close_modal(&mut self) -> bool {
        if self.setup {
            self.setup = false;
            true
        } else {
            false
        }
    }
    pub fn activate(&mut self, p: Project) {
        self.core = p.cubes.keys().next().cloned().unwrap_or_default();
        self.cube = p.cubes.get(&self.core).and_then(|m| m.keys().next()).cloned().unwrap_or_default();
        self.selected_cores = if self.core.is_empty() { Default::default() } else { [self.core.clone()].into_iter().collect() };
        self.selected_cubes = if self.core.is_empty() || self.cube.is_empty() { Default::default() } else { [(self.core.clone(), self.cube.clone())].into_iter().collect() };
        self.core_anchor = if self.core.is_empty() { None } else { Some(self.core.clone()) };
        self.cube_anchor = if self.core.is_empty() || self.cube.is_empty() { None } else { Some((self.core.clone(), self.cube.clone())) };
        self.core_drag = None;
        self.message = p.warnings.join("\n");
        self.project = Some(p);
        self.synced_core.clear();
        self.enabled = true;
    }
    pub fn reload(&mut self, default_params: [i32; 4]) {
        let Some(path) = self.project.as_ref().map(|p| p.path.clone()) else { return; };
        match Project::read(&path, default_params) {
            Ok(p) => {
                let prev_core = self.core.clone();
                let prev_cube = self.cube.clone();
                let prev_cores = self.selected_cores.clone();
                let prev_cubes = self.selected_cubes.clone();
                self.core = if p.cubes.contains_key(&prev_core) { prev_core } else { p.cubes.keys().next().cloned().unwrap_or_default() };
                self.cube = p
                    .cubes
                    .get(&self.core)
                    .and_then(|m| if m.contains_key(&prev_cube) { Some(prev_cube) } else { m.keys().next().cloned() })
                    .unwrap_or_default();
                let kept_cores: std::collections::BTreeSet<_> = prev_cores.into_iter().filter(|c| p.cubes.contains_key(c)).collect();
                self.selected_cores = if !kept_cores.is_empty() {
                    kept_cores
                } else if !self.core.is_empty() {
                    [self.core.clone()].into_iter().collect()
                } else {
                    Default::default()
                };
                self.selected_cubes = prev_cubes
                    .into_iter()
                    .filter(|(c, n)| self.selected_cores.contains(c) && p.cubes.get(c).is_some_and(|m| m.contains_key(n)))
                    .collect();
                self.core_anchor = self.core_anchor.clone().filter(|c| p.cubes.contains_key(c)).or_else(|| (!self.core.is_empty()).then(|| self.core.clone()));
                self.cube_anchor = self.cube_anchor.clone().filter(|(c, n)| p.cubes.get(c).is_some_and(|m| m.contains_key(n)));
                self.core_drag = None;
                self.message = p.warnings.join("\n");
                self.project = Some(p);
                self.synced_core.clear();
            }
            Err(e) => self.message = format!("Could not reload project: {e}"),
        }
    }
    pub fn select_core(&mut self, core: &str, modifiers: egui::Modifiers) {
        let Some(p) = &self.project else { return; };
        let additive = modifiers.ctrl || modifiers.command;
        if modifiers.shift {
            let keys: Vec<_> = p.cubes.keys().cloned().collect();
            let anchor = self.core_anchor.as_deref().unwrap_or(core);
            if let (Some(a), Some(b)) = (keys.iter().position(|x| x == anchor), keys.iter().position(|x| x == core)) {
                if !additive {
                    self.selected_cores.clear();
                    self.selected_cubes.clear();
                }
                for c in &keys[a.min(b)..=a.max(b)] {
                    self.selected_cores.insert(c.clone());
                    if let Some(cubes) = p.cubes.get(c) {
                        for name in cubes.keys() {
                            self.selected_cubes.insert((c.clone(), name.clone()));
                        }
                    }
                }
            }
            self.core = core.to_string();
            self.cube = p.cubes.get(core).and_then(|x| x.keys().next()).cloned().unwrap_or_default();
            return;
        } else if additive {
            if self.selected_cores.remove(core) {
                self.selected_cubes.retain(|(c, _)| c != core);
            } else {
                self.selected_cores.insert(core.to_string());
                if let Some(cubes) = p.cubes.get(core) {
                    for name in cubes.keys() {
                        self.selected_cubes.insert((core.to_string(), name.clone()));
                    }
                }
            }
            self.core = core.to_string();
            self.cube = p.cubes.get(core).and_then(|x| x.keys().next()).cloned().unwrap_or_default();
            self.core_anchor = Some(core.to_string());
        } else {
            self.selected_cores.clear();
            self.selected_cores.insert(core.to_string());
            self.selected_cubes.clear();
            self.core = core.to_string();
            let first = p
                .cubes
                .get(core)
                .and_then(|x| x.iter().find(|(_, c)| self.cube_is_visible(c)).or_else(|| x.iter().next()).map(|(n, _)| n.clone()))
                .unwrap_or_default();
            self.cube = first.clone();
            if !first.is_empty() {
                self.selected_cubes.insert((self.core.clone(), first));
                self.cube_anchor = Some((self.core.clone(), self.cube.clone()));
            } else {
                self.cube_anchor = None;
            }
            self.core_anchor = Some(core.to_string());
        }
    }
    pub fn select_cube(&mut self, name: &str, modifiers: egui::Modifiers) {
        let core = self.core.clone();
        self.select_cube_in_core(&core, name, modifiers);
    }
    pub fn select_cube_in_core(&mut self, core: &str, name: &str, modifiers: egui::Modifiers) {
        let key = (core.to_string(), name.to_string());
        self.selected_cores.insert(core.to_string());
        if modifiers.shift {
            let anchor = self.cube_anchor.clone().unwrap_or_else(|| key.clone());
            if anchor.0 == core {
                let visible = self.visible_names_of(core);
                if let (Some(a), Some(b)) = (visible.iter().position(|n| n == &anchor.1), visible.iter().position(|n| n == name)) {
                    if !(modifiers.ctrl || modifiers.command) {
                        // keep selections in other cores untouched; extend within anchor..=target
                    }
                    for n in &visible[a.min(b)..=a.max(b)] {
                        self.selected_cubes.insert((core.to_string(), n.clone()));
                    }
                } else {
                    self.selected_cubes.insert(key.clone());
                }
            } else {
                let keys = self.ordered_visible_cube_keys();
                if let (Some(a), Some(b)) = (keys.iter().position(|k| k == &anchor), keys.iter().position(|k| k == &key)) {
                    for k in &keys[a.min(b)..=a.max(b)] {
                        self.selected_cubes.insert(k.clone());
                    }
                } else {
                    self.selected_cubes.insert(key.clone());
                }
            }
            self.core = core.to_string();
            self.cube = name.to_string();
            return;
        } else if modifiers.ctrl || modifiers.command {
            if !self.selected_cubes.remove(&key) {
                self.selected_cubes.insert(key.clone());
            }
        } else {
            let was_only = self.selected_cubes.len() == 1 && self.selected_cubes.contains(&key);
            self.selected_cubes.clear();
            if !was_only {
                self.selected_cubes.insert(key.clone());
            }
        }
        self.core = core.to_string();
        self.cube = name.to_string();
        self.cube_anchor = Some(key);
    }
    pub fn select_cube_in_order(&mut self, name: &str, order: &[String], modifiers: egui::Modifiers) {
        let core = self.core.clone();
        self.selected_cores.insert(core.clone());
        if modifiers.shift {
            if let Some(anchor) = self.cube_anchor.as_ref().filter(|(c, _)| c == &core) {
                if let (Some(a), Some(b)) = (order.iter().position(|n| n == &anchor.1), order.iter().position(|n| n == name)) {
                    for n in &order[a.min(b)..=a.max(b)] {
                        self.selected_cubes.insert((core.clone(), n.clone()));
                    }
                    self.cube = name.to_string();
                    return;
                }
            }
        }
        self.select_cube_in_core(&core, name, modifiers);
    }
    pub fn select_all_visible(&mut self) {
        let keys = self.ordered_visible_cube_keys();
        self.selected_cubes = keys.into_iter().collect();
    }
    pub fn invert_selection(&mut self) {
        let keys = self.ordered_visible_cube_keys();
        for key in keys {
            if !self.selected_cubes.remove(&key) {
                self.selected_cubes.insert(key);
            }
        }
    }
    pub fn clear_cube_selection(&mut self) {
        self.selected_cubes.clear();
    }
    pub fn apply_band_cubes(&mut self, keys: Vec<(String, String)>, additive: bool) {
        if !additive {
            self.selected_cubes.clear();
        }
        if let Some(first) = keys.first().cloned() {
            for k in keys {
                self.selected_cores.insert(k.0.clone());
                self.selected_cubes.insert(k);
            }
            self.core = first.0.clone();
            self.cube = first.1.clone();
            self.cube_anchor = Some(first);
        }
    }
    pub fn step_core(&mut self, delta: i32) -> bool {
        let Some(p) = &self.project else { return false; };
        let keys: Vec<_> = p.cubes.keys().cloned().collect();
        if keys.is_empty() {
            return false;
        }
        let cur = keys.iter().position(|c| c == &self.core).unwrap_or(0) as i32;
        let next = (cur + delta).clamp(0, keys.len() as i32 - 1) as usize;
        if keys[next] == self.core {
            return false;
        }
        let target = keys[next].clone();
        self.select_core(&target, egui::Modifiers::NONE);
        true
    }
    fn pick_links(&mut self, kind: Kind) {
        let mut dialog = crate::fdialog::FileDialog::new().set_title(format!("Select {} files", kind.token()));
        dialog = match kind {
            Kind::Aarm | Kind::Airm => dialog.add_filter("JR6 files", &["jr6", "JR6"]),
            Kind::Ams => dialog.add_filter("AMS files", &["ams", "AMS"]),
        };
        if let Some(dir) = self.scan_root.clone().or_else(|| self.project.as_ref().and_then(|p| p.path.parent().map(Path::to_path_buf))) {
            dialog = dialog.set_directory(dir);
        }
        if let Some(files) = dialog.pick_files() {
            let found: Vec<Link> = files
                .into_iter()
                .map(|path| {
                    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    let core = aniso::core_of(&stem).to_ascii_uppercase();
                    Link { core, kind, path }
                })
                .collect();
            let total = found.len();
            let added = merge_scanned_links(&mut self.draft, found);
            self.message.clear();
            self.setup_status = if added == total {
                format!("Added n={added} {} file(s).", kind.token())
            } else {
                format!("Added n={added} of n={total} {} file(s) (duplicates skipped).", kind.token())
            };
        }
    }
    pub fn sidebar(&mut self, ui: &mut egui::Ui, params: [i32; 4], browser_open: &mut bool) {
        if !self.initialised { self.show = [true; 3]; self.initialised = true; }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            if self.enabled {
                ui.menu_button("Project \u{25be}", |ui| {
                    if ui.button("New project\u{2026}").clicked() {
                        self.draft.clear();
                        self.message.clear();
                        self.setup_status.clear();
                        self.setup_filter.clear();
                        self.scan_root = None;
                        self.editing = false;
                        self.setup = true;
                        ui.close();
                    }
                    if ui.button("Open project\u{2026}").clicked() {
                        if let Some(path) = crate::fdialog::FileDialog::new().set_title("Open anisotropy project").add_filter("JSON", &["json"]).pick_file() {
                            match Project::read(&path, params) { Ok(p) => self.activate(p), Err(e) => self.message = e }
                        }
                        ui.close();
                    }
                    if ui.button("Edit links\u{2026}").clicked() {
                        if let Some(p) = &self.project {
                            self.draft = p.links.clone();
                            self.scan_root = p.path.parent().map(Path::to_path_buf);
                            self.message.clear();
                            self.setup_status.clear();
                            self.setup_filter.clear();
                            self.editing = true;
                            self.setup = true;
                        }
                        ui.close();
                    }
                    if ui.button("Reload project").clicked() {
                        self.reload(params);
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Close project").clicked() {
                        self.enabled = false; self.project = None; self.synced_core.clear();
                        ui.close();
                    }
                });
            } else {
                if ui.button("New project\u{2026}").clicked() {
                    self.draft.clear();
                    self.message.clear();
                    self.setup_status.clear();
                    self.setup_filter.clear();
                    self.scan_root = None;
                    self.editing = false;
                    self.setup = true;
                }
                if ui.button("Open project\u{2026}").clicked() {
                    if let Some(path) = crate::fdialog::FileDialog::new().set_title("Open anisotropy project").add_filter("JSON", &["json"]).pick_file() {
                        match Project::read(&path, params) { Ok(p) => self.activate(p), Err(e) => self.message = e }
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("\u{ab}").on_hover_text("Hide sidebar  Ctrl+B").clicked() {
                    *browser_open = false;
                }
            });
        });
        if !self.message.is_empty() { ui.colored_label(egui::Color32::LIGHT_RED, &self.message); }
        if let Some(p) = &self.project {
            let fname = p.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.path.display().to_string());
            ui.add(egui::Label::new(egui::RichText::new(fname).small().weak()).truncate())
                .on_hover_text(p.path.display().to_string());
            ui.separator();
            ui.horizontal(|ui| {
                ui.strong(format!("Specimens (n={})", p.cubes.len()));
                crate::app::info_icon(
                    ui,
                    "Cores linked in this anisotropy project.\nClick selects one core; Ctrl+click toggles cores to compare together; Shift+click selects a range; left-click drag sweeps across rows.",
                );
            });
            let cores: Vec<_> = p.cubes.iter().map(|(core, cubes)| (core.clone(), cubes.len())).collect();
            let mods = ui.input(|i| i.modifiers);
            let down = ui.input(|i| i.pointer.primary_down());
            let pointer = ui.input(|i| i.pointer.interact_pos());
            if !down {
                self.core_drag = None;
            }
            const ROW_H: f32 = 22.0;
            let mut started: Option<usize> = None;
            let mut clicked: Option<usize> = None;
            let mut hot: Option<usize> = None;
            egui::ScrollArea::vertical().id_salt("aniso_project_cubes").auto_shrink([false, false]).show_rows(ui, ROW_H, cores.len(), |ui, range| {
                for pos in range {
                    let (core, count) = &cores[pos];
                    let (rect, resp) = ui.allocate_exact_size(egui::Vec2::new(ui.available_width().max(40.0), ROW_H), egui::Sense::click_and_drag());
                    let sel = self.selected_cores.contains(core);
                    let cur = self.core == *core;
                    let v = ui.visuals();
                    let bg = if sel {
                        v.selection.bg_fill
                    } else if resp.hovered() {
                        v.widgets.hovered.weak_bg_fill
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    if bg != egui::Color32::TRANSPARENT {
                        ui.painter().rect_filled(rect.shrink2(egui::Vec2::new(1.0, 0.5)), 3.0, bg);
                    }
                    if sel {
                        let bar = egui::Rect::from_min_max(rect.min + egui::Vec2::new(1.0, 2.5), egui::Pos2::new(rect.min.x + 4.0, rect.max.y - 2.5));
                        ui.painter().rect_filled(bar, 1.0, v.selection.stroke.color);
                    }
                    let col = if sel || cur { v.strong_text_color() } else { v.text_color() };
                    let text = format!("{core} (n={count})");
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(egui::Rect::from_min_max(egui::Pos2::new(rect.min.x + 8.0, rect.min.y), rect.max))
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    child.add(egui::Label::new(egui::RichText::new(text).color(col).strong()).truncate().selectable(false));
                    let resp = resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Click to select specimen; Ctrl+click toggles; Shift+click selects a range; drag sweeps across rows");
                    if resp.drag_started() {
                        started = Some(pos);
                    } else if resp.clicked() {
                        clicked = Some(pos);
                    }
                    if pointer.is_some_and(|pt| rect.contains(pt)) {
                        hot = Some(pos);
                    }
                }
            });
            if let Some(pos) = started {
                let additive = mods.ctrl || mods.command;
                let base_cores = if additive { self.selected_cores.clone() } else { Default::default() };
                let base_cubes = if additive { self.selected_cubes.clone() } else { Default::default() };
                self.core_drag = Some((pos, additive, base_cores, base_cubes));
            }
            if down && self.core_drag.is_some() {
                if let (Some(d), Some(cur_pos)) = (&self.core_drag, hot) {
                    let (lo, hi) = (d.0.min(cur_pos), d.0.max(cur_pos));
                    let mut new_cores = d.2.clone();
                    let mut new_cubes = d.3.clone();
                    if let Some(p) = &self.project {
                        for (c, _) in &cores[lo..=hi] {
                            new_cores.insert(c.clone());
                            if let Some(cubes) = p.cubes.get(c) {
                                for name in cubes.keys() {
                                    new_cubes.insert((c.clone(), name.clone()));
                                }
                            }
                        }
                    }
                    self.selected_cores = new_cores;
                    self.selected_cubes = new_cubes;
                    self.core = cores[cur_pos].0.clone();
                    self.core_anchor = Some(cores[d.0].0.clone());
                }
            } else if let Some(pos) = clicked {
                let core = cores[pos].0.clone();
                self.select_core(&core, mods);
            }
        }
        if self.setup {
            self.setup_window(ui.ctx(), params);
        }
    }

    fn setup_window(&mut self, ctx: &egui::Context, params: [i32; 4]) {
        let title = if self.editing { "Edit anisotropy project links" } else { "New anisotropy project" };
        let base_dir = self
            .scan_root
            .clone()
            .or_else(|| self.project.as_ref().and_then(|p| p.path.parent().map(Path::to_path_buf)));
        let mut close_win = false;

        egui::Window::new(title)
            .id(egui::Id::unique("aniso_project_setup"))
            .collapsible(false)
            .resizable(true)
            .default_size([720.0, 560.0])
            .min_width(520.0)
            .min_height(360.0)
            .show(ctx, |ui| {
                let dark = ui.visuals().dark_mode;
                let good_col = if dark { egui::Color32::from_rgb(80, 200, 120) } else { egui::Color32::from_rgb(24, 130, 62) };
                let warn_col = if dark { egui::Color32::from_rgb(240, 180, 60) } else { egui::Color32::from_rgb(185, 110, 0) };
                let err_col = if dark { egui::Color32::from_rgb(240, 105, 105) } else { egui::Color32::from_rgb(195, 40, 40) };
                let kind_col = |k: Kind| match k {
                    Kind::Aarm => if dark { egui::Color32::from_rgb(235, 105, 105) } else { egui::Color32::from_rgb(170, 28, 28) },
                    Kind::Airm => if dark { egui::Color32::from_rgb(95, 205, 125) } else { egui::Color32::from_rgb(22, 125, 52) },
                    Kind::Ams => if dark { egui::Color32::from_rgb(120, 175, 250) } else { egui::Color32::from_rgb(28, 78, 175) },
                };

                // --- Step 1: Choose files ---
                ui.horizontal(|ui| {
                    ui.strong("1. Choose files");
                    crate::app::info_icon(
                        ui,
                        "Scans for *_use.jr6 (AARM / AIRM) and *_use.ams working files while skipping raw and backup folders, or add individual files below. Rescanning merges new files without removing files you already added. Links are stored relative to the project JSON so the folder stays portable.",
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button("Scan folder\u{2026}")
                        .on_hover_text("Find *_use.jr6 and *_use.ams working files (skips raw and backup folders)")
                        .clicked()
                    {
                        let mut dlg = crate::fdialog::FileDialog::new().set_title("Folder containing anisotropy data");
                        if let Some(ref d) = base_dir {
                            dlg = dlg.set_directory(d);
                        }
                        if let Some(root) = dlg.pick_folder() {
                            match scan_working_files(&root) {
                                Ok(found) => {
                                    let total = found.len();
                                    let added = merge_scanned_links(&mut self.draft, found);
                                    self.scan_root = Some(root);
                                    self.message.clear();
                                    self.setup_status = if total == 0 {
                                        "No matching *_use.jr6 or *_use.ams files were found.".into()
                                    } else {
                                        format!("Found n={total} working file(s) (added n={added}).")
                                    };
                                }
                                Err(e) => self.message = e,
                            }
                        }
                    }
                    for kind in [Kind::Aarm, Kind::Airm, Kind::Ams] {
                        if ui.button(format!("Add {}\u{2026}", kind.token())).clicked() {
                            self.pick_links(kind);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(!self.draft.is_empty(), egui::Button::new("Clear"))
                            .on_hover_text("Remove all draft links")
                            .clicked()
                        {
                            self.draft.clear();
                            self.setup_status.clear();
                            self.message.clear();
                        }
                    });
                });
                if let Some(ref d) = base_dir {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!("Folder: {}", d.display())).weak().small().monospace(),
                        )
                        .truncate(),
                    )
                    .on_hover_text(d.display().to_string());
                }
                if !self.setup_status.is_empty() {
                    ui.label(egui::RichText::new(&self.setup_status).small().color(if self.draft.is_empty() { warn_col } else { good_col }));
                }

                ui.add_space(6.0);
                ui.separator();

                // --- Step 2: Review specimens & links ---
                let validation = validate_draft(&self.draft);
                let mut grouped: BTreeMap<String, Vec<usize>> = BTreeMap::new();
                let mut type_counts = [0usize; 3];
                for (i, link) in self.draft.iter().enumerate() {
                    let key = link.core.trim().to_ascii_uppercase();
                    grouped.entry(key).or_default().push(i);
                    let ti = match link.kind { Kind::Aarm => 0, Kind::Airm => 1, Kind::Ams => 2 };
                    type_counts[ti] += 1;
                }
                let n_cores = grouped.len();

                ui.horizontal(|ui| {
                    ui.strong(format!("2. Review specimens (n={n_cores}, n={} files)", self.draft.len()));
                    crate::app::info_icon(
                        ui,
                        "Each specimen can link one AARM, one AIRM, and one AMS file. Edit a specimen ID to regroup a file, or click \u{d7} to remove a link.",
                    );
                    if n_cores > 4 || !self.setup_filter.is_empty() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !self.setup_filter.is_empty() && ui.small_button("\u{d7}").on_hover_text("Clear filter").clicked() {
                                self.setup_filter.clear();
                            }
                            ui.add(
                                egui::TextEdit::singleline(&mut self.setup_filter)
                                    .hint_text("filter")
                                    .desired_width(130.0),
                            );
                        });
                    }
                });
                if !self.draft.is_empty() {
                    ui.label(
                        egui::RichText::new(format!(
                            "AARM (n={})  \u{b7}  AIRM (n={})  \u{b7}  AMS (n={})",
                            type_counts[0], type_counts[1], type_counts[2]
                        ))
                        .small()
                        .weak(),
                    );
                }
                if validation.has_errors() {
                    egui::Frame::group(ui.style())
                        .stroke(egui::Stroke::new(1.0, err_col))
                        .inner_margin(egui::Vec2::new(8.0, 5.0))
                        .show(ui, |ui| {
                            ui.colored_label(err_col, egui::RichText::new(validation.summary.join("  \u{b7}  ")).small());
                        });
                }

                let mut remove: Option<usize> = None;
                let filter_lc = self.setup_filter.trim().to_ascii_lowercase();
                egui::ScrollArea::vertical()
                    .id_salt("aniso_setup_groups")
                    .max_height(310.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.draft.is_empty() {
                            egui::Frame::group(ui.style())
                                .inner_margin(egui::Vec2::new(12.0, 14.0))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(
                                            "No files linked yet. Scan your project folder or add AARM, AIRM, or AMS files above.",
                                        )
                                        .weak(),
                                    );
                                });
                            return;
                        }
                        for (core_key, mut idxs) in grouped {
                            let display_core = if core_key.is_empty() { "(no specimen ID)" } else { core_key.as_str() };
                            if !filter_lc.is_empty()
                                && !display_core.to_ascii_lowercase().contains(&filter_lc)
                                && !idxs.iter().any(|&i| {
                                    self.draft[i]
                                        .path
                                        .file_name()
                                        .is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().contains(&filter_lc))
                                })
                            {
                                continue;
                            }
                            idxs.sort_by(|&a, &b| {
                                (self.draft[a].kind, &self.draft[a].path)
                                    .cmp(&(self.draft[b].kind, &self.draft[b].path))
                            });
                            let mut counts = [0usize; 3];
                            for &i in &idxs {
                                let ti = match self.draft[i].kind { Kind::Aarm => 0, Kind::Airm => 1, Kind::Ams => 2 };
                                counts[ti] += 1;
                            }
                            let has_card_issue = idxs.iter().any(|i| {
                                validation.empty_cores.contains(i)
                                    || validation.duplicates.contains(i)
                                    || validation.missing_files.contains(i)
                            });
                            let frame = egui::Frame::group(ui.style()).inner_margin(egui::Vec2::new(8.0, 6.0));
                            let frame = if has_card_issue {
                                frame.stroke(egui::Stroke::new(1.0, err_col.gamma_multiply(0.85)))
                            } else {
                                frame
                            };
                            frame.show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let hdr_col = if core_key.is_empty() { err_col } else { ui.visuals().strong_text_color() };
                                    ui.label(egui::RichText::new(display_core).strong().color(hdr_col));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        for (ti, kind) in [Kind::Ams, Kind::Airm, Kind::Aarm].into_iter().enumerate() {
                                            let c = counts[2 - ti];
                                            let (lbl, col) = match c {
                                                0 => (format!("\u{2014} {}", kind.token()), ui.visuals().weak_text_color()),
                                                1 => (format!("\u{2713} {}", kind.token()), good_col),
                                                _ => (format!("! {} (n={c})", kind.token()), err_col),
                                            };
                                            ui.label(egui::RichText::new(lbl).small().color(col));
                                        }
                                    });
                                });
                                ui.add_space(2.0);
                                for i in idxs {
                                    let is_empty = validation.empty_cores.contains(&i);
                                    let is_dup = validation.duplicates.contains(&i);
                                    let is_missing = validation.missing_files.contains(&i);
                                    let link = &mut self.draft[i];
                                    let short_path = display_link_path(&link.path, base_dir.as_deref());
                                    let full_tip = if is_missing {
                                        format!("File not found on disk:\n{}", link.path.display())
                                    } else if is_dup {
                                        format!("Duplicate {} link for this specimen:\n{}", link.kind.token(), link.path.display())
                                    } else {
                                        link.path.display().to_string()
                                    };
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        ui.add_sized(
                                            [44.0, 20.0],
                                            egui::Label::new(
                                                egui::RichText::new(link.kind.token())
                                                    .monospace()
                                                    .small()
                                                    .strong()
                                                    .color(kind_col(link.kind)),
                                            )
                                            .selectable(false),
                                        );
                                        let mut edit = link.core.clone();
                                        let resp = ui
                                            .add(
                                                egui::TextEdit::singleline(&mut edit)
                                                    .desired_width(115.0)
                                                    .font(egui::TextStyle::Monospace)
                                                    .hint_text("specimen ID"),
                                            )
                                            .on_hover_text("Edit specimen ID to regroup this file");
                                        if resp.changed() {
                                            link.core = edit.to_ascii_uppercase();
                                        }
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if ui.small_button("\u{d7}").on_hover_text("Remove link").clicked() {
                                                remove = Some(i);
                                            }
                                            let mut text = egui::RichText::new(&short_path).monospace().small();
                                            if is_missing || is_dup || is_empty {
                                                text = text.color(err_col);
                                            } else {
                                                text = text.weak();
                                            }
                                            ui.add(
                                                egui::Label::new(text)
                                                    .truncate()
                                                    .selectable(false),
                                            )
                                            .on_hover_text(full_tip);
                                        });
                                    });
                                }
                            });
                            ui.add_space(4.0);
                        }
                    });
                if let Some(i) = remove {
                    self.draft.remove(i);
                }

                // --- Step 3: Save bar ---
                ui.add_space(4.0);
                ui.separator();
                let suggested = suggested_project_filename(&self.draft);
                ui.horizontal(|ui| {
                    if self.editing {
                        if let Some(p) = &self.project {
                            let fname = p.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.path.display().to_string());
                            ui.label(egui::RichText::new(format!("Saving to {fname}")).small().weak())
                                .on_hover_text(p.path.display().to_string());
                        }
                    } else {
                        ui.label(egui::RichText::new(format!("Suggested file: {suggested}")).small().weak());
                    }
                    crate::app::info_icon(
                        ui,
                        "The project JSON stores relative links only. Your raw and working measurement files are never modified.",
                    );
                });
                if !self.message.is_empty() {
                    ui.colored_label(err_col, &self.message);
                }
                let can_save = !self.draft.is_empty() && !validation.has_errors();
                let disabled_tip = if self.draft.is_empty() {
                    "Add at least one file first"
                } else if validation.has_errors() {
                    "Resolve the highlighted issue(s) above before saving"
                } else {
                    ""
                };
                ui.horizontal(|ui| {
                    let btn = ui.add_enabled(
                        can_save,
                        egui::Button::new(if self.editing { "Save links" } else { "Create project\u{2026}" }),
                    );
                    let btn = if !disabled_tip.is_empty() { btn.on_disabled_hover_text(disabled_tip) } else { btn };
                    if btn.clicked() {
                        let save_path = if self.editing {
                            self.project.as_ref().map(|p| p.path.clone())
                        } else {
                            let mut dlg = crate::fdialog::FileDialog::new()
                                .set_title("Save anisotropy project")
                                .set_file_name(&suggested)
                                .add_filter("JSON", &["json"]);
                            if let Some(ref d) = base_dir {
                                dlg = dlg.set_directory(d);
                            }
                            dlg.save_file()
                        };
                        if let Some(path) = save_path {
                            let old = self.project.as_ref().and_then(|p| p.original.clone());
                            let normalized: Vec<Link> = self
                                .draft
                                .iter()
                                .map(|l| Link { core: l.core.trim().to_ascii_uppercase(), kind: l.kind, path: l.path.clone() })
                                .collect();
                            let result = Project::load(path.clone(), normalized, params).and_then(|mut p| {
                                if self.editing {
                                    p.original = old;
                                    if p.original.is_none() {
                                        return Err("Reopen the project before editing it.".into());
                                    }
                                }
                                p.save()?;
                                Project::read(&path, params)
                            });
                            match result {
                                Ok(p) => {
                                    self.activate(p);
                                    close_win = true;
                                }
                                Err(e) => self.message = e,
                            }
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        close_win = true;
                    }
                });
            });
        if close_win {
            self.setup = false;
            self.setup_status.clear();
            self.message.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> PathBuf {
        let d = std::env::temp_dir().join(format!("rockmag-aniso-project-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        arm_core::demo::write_all(&d).unwrap(); d
    }
    #[test]
    fn project_round_trip_groups_cubes_without_crossing_cores() {
        let d = fixture(); let data = d.join("demo_AIRM.jr6"); let ams = d.join("demo_AMS.ams");
        let dest = d.join("projects"); std::fs::create_dir_all(&dest).unwrap();
        let links = vec![
            Link { core:"CORE001".into(), kind:Kind::Aarm, path:data.clone() },
            Link { core:"CORE001".into(), kind:Kind::Airm, path:data.clone() },
            Link { core:"CORE001".into(), kind:Kind::Ams, path:ams },
            Link { core:"CORE002".into(), kind:Kind::Airm, path:data },
        ];
        let path = dest.join("project.json"); let p = Project::load(path.clone(), links, [12,0,12,90]).unwrap();
        let first = p.cubes["CORE001"].values().find(|c| c.aarm.is_some() && c.airm.is_some() && c.ams.is_some()).unwrap();
        assert!(p.cubes["CORE002"][&first.name].aarm.is_none());
        p.save().unwrap(); let json = std::fs::read_to_string(&path).unwrap(); assert!(json.contains("../demo_AIRM.jr6"));
        let mut reopened = Project::read(&path, [12,0,12,90]).unwrap();
        assert_eq!(p.cubes["CORE001"].len(), reopened.cubes["CORE001"].len());
        assert!(p.save().is_err(), "must not overwrite existing project");
        reopened.links.retain(|l| l.kind != Kind::Aarm);
        reopened.save().unwrap();
        let updated = Project::read(&path, [12,0,12,90]).unwrap();
        assert!(updated.cubes["CORE001"].values().all(|c| c.aarm.is_none()));
        std::fs::write(&path, b"external change").unwrap();
        assert!(updated.save().unwrap_err().contains("changed on disk"));
        assert_eq!(std::fs::read(&path).unwrap(), b"external change");
    }
    #[test]
    fn project_multi_selection_stays_scoped_to_core() {
        let d = fixture(); let data = d.join("demo_AIRM.jr6");
        let links = vec![Link { core: "ONE".into(), kind: Kind::Aarm, path: data.clone() }, Link { core: "TWO".into(), kind: Kind::Airm, path: data }];
        let mut w = Workspace::default(); w.activate(Project::load(d.join("p.json"), links, [12,0,12,90]).unwrap());
        let names: Vec<_> = w.project.as_ref().unwrap().cubes["ONE"].keys().cloned().collect(); assert!(names.len() >= 3);
        w.select_cube(&names[0], egui::Modifiers::NONE);
        w.select_cube(&names[2], egui::Modifiers::SHIFT);
        assert_eq!(w.selected_cubes.len(), 3);
        w.select_cube(&names[1], egui::Modifiers::CTRL);
        assert_eq!(w.selected_cubes.len(), 2);
        w.select_core("TWO", egui::Modifiers::CTRL);
        assert!(w.selected_cores.contains("ONE") && w.selected_cores.contains("TWO"));
        assert!(w.selected_cubes.iter().any(|(c,_)| c == "ONE"));
        assert!(w.selected_cubes.iter().any(|(c,_)| c == "TWO"));
        w.select_core("TWO", egui::Modifiers::CTRL);
        assert!(w.selected_cubes.iter().all(|(c,_)| c == "ONE"));
    }
    #[test]
    fn visible_subspecimens_follow_enabled_marker_types() {
        let d = fixture(); let source = d.join("demo_AIRM.jr6");
        let links = vec![Link { core: "ONE".into(), kind: Kind::Aarm, path: source.clone() }, Link { core: "ONE".into(), kind: Kind::Airm, path: source }, Link { core: "ONE".into(), kind: Kind::Ams, path: d.join("demo_AMS.ams") }];
        let mut w = Workspace::default(); w.activate(Project::load(d.join("p.json"), links, [12,0,12,90]).unwrap());
        let cubes = w.project.as_mut().unwrap().cubes.get_mut("ONE").unwrap();
        let names: Vec<_> = cubes.keys().cloned().collect(); assert!(names.len() >= 3);
        let first = cubes.get_mut(&names[0]).unwrap(); first.airm = None; first.ams = None;
        let second = cubes.get_mut(&names[1]).unwrap(); second.aarm = None; second.ams = None;
        let third = cubes.get_mut(&names[2]).unwrap(); third.aarm = None; third.airm = None;
        w.show = [true, false, false]; assert!(w.visible_names().contains(&names[0])); assert!(!w.visible_names().contains(&names[1]));
        w.show = [true, true, false]; assert!(w.visible_names().contains(&names[0])); assert!(w.visible_names().contains(&names[1])); assert!(!w.visible_names().contains(&names[2]));
        w.show = [true, true, true]; assert!(w.visible_names().contains(&names[2]));
        w.show = [false, false, false]; assert!(w.visible_names().is_empty());
    }
    #[test]
    fn scanner_skips_raw_and_backup_and_does_not_guess_between_duplicates() {
        let d = fixture();
        for folder in ["ok", "batch_raw", "old_backup"] { std::fs::create_dir(d.join(folder)).unwrap(); std::fs::write(d.join(folder).join("AA11BB001_AIRM_use.jr6"), b"x").unwrap(); }
        std::fs::write(d.join("ok/AA11BB001_AARM_use.jr6"), b"x").unwrap();
        std::fs::write(d.join("ok/AA11BB001_use.ams"), b"x").unwrap();
        let found = scan_working_files(&d).unwrap(); assert_eq!(found.len(), 3);
        assert!(found.iter().all(|l| l.path.starts_with(d.join("ok"))));
        assert_eq!(canonical("AA11BB001", "AA11BB001_A11?"), "A11");
        assert_eq!(canonical("AA11BB001", "001_A11"), "A11");
        let project_file = d.join("AA11BB_anisotropy_rockmag_dependancy.json");
        std::fs::write(&project_file, b"{}").unwrap();
        assert_eq!(discover_project(&d.join("ok")), Some(project_file));
        std::fs::write(d.join("other_anisotropy_rockmag_dependancy.json"), b"{}").unwrap();
        assert_eq!(discover_project(&d.join("ok")), None);
    }
    #[test]
    fn select_cube_preserves_other_selected_cores_and_toggles_sole_selection() {
        let d = fixture();
        let data = d.join("demo_AIRM.jr6");
        let links = vec![
            Link { core: "ONE".into(), kind: Kind::Aarm, path: data.clone() },
            Link { core: "TWO".into(), kind: Kind::Airm, path: data },
        ];
        let mut w = Workspace::default();
        w.activate(Project::load(d.join("p.json"), links, [12, 0, 12, 90]).unwrap());
        let names: Vec<_> = w.visible_names_of("ONE");
        assert!(names.len() >= 3);
        w.select_core("TWO", egui::Modifiers::CTRL);
        assert!(w.selected_cores.contains("ONE") && w.selected_cores.contains("TWO"));
        // Plain click on a cube must NOT drop OTHER selected cores.
        w.select_cube_in_core("ONE", &names[0], egui::Modifiers::NONE);
        assert!(w.selected_cores.contains("ONE") && w.selected_cores.contains("TWO"));
        assert_eq!(w.selected_cubes.len(), 1);
        assert!(w.selected_cubes.contains(&("ONE".into(), names[0].clone())));
        // Clicking the sole selected cube again toggles it off (AMS convention).
        w.select_cube_in_core("ONE", &names[0], egui::Modifiers::NONE);
        assert!(w.selected_cubes.is_empty());
        assert!(w.selected_cores.contains("ONE") && w.selected_cores.contains("TWO"));
    }

    #[test]
    fn select_cube_shift_range_respects_custom_order_and_keeps_anchor() {
        let d = fixture();
        let data = d.join("demo_AIRM.jr6");
        let links = vec![Link { core: "ONE".into(), kind: Kind::Aarm, path: data }];
        let mut w = Workspace::default();
        w.activate(Project::load(d.join("p.json"), links, [12, 0, 12, 90]).unwrap());
        let mut order: Vec<_> = w.visible_names_of("ONE");
        assert!(order.len() >= 3);
        order.reverse();
        w.select_cube_in_order(&order[0], &order, egui::Modifiers::NONE);
        w.select_cube_in_order(&order[2], &order, egui::Modifiers::SHIFT);
        assert!(w.selected_cubes.contains(&("ONE".into(), order[0].clone())));
        assert!(w.selected_cubes.contains(&("ONE".into(), order[1].clone())));
        assert!(w.selected_cubes.contains(&("ONE".into(), order[2].clone())));
        // Anchor stays on order[0], so shifting to order[1] keeps order[0]..=order[1] selected.
        assert_eq!(w.cube_anchor.as_ref().map(|(_, n)| n.as_str()), Some(order[0].as_str()));
    }

    #[test]
    fn select_all_and_invert_selection_and_band_additive_vs_replace() {
        let d = fixture();
        let data = d.join("demo_AIRM.jr6");
        let links = vec![Link { core: "ONE".into(), kind: Kind::Aarm, path: data }];
        let mut w = Workspace::default();
        w.activate(Project::load(d.join("p.json"), links, [12, 0, 12, 90]).unwrap());
        let names = w.visible_names_of("ONE");
        assert!(names.len() >= 3);
        w.select_all_visible();
        assert_eq!(w.selected_cubes.len(), names.len());
        w.apply_band_cubes(vec![("ONE".into(), names[0].clone())], false);
        assert_eq!(w.selected_cubes.len(), 1);
        assert!(w.selected_cubes.contains(&("ONE".into(), names[0].clone())));
        w.apply_band_cubes(vec![("ONE".into(), names[2].clone())], true);
        assert_eq!(w.selected_cubes.len(), 2);
        w.invert_selection();
        assert_eq!(w.selected_cubes.len(), names.len() - 2);
        assert!(!w.selected_cubes.contains(&("ONE".into(), names[0].clone())));
        assert!(w.selected_cubes.contains(&("ONE".into(), names[1].clone())));
        w.clear_cube_selection();
        assert!(w.selected_cubes.is_empty());
    }

    #[test]
    fn select_core_shift_replaces_range_and_ctrl_shift_unions() {
        let d = fixture();
        let data = d.join("demo_AIRM.jr6");
        let links = vec![
            Link { core: "A".into(), kind: Kind::Aarm, path: data.clone() },
            Link { core: "B".into(), kind: Kind::Aarm, path: data.clone() },
            Link { core: "C".into(), kind: Kind::Aarm, path: data.clone() },
            Link { core: "D".into(), kind: Kind::Aarm, path: data },
        ];
        let mut w = Workspace::default();
        w.activate(Project::load(d.join("p.json"), links, [12, 0, 12, 90]).unwrap());
        w.select_core("A", egui::Modifiers::NONE);
        w.select_core("B", egui::Modifiers::SHIFT);
        assert_eq!(w.selected_cores.iter().cloned().collect::<Vec<_>>(), vec!["A", "B"]);
        // Anchor remains A, so shifting to C selects A, B, C (replaces old range).
        w.select_core("C", egui::Modifiers::SHIFT);
        assert_eq!(w.selected_cores.iter().cloned().collect::<Vec<_>>(), vec!["A", "B", "C"]);
        // Shift back to B without Ctrl replaces range with A, B.
        w.select_core("B", egui::Modifiers::SHIFT);
        assert_eq!(w.selected_cores.iter().cloned().collect::<Vec<_>>(), vec!["A", "B"]);
        // Select D alone, then Ctrl+Shift back to B? Wait: anchor is D -> B..=D, wait select D then Shift to C.
        w.select_core("D", egui::Modifiers::NONE);
        w.select_core("A", egui::Modifiers::CTRL);
        // Ctrl+click A moves anchor to A; Ctrl+Shift on B unions A..=B while keeping D.
        w.select_core("B", egui::Modifiers::CTRL | egui::Modifiers::SHIFT);
        assert!(w.selected_cores.contains("A") && w.selected_cores.contains("B") && w.selected_cores.contains("D"));
        assert!(!w.selected_cores.contains("C"));
        assert!(w.step_core(1));
        assert_eq!(w.core, "C");
    }

    #[test]
    fn inspect_supplied_tree_when_requested() {
        let Some(root) = std::env::var_os("ROCKMAG_ANISO_CHECK_ROOT") else { return; };
        let root = PathBuf::from(root);
        let links = scan_working_files(&root).unwrap();
        for link in &links { println!("{} {} {}", link.core, link.kind.token(), link.path.display()); }
        let project = Project::load(root.join("not-written.json"), links, [12, 0, 12, 90]).unwrap();
        for (core, cubes) in &project.cubes {
            println!("{core}: cubes={}, AARM={}, AIRM={}, AMS={}", cubes.len(), cubes.values().filter(|c| c.aarm.is_some()).count(), cubes.values().filter(|c| c.airm.is_some()).count(), cubes.values().filter(|c| c.ams.is_some()).count());
            println!("{core} AARM/AIRM/AMS overlap: {:?}", cubes.values().filter(|c| c.aarm.is_some() && c.airm.is_some() && c.ams.is_some()).map(|c| &c.name).collect::<Vec<_>>());
            println!("{core} AMS geographic rotations: {}", cubes.values().filter(|c| c.ams.as_ref().and_then(|s| s.georot).is_some()).count());
        }
        assert!(!project.cubes.is_empty());
        if let Some(path) = std::env::var_os("ROCKMAG_ANISO_CHECK_PROJECT") {
            let restored = Project::read(Path::new(&path), [12,0,12,90]).unwrap();
            assert_eq!(project.cubes.keys().collect::<Vec<_>>(), restored.cubes.keys().collect::<Vec<_>>());
            for (core, cubes) in &project.cubes { assert_eq!(cubes.len(), restored.cubes[core].len()); }
            println!("Saved project reopened with {} links", restored.links.len());
            let aarm_dir = root.join("core_samples_ARM/core_samples_AARM");
            if aarm_dir.is_dir() { assert_eq!(discover_project(&aarm_dir).as_deref(), Some(Path::new(&path))); }
        }
    }

    #[test]
    fn setup_helpers_suggest_prefix_merge_and_validate() {
        let d = fixture();
        let f1 = d.join("sub/ER26PB002_AARM_use.jr6");
        let f2 = d.join("sub/ER26PB002_AIRM_use.jr6");
        let f3 = d.join("sub/ER26PB012_AARM_use.jr6");
        let f_missing = d.join("sub/ER26PB012_AMS_missing.ams");
        std::fs::create_dir_all(d.join("sub")).unwrap();
        for f in [&f1, &f2, &f3] {
            std::fs::write(f, b"x").unwrap();
        }

        let mut draft = vec![
            Link { core: "ER26PB002".into(), kind: Kind::Aarm, path: f1.clone() },
            Link { core: "ER26PB012".into(), kind: Kind::Aarm, path: f3.clone() },
        ];
        assert_eq!(suggested_project_filename(&draft), "ER26PB_anisotropy_rockmag_dependancy.json");
        assert_eq!(display_link_path(&f1, Some(&d)), "sub/ER26PB002_AARM_use.jr6");
        assert_eq!(display_link_path(&f1, None), "sub/ER26PB002_AARM_use.jr6");

        let added = merge_scanned_links(
            &mut draft,
            vec![
                Link { core: "er26pb002".into(), kind: Kind::Aarm, path: f1.clone() }, // duplicate exact
                Link { core: "ER26PB002".into(), kind: Kind::Airm, path: f2.clone() }, // new
            ],
        );
        assert_eq!(added, 1);
        assert_eq!(draft.len(), 3);
        assert!(!validate_draft(&draft).has_errors());

        // Different prefix falls back to generic filename.
        draft.push(Link { core: "ZZ99AA001".into(), kind: Kind::Aarm, path: f3.clone() });
        assert_eq!(suggested_project_filename(&draft), "anisotropy_rockmag_dependancy.json");

        // Flag empty core, duplicate (core, kind), and missing file.
        let bad = vec![
            Link { core: "ER26PB002".into(), kind: Kind::Aarm, path: f1.clone() },
            Link { core: "er26pb002".into(), kind: Kind::Aarm, path: f2.clone() },
            Link { core: "   ".into(), kind: Kind::Ams, path: f_missing },
        ];
        let v = validate_draft(&bad);
        assert!(v.has_errors());
        assert_eq!(v.duplicates.len(), 2);
        assert!(v.empty_cores.contains(&2));
        assert!(v.missing_files.contains(&2));
        assert!(v.summary.iter().any(|s| s.contains("Duplicate AARM for ER26PB002 (n=2)")));
    }

    #[test]
    fn setup_window_renders_grouped_specimens_and_inline_validation() {
        let d = fixture();
        let f_aarm = d.join("demo_AIRM.jr6");
        let f_ams = d.join("demo_AMS.ams");
        let mut w = Workspace::default();
        w.setup = true;
        w.scan_root = Some(d.clone());
        w.draft = vec![
            Link { core: "ER26PB002".into(), kind: Kind::Aarm, path: f_aarm.clone() },
            Link { core: "ER26PB002".into(), kind: Kind::Airm, path: f_aarm.clone() },
            Link { core: "ER26PB002".into(), kind: Kind::Ams, path: f_ams.clone() },
            Link { core: "ER26PB012".into(), kind: Kind::Aarm, path: f_aarm.clone() },
            Link { core: "ER26PB012".into(), kind: Kind::Aarm, path: f_aarm },
        ];

        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1280.0, 800.0))),
                ..Default::default()
            },
            |ui| {
                let mut open = true;
                w.sidebar(ui, [12, 0, 12, 90], &mut open);
            },
        );
        out.textures_delta.clear();
        // Second frame paints the newly created egui::Window contents.
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1280.0, 800.0))),
                ..Default::default()
            },
            |ui| {
                let mut open = true;
                w.sidebar(ui, [12, 0, 12, 90], &mut open);
            },
        );
        out.textures_delta.clear();

        fn collect_texts(s: &egui::Shape, out: &mut Vec<String>) {
            match s {
                egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => v.iter().for_each(|c| collect_texts(c, out)),
                _ => {}
            }
        }
        let mut texts = Vec::new();
        for cs in &out.shapes {
            collect_texts(&cs.shape, &mut texts);
        }
        for needle in [
            "1. Choose files",
            "2. Review specimens (n=2, n=5 files)",
            "ER26PB002",
            "ER26PB012",
            "\u{2713} AARM",
            "\u{2713} AIRM",
            "\u{2713} AMS",
            "\u{2014} AIRM",
            "Duplicate AARM for ER26PB012 (n=2)",
            "ER26PB_anisotropy_rockmag_dependancy.json",
        ] {
            assert!(
                texts.iter().any(|t| t.contains(needle)),
                "missing {needle:?} in setup window texts: {texts:?}"
            );
        }
    }
}
