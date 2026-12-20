//! Anisotropy project links, kept with the data and resolved relative to the project.
use std::{collections::BTreeMap, path::{Path, PathBuf}};
use arm_core::aniso::{self, AmsSpecimen, RemTensor};
use arm_core::orient::{OrientParams, Orientation};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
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
    pub enabled: bool, pub core: String, pub cube: String, pub synced_core: String,
    pub show: [bool; 3], initialised: bool, pub message: String,
    pub selected_cores: std::collections::BTreeSet<String>,
    pub selected_cubes: std::collections::BTreeSet<(String, String)>,
    core_anchor: Option<String>, cube_anchor: Option<(String, String)>,
}
impl Default for Workspace {
    fn default() -> Self {
        Self { project: None, draft: Vec::new(), setup: false, editing: false, enabled: false, core: String::new(), cube: String::new(), synced_core: String::new(), show: [true; 3], initialised: false, message: String::new(), selected_cores: Default::default(), selected_cubes: Default::default(), core_anchor: None, cube_anchor: None }
    }
}
impl Workspace {
    pub fn visible_names(&self) -> Vec<String> {
        self.project.as_ref().and_then(|p| p.cubes.get(&self.core)).map(|cubes| cubes.iter().filter(|(_, c)|
            (self.show[0] && c.aarm.is_some()) || (self.show[1] && c.airm.is_some()) || (self.show[2] && c.ams.is_some())
        ).map(|(name, _)| name.clone()).collect()).unwrap_or_default()
    }
    
    pub fn activate(&mut self, p: Project) { self.core = p.cubes.keys().next().cloned().unwrap_or_default(); self.cube = p.cubes.get(&self.core).and_then(|m| m.keys().next()).cloned().unwrap_or_default(); self.selected_cores = [self.core.clone()].into_iter().collect(); self.selected_cubes = [(self.core.clone(), self.cube.clone())].into_iter().collect(); self.core_anchor = Some(self.core.clone()); self.cube_anchor = Some((self.core.clone(), self.cube.clone())); self.message = p.warnings.join("\n"); self.project = Some(p); self.synced_core.clear(); self.enabled = true; }
    pub fn select_core(&mut self, core: &str, modifiers: egui::Modifiers) {
        let Some(p) = &self.project else { return; };
        if modifiers.shift {
            let keys: Vec<_> = p.cubes.keys().cloned().collect();
            let anchor = self.core_anchor.as_deref().unwrap_or(core);
            if let (Some(a), Some(b)) = (keys.iter().position(|x| x == anchor), keys.iter().position(|x| x == core)) { for c in &keys[a.min(b)..=a.max(b)] { self.selected_cores.insert(c.clone()); if let Some(cubes) = p.cubes.get(c) { for name in cubes.keys() { self.selected_cubes.insert((c.clone(), name.clone())); } } } }
        } else if modifiers.ctrl || modifiers.command {
            if self.selected_cores.remove(core) { self.selected_cubes.retain(|(c, _)| c != core); } else { self.selected_cores.insert(core.to_string()); if let Some(cubes) = p.cubes.get(core) { for name in cubes.keys() { self.selected_cubes.insert((core.to_string(), name.clone())); } } }
        } else { self.selected_cores.clear(); self.selected_cores.insert(core.to_string()); self.selected_cubes.clear(); }
        self.core = core.to_string();
        self.cube = p.cubes.get(core).and_then(|x| x.keys().next()).cloned().unwrap_or_default();
        if !modifiers.shift && !(modifiers.ctrl || modifiers.command) { self.selected_cubes.insert((self.core.clone(), self.cube.clone())); }
        self.core_anchor = Some(core.to_string());
        self.cube_anchor = Some((self.core.clone(), self.cube.clone()));
    }
    pub fn select_cube(&mut self, name: &str, modifiers: egui::Modifiers) {
        let key = (self.core.clone(), name.to_string());
        if modifiers.shift {
            if self.project.is_some() {
                let visible = self.visible_names();
                let keys: Vec<_> = visible.iter().collect();
                let anchor = self.cube_anchor.as_ref().filter(|(c,_)| *c == self.core).map(|(_,n)| n.as_str()).unwrap_or(name);
                if let (Some(a), Some(b)) = (keys.iter().position(|n| n.as_str() == anchor), keys.iter().position(|n| n.as_str() == name)) { for n in &keys[a.min(b)..=a.max(b)] { self.selected_cubes.insert((self.core.clone(), (*n).clone())); } }
            }
        } else if modifiers.ctrl || modifiers.command {
            if !self.selected_cubes.remove(&key) { self.selected_cubes.insert(key.clone()); }
        } else { self.selected_cubes.clear(); self.selected_cores.clear(); self.selected_cubes.insert(key.clone()); }
        self.selected_cores.insert(self.core.clone()); self.cube = name.to_string(); self.cube_anchor = Some(key);
    }
    fn pick_links(&mut self, kind: Kind) {
        let dialog = crate::fdialog::FileDialog::new().set_title(format!("Select {} files", kind.token()));
        if let Some(files) = dialog.pick_files() { for path in files { let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(); let core = aniso::core_of(&stem).to_ascii_uppercase(); self.draft.push(Link { core, kind, path }); } }
    }
    pub fn sidebar(&mut self, ui: &mut egui::Ui, params: [i32;4]) {
        if !self.initialised { self.show = [true;3]; self.initialised = true; }
        ui.horizontal_wrapped(|ui| {
            if ui.button("New project…").clicked() { self.draft.clear(); self.editing = false; self.setup = true; }
            if ui.button("Open project…").clicked() { if let Some(path) = crate::fdialog::FileDialog::new().set_title("Open anisotropy project").add_filter("JSON", &["json"]).pick_file() { match Project::read(&path, params) { Ok(p) => self.activate(p), Err(e) => self.message = e } } }
            if self.enabled && ui.button("Edit links…").clicked() { if let Some(p) = &self.project { self.draft = p.links.clone(); self.editing = true; self.setup = true; } }
            if self.enabled && ui.button("Close project").clicked() { self.enabled = false; self.project = None; self.synced_core.clear(); }
        });
        if !self.message.is_empty() { ui.colored_label(egui::Color32::LIGHT_RED, &self.message); }
        if let Some(p) = &self.project {
            ui.label(egui::RichText::new(p.path.display().to_string()).small().weak());
            ui.strong(format!("Specimens (n={})", p.cubes.len()));
            let cores: Vec<_> = p.cubes.iter().map(|(core, cubes)| (core.clone(), cubes.len())).collect();
            let mut clicked = None;
            egui::ScrollArea::vertical().id_salt("aniso_project_cubes").show(ui, |ui| { for (core, count) in &cores {
                if ui.selectable_label(self.selected_cores.contains(core), format!("{} (n={})", core, count)).clicked() { clicked = Some(core.clone()); }
            } });
            if let Some(core) = clicked { self.select_core(&core, ui.input(|i| i.modifiers)); }
        }
        if self.setup {
            let ctx = ui.ctx().clone();
            egui::Window::new("New anisotropy project").resizable(true).show(&ctx, |ui| {
                ui.label("Scan the folder containing your AMS, AARM and AIRM data, or add files individually. Check the core identifiers before saving.");
                if ui.button("Scan folder for working files…").on_hover_text("Find _use files, excluding raw and backup folders. Add other files manually.").clicked() {
                    if let Some(root) = crate::fdialog::FileDialog::new().set_title("Folder containing anisotropy data").pick_folder() {
                        match scan_working_files(&root) { Ok(links) => { self.draft = links; self.message = if self.draft.is_empty() { "No matching _use files were found.".into() } else { String::new() }; }, Err(e) => self.message = e }
                    }
                }
                ui.horizontal(|ui| { for kind in [Kind::Aarm, Kind::Airm, Kind::Ams] { if ui.button(format!("Add {} files…", kind.token())).clicked() { self.pick_links(kind); } } });
                let mut remove = None;
                egui::ScrollArea::vertical().max_height(300.).show(ui, |ui| { for (i, link) in self.draft.iter_mut().enumerate() { ui.horizontal(|ui| { ui.label(link.kind.token()); ui.text_edit_singleline(&mut link.core); ui.label(link.path.display().to_string()); if ui.small_button("×").clicked() { remove = Some(i); } }); } });
                if let Some(i) = remove { self.draft.remove(i); }
                if !self.message.is_empty() { ui.colored_label(egui::Color32::LIGHT_RED, &self.message); }
                ui.horizontal(|ui| {
                    if ui.button(if self.editing { "Save links" } else { "Create project…" }).clicked() {
                        if self.draft.is_empty() || self.draft.iter().any(|l| l.core.trim().is_empty()) { self.message = "Add at least one file and enter its core identifier.".into(); }
                        else if let Some(path) = if self.editing { self.project.as_ref().map(|p| p.path.clone()) } else { crate::fdialog::FileDialog::new().set_title("Save anisotropy project").set_file_name("anisotropy_rockmag_dependancy.json").add_filter("JSON", &["json"]).save_file() } {
                            let old = self.project.as_ref().and_then(|p| p.original.clone());
                            let result = Project::load(path.clone(), self.draft.clone(), params).and_then(|mut p| { if self.editing { p.original = old; if p.original.is_none() { return Err("Reopen the project before editing it.".into()); } } p.save()?; Project::read(&path, params) });
                            match result { Ok(p) => { self.activate(p); self.setup = false; }, Err(e) => self.message = e }
                        }
                    }
                    if ui.button("Cancel").clicked() { self.setup = false; }
                });
            });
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
}
