//! Anisotropy of remanence (AIRM / AARM measured with Rema6's direction schemes) - not part of Remasoft.
//! Tensors come from the JR6 lines whose steps are Rema6 direction labels (U1..U18, P1..P15, A, B, C, D modes);
//! principal axes are compared with the AMS of the same specimens from an AGICO `.ams` file.

use crate::app::info_icon;
use crate::plots::{self, Marker, Pal};
use crate::prefs::Prefs;
use arm_core::aniso::{self, AmsSpecimen, RemTensor};
use arm_core::dir::*;
use arm_core::orient::{Coord, OrientParams, Orientation};
use egui::{Align2, Color32, Rect, RichText, Stroke, Ui, Vec2};
use std::path::PathBuf;

/// K1 red squares, K2 green triangles, K3 blue circles.
const K_COL: [Color32; 3] = [Color32::from_rgb(0xe0, 0x30, 0x30), Color32::from_rgb(0x2e, 0xa8, 0x3c), Color32::from_rgb(0x30, 0x6c, 0xe8)];
/// red of the out-of-phase reminder (as in AMS Studio)
const OOP_RED: Color32 = Color32::from_rgb(0xe0, 0x20, 0x20);
const K_MARK: [Marker; 3] = [Marker::Square, Marker::Triangle, Marker::Circle];
/// ring around the axes of the selected sub-specimen on the net (user decision 2026-12-17)
const SEL_YELLOW: Color32 = Color32::from_rgb(255, 235, 40);

#[derive(Clone)]
pub struct AmsSet {
    pub path: PathBuf,
    pub recs: Vec<AmsSpecimen>,
}

#[derive(Default)]
pub struct Aniso {
    pub project: crate::aniso_project::Workspace,
    show_detail_overlay: bool,
    show_table_overlay: bool,
    plot_axes: Option<[[usize; 2]; 3]>,
    pub files: Vec<PathBuf>,
    pub tensors: Vec<RemTensor>,
    /// Unfiltered full-scheme tensors as loaded (used to toggle A-mode `U7..U18` without re-reading disk).
    full_tensors: Vec<RemTensor>,
    /// JR6 file (index into `files`) of each tensor
    pub src: Vec<usize>,
    /// name shown: the specimen name, plus the file when the same name comes from several files
    pub labels: Vec<String>,
    pub orient: Vec<Option<Orientation>>,
    pub ams_sets: Vec<AmsSet>,
    /// AMS file (index into `ams_sets`) used for each JR6 file
    pub file_ams: Vec<Option<usize>>,
    /// one line per JR6 file: which AMS file was taken and how, or why none
    pub notes: Vec<String>,
    pub cur: usize,
    pub geo: bool,
    pub all: bool,
    pub hide_ams: bool,
    /// the out-of-phase AMS is compared instead of the in-phase AMS (key W)
    pub out_phase: bool,
    /// fit remanence tensor from the 12 A-mode face-diagonal positions (`U7..U18`) only
    pub a_mode: bool,
    pub scroll_cur: bool,
    /// tensors whose markers sat inside the last released rubber band; their axes light up on the net
    pub picked: Vec<usize>,
    /// cubes of the file the specimen bar points at, mirrored by App every frame: the Specimens list
    /// follows it exactly like the sub-specimen tree does on every other page (user decision 2026-12-17)
    pub follow_names: Vec<String>,
    /// index into follow_names of the selected cube (App mirrors pv_cur)
    pub follow_sel: usize,
    /// a Specimens row was clicked; App applies the mirror into the cube selection next frame
    pub picked_ext: Option<usize>,
    /// measured remanences of the followed cube (App mirrors pv_specs[pv_cur].records), drawn on the net
    /// when that cube has no fitted tensor - selecting a subspecimen must always show something (2026-12-17)
    pub follow_meas: Vec<V3>,
    /// where a rubber-band drag on this page's net went down (None when no drag is running)
    pub net_press: Option<egui::Pos2>,
    oop_hint: Option<Rect>,
    pub msg: Option<String>,
}

fn fname(p: &std::path::Path) -> String {
    p.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default()
}

impl Aniso {
    pub fn sync_project(&mut self, prefs: &Prefs) {
        if !self.project.enabled { return; }
        let core = self.project.core.clone();
        let links = self.project.project.as_ref().map(|p| p.links.iter().filter(|l| l.core == core).cloned().collect::<Vec<_>>()).unwrap_or_default();
        let files: Vec<_> = links.iter().filter(|l| l.kind != crate::aniso_project::Kind::Ams).map(|l| l.path.clone()).collect();
        if core != self.project.synced_core || self.files != files {
            self.load(files, prefs);
            self.msg = None;
            self.ams_sets.clear(); self.file_ams.fill(None); self.notes.clear();
            if let Some(ams) = links.iter().find(|l| l.kind == crate::aniso_project::Kind::Ams) { self.load_ams(ams.path.clone()); }
            self.project.synced_core = core;
        }
        self.follow_names = self.project.visible_names();
        self.follow_sel = self.follow_names.iter().position(|n| *n == self.project.cube).unwrap_or(0);
        if !self.tensors.get(self.cur).is_some_and(|t| Self::canon_name(&t.name).eq_ignore_ascii_case(&self.project.cube)) {
            if let Some(i) = self.tensor_of_name(&self.project.cube) { self.cur = i; }
        }
        self.follow_meas.clear();
    }
    pub fn open_dialog(&mut self, prefs: &mut Prefs) {
        let mut dlg = crate::fdialog::FileDialog::new().set_title("Open remanence anisotropy data (JR6)").add_filter("JR6 file(s) (*.jr6)", &["jr6", "JR6"]).add_filter("All files", &["*"]);
        if let Some(d) = prefs.open_dir.clone() {
            dlg = dlg.set_directory(d);
        }
        if let Some(f) = dlg.pick_files() {
            if let Some(d) = f.first().and_then(|x| x.parent()) {
                prefs.open_dir = Some(d.to_path_buf());
                prefs.browser_dir = Some(d.to_path_buf());
            }
            if let Some(first) = f.first() {
                prefs.file = Some(first.clone());
            }
            prefs.aniso_files = f.clone();
            prefs.save();
            self.load(f, prefs);
        }
    }

    pub fn open_ams_dialog(&mut self, prefs: &Prefs) {
        let mut dlg = crate::fdialog::FileDialog::new().set_title("Open the AMS of the same specimens (.ams); it is used for every open JR6 file").add_filter("AGICO AMS file (*.ams)", &["ams", "AMS"]);
        if let Some(d) = self.files.first().and_then(|f| f.parent()).map(|p| p.to_path_buf()).or_else(|| prefs.open_dir.clone()) {
            dlg = dlg.set_directory(d);
        }
        if let Some(f) = dlg.pick_file() {
            self.load_ams(f);
        }
    }

    fn add_set(&mut self, f: &std::path::Path) -> Result<usize, String> {
        if let Some(i) = self.ams_sets.iter().position(|s| s.path == f) {
            return Ok(i);
        }
        let recs = aniso::read_ams_file(f).map_err(|e| format!("{}: {e}", f.display()))?;
        self.ams_sets.push(AmsSet { path: f.to_path_buf(), recs });
        Ok(self.ams_sets.len() - 1)
    }

    /// An AMS file chosen by hand: used for every open JR6 file.
    pub fn load_ams(&mut self, f: PathBuf) {
        match self.add_set(&f) {
            Ok(i) => {
                self.file_ams = vec![Some(i); self.files.len().max(1)];
                self.notes = self.files.iter().map(|j| format!("{}: AMS {} (chosen)", fname(j), fname(&f))).collect();
            }
            Err(e) => self.msg = Some(e),
        }
    }

    pub fn reload(&mut self) {
        let f = self.files.clone();
        let chosen: Vec<PathBuf> = self.file_ams.iter().flatten().filter_map(|&i| self.ams_sets.get(i).map(|s| s.path.clone())).collect();
        let hand = self.notes.iter().any(|n| n.ends_with("(chosen)"));
        let p = Prefs::load();
        if !f.is_empty() {
            self.load(f, &p);
        }
        if hand {
            if let Some(a) = chosen.first().cloned() {
                self.load_ams(a);
            }
        }
    }

    /// Reads the JR6 files; only specimens that are remanence anisotropy runs are taken (others are counted and
    /// named in the message). Same-named specimens of different files stay apart. The AMS file of each JR6 file is
    /// looked for next to it, in the core's AMS folder, or by specimen names.
    pub fn load(&mut self, files: Vec<PathBuf>, prefs: &Prefs) {
        // tensor indices move with the list, so a selection on the old list means nothing any more
        self.picked.clear();
        self.net_press = None;
        let mut errs = vec![];
        let mut tensors = vec![];
        let mut src = vec![];
        let mut orient = vec![];
        let mut skipped: Vec<String> = vec![];
        let mut names_per_file: Vec<Vec<String>> = vec![];
        for (fi, f) in files.iter().enumerate() {
            let rows = match std::fs::read(f).map_err(|e| e.to_string()).and_then(|b| arm_core::jr6::parse_rows(&arm_core::rs3::decode_text(&b))) {
                Ok(r) => r,
                Err(e) => {
                    errs.push(format!("{}: {e}", f.display()));
                    names_per_file.push(vec![]);
                    continue;
                }
            };
            let keep = aniso::anisotropy_specimens(&rows);
            let mut other: Vec<String> = vec![];
            for r in &rows {
                if !keep.contains(&r.name) && !other.contains(&r.name) {
                    other.push(r.name.clone());
                }
            }
            if !other.is_empty() {
                skipped.push(format!("{} (n={}) in {}", other.join(", "), other.len(), fname(f)));
            }
            let rows: Vec<arm_core::jr6::Jr6Row> = rows.into_iter().filter(|r| keep.contains(&r.name)).collect();
            for t in aniso::tensors_from_rows(&rows) {
                orient.push(rows.iter().find(|r| r.name == t.name).map(|r| {
                    let nz = |x: (f64, f64)| if x.0 == 0.0 && x.1 == 0.0 { None } else { Some(x) };
                    Orientation { params: OrientParams { p: r.params.unwrap_or(prefs.sym.default_params) }, spec: nz((r.az, r.dip)), bedding: nz(r.bed), fold: nz(r.fold) }
                }));
                tensors.push(t);
                src.push(fi);
            }
            names_per_file.push(keep);
        }
        if tensors.is_empty() && errs.is_empty() {
            errs.push("No remanence anisotropy run was found: a specimen needs at least 6 magnetizing directions named with Rema6 labels (U1..U18, P1..P15, A1..A12, B1..B6, C1..C6, D1..D3), and its remanences have to follow those directions.".into());
        }
        if !skipped.is_empty() {
            if tensors.is_empty() {
                errs.push(format!("Specimens that are not anisotropy runs were left out (open them with File > Open):\n{}", skipped.join("\n")));
            }
        }
        let labels = tensors
            .iter()
            .zip(&src)
            .map(|(t, &fi)| {
                let clash = tensors.iter().zip(&src).any(|(o, &fo)| o.name == t.name && fo != fi);
                if clash {
                    format!("{} ({})", t.name, files[fi].file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default())
                } else {
                    t.name.clone()
                }
            })
            .collect();
        self.ams_sets.clear();
        self.file_ams = vec![None; files.len()];
        self.notes = vec![];
        for (fi, f) in files.iter().enumerate() {
            let names = &names_per_file[fi];
            if names.is_empty() {
                continue;
            }
            let note = match aniso::find_ams(f, names) {
                aniso::AmsFind::Found(p, how) => match self.add_set(&p) {
                    Ok(i) => {
                        self.file_ams[fi] = Some(i);
                        format!("{}: AMS {} ({how})", fname(f), fname(&p))
                    }
                    Err(e) => format!("{}: AMS file found but not readable: {e}", fname(f)),
                },
                aniso::AmsFind::Ambiguous(c) => format!("{}: several AMS files fit ({}); choose one with Open AMS", fname(f), c.iter().map(|p| fname(p)).collect::<Vec<_>>().join(", ")),
                aniso::AmsFind::None => format!("{}: no AMS file found; choose one with Open AMS", fname(f)),
            };
            self.notes.push(note);
        }
        if !skipped.is_empty() && !tensors.is_empty() {
            self.notes.push(format!("Skipped non-anisotropy: {}", skipped.join("; ")));
        }
        self.full_tensors = tensors.clone();
        self.tensors = tensors;
        self.src = src;
        self.labels = labels;
        self.orient = orient;
        self.files = files;
        self.cur = 0;
        if !self.can_a_mode() {
            self.a_mode = false;
        }
        self.sync_scheme();
        self.msg = if errs.is_empty() { None } else { Some(errs.join("\n\n")) };
    }

    pub fn can_a_mode(&self) -> bool {
        let base = if self.full_tensors.is_empty() { &self.tensors } else { &self.full_tensors };
        base.iter().any(|t| t.has_a_mode() && t.has_axial_positions())
    }

    /// Rebuilds `tensors` from `full_tensors` for the active `a_mode` setting.
    pub fn sync_scheme(&mut self) {
        if self.full_tensors.is_empty() {
            return;
        }
        self.tensors = if self.a_mode {
            self.full_tensors
                .iter()
                .map(|t| t.a_mode_tensor().unwrap_or_else(|| t.clone()))
                .collect()
        } else {
            self.full_tensors.clone()
        };
    }

    /// Cube names carry a core prefix in some files ("002_A11") and not in others ("A11"); the same specimen
    /// is one cube, so matching strips the leading all-digit segment before comparing (user data 2026-12-17).
    pub fn canon_name(n: &str) -> String {
        match n.split_once('_') {
            Some((head, rest)) if !head.is_empty() && head.chars().all(|c| c.is_ascii_digit()) => rest.to_string(),
            _ => n.to_string(),
        }
    }

    /// tensor index of a specimen name in the loaded files, when one carries it
    pub fn tensor_of_name(&self, n: &str) -> Option<usize> {
        let want = Self::canon_name(n);
        (0..self.tensors.len()).find(|&i| Self::canon_name(&self.tensors[i].name) == want)
    }

    /// the selected cube of the followed file, when there is one
    pub fn follow_sel_name(&self) -> Option<&str> {
        self.follow_names.get(self.follow_sel).map(|s| s.as_str())
    }

    pub fn label(&self, i: usize) -> &str {
        self.labels.get(i).map(|s| s.as_str()).unwrap_or_else(|| self.tensors.get(i).map_or("", |t| t.name.as_str()))
    }

    pub fn matrix(&self, i: usize) -> M3 {
        if !self.geo {
            return I3;
        }
        if let Some(m) = self.ams_of(i).and_then(|s| s.georot) {
            return m;
        }
        self.orient.get(i).copied().flatten().and_then(|o| o.matrix(Coord::Geo)).unwrap_or(I3)
    }

    pub fn ams_set_of(&self, i: usize) -> Option<&AmsSet> {
        let fi = *self.src.get(i)?;
        let k = (*self.file_ams.get(fi)?)?;
        self.ams_sets.get(k)
    }

    pub fn ams_of(&self, i: usize) -> Option<&AmsSpecimen> {
        let t = self.tensors.get(i)?;
        aniso::match_ams(&t.name, &self.ams_set_of(i)?.recs)
    }

    /// The folders of the opened data stay untouched: a table is never written there.
    fn data_dirs(&self) -> Vec<PathBuf> {
        self.files.iter().chain(self.ams_sets.iter().map(|s| &s.path)).filter_map(|f| f.parent().map(|p| p.to_path_buf())).collect()
    }

    fn table_text(&self) -> String {
        let c = if self.geo { "geo" } else { "spec" };
        let q = |s: &str| if s.contains(',') || s.contains('"') { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() };
        let ph = if self.out_phase { "out_of_phase" } else { "in_phase" };
        let scheme = if self.a_mode { "A_mode_U7_U18" } else { "all_measured" };
        let mut t = format!("# AMS component: {ph}, Remanence scheme: {scheme}\nspecimen,jr6_file,n_directions,misfit_pct,mean,k1,k2,k3,P,Pj,T,L,F,K1dec_{c},K1inc_{c},K2dec_{c},K2inc_{c},K3dec_{c},K3inc_{c},ams_file,ams_name,ams_Km,ams_P,ams_T,ams_K1dec_{c},ams_K1inc_{c},ams_K3dec_{c},ams_K3inc_{c},angle_K1,angle_K3\n");
        for (i, r) in self.tensors.iter().enumerate() {
            let m = self.matrix(i);
            let kn = r.k_norm();
            let file = self.src.get(i).and_then(|&f| self.files.get(f)).map(|p| fname(p)).unwrap_or_default();
            t += &format!("{},{},{},{:.2},{:.6e},{:.5},{:.5},{:.5},{:.4},{:.4},{:.4},{:.4},{:.4}", q(&r.name), q(&file), r.n_positions, r.misfit * 100.0, r.mean, kn[0], kn[1], kn[2], r.p(), r.pj(), r.t(), r.l(), r.f());
            for v in r.vecs {
                let (d, inc) = to_di(lower(mat_vec(&m, v)));
                t += &format!(",{d:.1},{inc:.1}");
            }
            if let (Some(a), Some(set)) = (self.ams_of(i), self.ams_set_of(i)) {
                let (k, v) = a.axes_of(self.out_phase);
                let (d1, i1) = to_di(lower(mat_vec(&m, v[0])));
                let (d3, i3) = to_di(lower(mat_vec(&m, v[2])));
                t += &format!(",{},{},{:.4e},{:.4},{:.4},{d1:.1},{i1:.1},{d3:.1},{i3:.1},{:.1},{:.1}", q(&fname(&set.path)), q(&a.name), a.km_of(self.out_phase), k[0] / k[2], aniso::shape_t(k), axis_angle(r.vecs[0], v[0]), axis_angle(r.vecs[2], v[2]));
            } else {
                t += ",,,,,,,,,,,";
            }
            t += "\n";
        }
        t
    }

    fn save_table(&mut self, prefs: &Prefs) {
        let mut dlg = crate::fdialog::FileDialog::new().set_title("Save the remanence anisotropy table").add_filter("CSV table (*.csv)", &["csv"]).set_file_name("remanence_anisotropy.csv");
        if let Some(d) = prefs.out_dir.clone() {
            dlg = dlg.set_directory(d);
        }
        let Some(p) = dlg.save_file() else { return };
        if p.parent().map_or(false, |d| self.data_dirs().iter().any(|x| x == d)) {
            self.msg = Some("The table is not written into the folder of the measured data, which stays as it is. Please choose another folder.".into());
            return;
        }
        if let Err(e) = std::fs::write(&p, self.table_text()) {
            self.msg = Some(format!("{}: {e}", p.display()));
        }
    }
}

/// Angle between two axes (sign does not matter), 0..90°.
pub fn axis_angle(a: V3, b: V3) -> f64 {
    let x = angle(a, b);
    x.min(180.0 - x)
}

pub fn page(a: &mut Aniso, ui: &mut Ui, prefs: &mut Prefs, pal: &Pal, zoom: &mut plots::NetView) -> Option<Rect> {
    if let Some(m) = a.msg.clone() {
        let mut close = false;
        egui::Window::new("Remanence anisotropy").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ui.ctx(), |ui| {
            ui.set_max_width(520.0);
            ui.label(m);
            if ui.button("OK").clicked() {
                close = true;
            }
        });
        if close {
            a.msg = None;
        }
    }
    egui::Panel::left("an_specs").resizable(true).default_size(200.0).min_size(160.0).show(ui, |ui| {
        // The open buttons fill this bar only while nothing is loaded; once a file is open the File menu at
        // the top carries Open ... (user decision 2026-12-17). Open AMS stays as long as one of the notes
        // asks for it, because re-pairing the AMS of an open JR6 lives nowhere else.
        if a.files.is_empty() && !a.project.enabled {
            ui.label("Open the JR6 file of the AIRM / AARM measurement, then the .ams file of the same specimens.");
            ui.horizontal(|ui| {
                if ui.button("Open JR6 ...").clicked() {
                    a.open_dialog(prefs);
                }
                if ui.button("Open AMS ...").clicked() {
                    a.open_ams_dialog(prefs);
                }
            });
        } else if a.notes.iter().any(|n| n.contains("Open AMS")) {
            if ui.button("Open AMS ...").on_hover_text("Pair the AMS file of the open JR6 file(s) again").clicked() {
                a.open_ams_dialog(prefs);
            }
        }
        for n in &a.notes {
            ui.label(RichText::new(n).small().weak());
        }
        ui.separator();
        // The list follows the specimen bar: the cubes of the file it points at. With no file selected it
        // falls back to the loaded tensors (the old behaviour).
        let following = a.project.enabled || !a.follow_names.is_empty();
        let rows_n = if following { a.follow_names.len() } else { a.tensors.len() };
        ui.label(RichText::new(format!("Subspecimens (n={rows_n})")).strong());
        let base: Vec<String> = (0..rows_n)
            .map(|i| if following { a.follow_names[i].clone() } else { a.label(i).to_string() })
            .collect();
        let wn = base.iter().map(|s| s.chars().count()).max().unwrap_or(4);
        // Reserve bottom space for the export button first so it never collides with the scroll list.
        egui::Panel::bottom("an_specs_export").frame(egui::Frame::NONE).show(ui, |ui| {
            ui.add_space(4.0);
            if ui.add_enabled(!a.tensors.is_empty(), egui::Button::new("Save table (.csv) ...").min_size(Vec2::new(ui.available_width(), 26.0))).clicked() {
                a.save_table(prefs);
            }
        });
        let mut pick = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for i in 0..rows_n {
                let ti = if following { a.tensor_of_name(&a.follow_names[i]) } else { Some(i) };
                let (tail, mark, tip) = match ti {
                    Some(t) if a.ams_of(t).is_some() => (format!(" (n={})", a.tensors[t].n_positions), " AMS", "An AMS record of this specimen is open"),
                    Some(t) => (format!(" (n={})", a.tensors[t].n_positions), "", "No AMS record with this name"),
                    None => (String::new(), "", "No remanence tensor for this cube"),
                };
                let project_flags = a.project.project.as_ref().filter(|_| a.project.enabled).and_then(|p| p.cubes.get(&a.project.core)).and_then(|c| c.get(&base[i])).map(|c| format!("{}{}{}", if a.project.show[0] && c.aarm.is_some() { " AARM" } else { "" }, if a.project.show[1] && c.airm.is_some() { " AIRM" } else { "" }, if a.project.show[2] && c.ams.is_some() { " AMS" } else { "" }));
                let label = if let Some(flags) = project_flags { RichText::new(format!("{}{flags}", base[i])).monospace() } else { RichText::new(format!("{:<wn$}{tail}{mark}", base[i])).monospace() };
                let sel = if a.project.enabled { a.project.selected_cubes.contains(&(a.project.core.clone(), base[i].clone())) } else if following { i == a.follow_sel } else { i == a.cur };
                let resp = ui.add(egui::Button::selectable(sel, label).wrap_mode(egui::TextWrapMode::Truncate).min_size(Vec2::new(ui.available_width(), 0.0))).on_hover_text(tip);
                if sel && a.scroll_cur {
                    resp.scroll_to_me(None);
                    a.scroll_cur = false;
                }
                if resp.clicked() {
                    pick = Some((i, ti));
                }
            }
        });
        if let Some((i, ti)) = pick {
            if a.project.enabled {
                if let Some(name) = base.get(i) { a.project.select_cube(name, ui.input(|input| input.modifiers)); }
            } else if following {
                a.follow_sel = i;
                a.picked_ext = Some(i);
            }
            if let Some(t) = ti {
                a.cur = t;
            }
        }
    });
    let ctx = ui.ctx().clone();
    if a.show_detail_overlay {
        let mut open = a.show_detail_overlay;
        egui::Window::new("Specimen details").id(egui::Id::unique("an_detail_overlay")).open(&mut open).resizable(true).default_width(430.0).show(&ctx, |ui| detail(a, ui, pal));
        a.show_detail_overlay = open;
    }
    if a.show_table_overlay {
        let mut open = a.show_table_overlay;
        egui::Window::new("Anisotropy table").id(egui::Id::unique("an_table_overlay")).open(&mut open).resizable(true).default_size(Vec2::new(900.0, 300.0)).show(&ctx, |ui| table(a, ui));
        a.show_table_overlay = open;
    }
    let mut out = None;
    egui::CentralPanel::default().frame(egui::Frame::NONE.inner_margin(4.0).fill(ui.visuals().panel_fill)).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.menu_button("Tables", |ui| {
                ui.checkbox(&mut a.show_detail_overlay, "Specimen details");
                ui.checkbox(&mut a.show_table_overlay, "Anisotropy table");
            });
            ui.radio_value(&mut a.geo, false, "Specimen");
            let project_geo = a.project.project.as_ref().filter(|_| a.project.enabled).and_then(|p| p.cubes.get(&a.project.core)).is_some_and(|cubes| cubes.values().any(|c| c.ams.as_ref().and_then(|s| s.georot).is_some() || c.aarm_orient.or(c.airm_orient).is_some_and(|o| o.available(Coord::Geo))));
            let has_geo = project_geo || (0..a.tensors.len()).any(|i| a.ams_of(i).and_then(|s| s.georot).is_some() || a.orient.get(i).copied().flatten().map_or(false, |o| o.available(Coord::Geo)));
            ui.add_enabled_ui(has_geo, |ui| ui.radio_value(&mut a.geo, true, "Geographic"));
            info_icon(ui, "Geographic axes use the drill-core / Owens reorientation from the paired AMS _geo file when present, else the orientation in the JR6 lines. Both the remanence and the AMS axes are rotated together.");
            ui.separator();
            if !a.project.enabled { ui.checkbox(&mut a.all, "All specimens"); }
            if a.project.enabled {
                for (i, label) in ["AARM", "AIRM", "AMS"].iter().enumerate() {
                    if ui.selectable_label(a.project.show[i], *label).clicked() { a.project.show[i] = !a.project.show[i]; }
                }
            } else { ui.checkbox(&mut a.hide_ams, "Hide AMS"); }
            ui.separator();
            phase_buttons(a, ui, prefs);
            ui.separator();
            scheme_button(a, ui);
            if !a.picked.is_empty() {
                ui.separator();
                ui.label(RichText::new(format!("Selected (n={})", a.picked.len())).strong());
                if ui.small_button("clear").on_hover_text("Drop the rubber-band selection on this net").clicked() {
                    a.picked.clear();
                }
            }
        });
        let rect = ui.available_rect_before_wrap();
        if a.project.enabled && rect.width() > 440.0 && rect.height() > 280.0 {
            let gap = 5.0;
            let mid = rect.center();
            let nets = Rect::from_min_max(rect.min, egui::pos2(mid.x - gap, mid.y - gap));
            let panels = [Rect::from_min_max(egui::pos2(mid.x + gap, rect.top()), egui::pos2(rect.right(), mid.y-gap)), Rect::from_min_max(egui::pos2(rect.left(),mid.y+gap), egui::pos2(mid.x-gap,rect.bottom())), Rect::from_min_max(egui::pos2(mid.x+gap,mid.y+gap),rect.max)];
            out = Some(nets); net(a, ui, nets, prefs, pal, zoom);
            for (index, rect) in panels.into_iter().enumerate() {
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect).id_salt(("an_plot", index)), |ui| project_scatter(a, ui, rect, index, pal));
            }
        } else { out = Some(rect); net(a, ui, rect, prefs, pal, zoom); }
    });
    out
}

/// In-phase / Out-of-phase switch (key W). While the out-of-phase AMS is shown its button gets a fat red outline;
/// hovering it explains why and offers to switch the outline off (Settings brings it back). Both buttons keep a fixed
/// size, so nothing moves when the phase changes.
fn phase_buttons(a: &mut Aniso, ui: &mut Ui, prefs: &mut Prefs) {
    let has_out = a.ams_sets.iter().any(|s| s.recs.iter().any(|r| r.has_out_phase()));
    let sz = Vec2::new(118.0, 22.0);
    if ui.add_sized(sz, egui::Button::selectable(!a.out_phase, "In-phase AMS")).on_hover_text("Compare with the in-phase AMS  (W switches)").clicked() {
        a.out_phase = false;
    }
    let flagged = a.out_phase && prefs.oop_highlight;
    let txt = if a.out_phase { RichText::new("Out-of-phase AMS").strong() } else { RichText::new("Out-of-phase AMS") };
    let r = ui.add_enabled_ui(has_out || a.out_phase, |ui| ui.add_sized(sz, egui::Button::selectable(a.out_phase, txt))).inner;
    let r = if flagged { r } else { r.on_hover_text(if has_out || a.ams_sets.is_empty() { "Compare with the out-of-phase AMS  (W switches)" } else { "The open AMS file(s) hold no out-of-phase tensor" }) };
    if r.clicked() {
        a.out_phase = true;
    }
    if !flagged {
        a.oop_hint = None;
        return;
    }
    ui.painter().rect_stroke(r.rect.expand(2.0), 4.0, Stroke::new(3.5, OOP_RED), egui::StrokeKind::Outside);
    let ctx = ui.ctx().clone();
    let over = ctx.input(|i| i.pointer.hover_pos()).map_or(false, |p| a.oop_hint.map_or(r.rect.expand(4.0), |h| r.rect.expand(4.0).union(h)).contains(p));
    if !over {
        a.oop_hint = None;
        return;
    }
    let mut disable = false;
    let area = egui::Area::new(egui::Id::unique(("an-oop-hint", 0))).order(egui::Order::Tooltip).fixed_pos(r.rect.left_bottom() + Vec2::new(0.0, 6.0)).show(&ctx, |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.label(RichText::new("Out-of-phase AMS  (W switches)").weak().small());
            ui.label(RichText::new("highlighted, so you don't forget what you're looking at :)").strong());
            ui.add_space(4.0);
            disable = ui.button("disable this feature").clicked();
            ui.label(RichText::new("It can be switched on again under View > Highlight out-of-phase AMS.").weak().small());
        });
    });
    a.oop_hint = Some(area.response.rect);
    if disable {
        prefs.oop_highlight = false;
        prefs.save();
        a.oop_hint = None;
    }
}

/// P-mode (all measured directions) vs A-mode (12 face-diagonal antipodal positions `U7..U18`) toggle.
fn scheme_button(a: &mut Aniso, ui: &mut Ui) {
    let can = a.can_a_mode();
    let label = if a.a_mode { RichText::new("A-mode (n=12)").strong() } else { RichText::new("A-mode (n=12)") };
    let tip = if can {
        "Fit the remanence tensor from the 12 face-diagonal antipodal positions (U7–U18) only, dropping unpaired axial directions (+X, +Y, +Z / U1–U6) so any constant un-demagnetized residual cancels."
    } else {
        "Needs both axial (U1–U6) and at least 6 face-diagonal (U7–U18) positions (e.g. a 15-position P-mode run)."
    };
    let resp = ui.add_enabled_ui(can || a.a_mode, |ui| ui.add(egui::Button::selectable(a.a_mode, label))).inner.on_hover_text(tip);
    if resp.clicked() {
        a.a_mode = !a.a_mode;
        a.sync_scheme();
    }
}

/// Draws the anisotropy stereonet headlessly (no pointer interaction) for `--stereo-png`.
pub(crate) fn draw_net_headless(a: &Aniso, ui: &mut Ui, rect: Rect, prefs: &Prefs, pal: &Pal) {
    let mut zoom = plots::NetView::default();
    draw_net_inner(a, ui, rect, prefs, pal, &mut zoom, false);
}

fn net(a: &mut Aniso, ui: &mut Ui, rect: Rect, prefs: &Prefs, pal: &Pal, zoom: &mut plots::NetView) {
    let hits = draw_net_inner(a, ui, rect, prefs, pal, zoom, true);
    if a.tensors.is_empty() && !a.project.enabled {
        return;
    }
    let p = ui.painter_at(rect);
    let net_rect = rect.shrink2(Vec2::new(0.0, 14.0));
    let mods = ui.input(|i| i.modifiers);
    let resp = ui
        .interact(rect, ui.scope_id().with(("aniso_band", rect.min.x.to_bits() ^ rect.min.y.to_bits())), egui::Sense::drag())
        .on_hover_text(
            "Drag a rectangle to select the specimens whose markers sit inside it (it replaces the selection and their axes light up). With no modifier every K axis counts; Ctrl picks only K1, Alt only K2, Shift only K3 - the AMS Studio scheme. Measured directions join when nothing is held, Esc clears the selection (and with nothing selected takes a zoomed net back), Ctrl + scroll zooms about the pointer, and Alt + hover labels the nearest marker.",
        );
    if resp.hovered() {
        if let Some(h) = resp.hover_pos() {
            let (zd, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta));
            if (zd - 1.0).abs() > 1e-4 {
                zoom.zoom_about(net_rect, h, zd.powf(0.7));
            } else if zoom.is_zoomed() && scroll != Vec2::ZERO && !(mods.ctrl || mods.command) {
                zoom.off += scroll;
                zoom.clamp(net_rect);
            }
        }
    }
    if resp.dragged_by(egui::PointerButton::Middle) {
        zoom.off += resp.drag_delta();
        zoom.clamp(net_rect);
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    if resp.drag_started() {
        a.net_press = ui.input(|i| i.pointer.press_origin()).or_else(|| resp.interact_pointer_pos());
    }
    let hover = ui.input(|i| i.pointer.hover_pos());
    if let Some(a0) = a.net_press {
        if resp.dragged() {
            if let Some(b) = ui.input(|i| i.pointer.latest_pos()) {
                plots::band_rect(&p, egui::Rect::from_two_pos(a0, b), pal.sel);
            }
        } else if resp.drag_stopped() {
            a.net_press = None;
            if let Some(b) = ui.input(|i| i.pointer.latest_pos()) {
                let r = egui::Rect::from_two_pos(a0, b);
                if (a0 - b).length() > 4.0 {
                    a.picked = crate::app::aniso_band_pick(&hits, r, crate::app::k_axis_mask(mods));
                }
            }
        }
    }
    if mods.alt && a.project.enabled {
        if let Some(pointer) = hover {
            let project_net = plots::net_in_rect(net_rect, prefs.proj, zoom);
            if let Some((pos, label)) = project_hover(a, &project_net, pointer) { plots::label_box(&p, rect, pos, label, pal); }
        }
    } else if mods.alt {
        if let Some(nearest) = crate::app::nearest_hit(&hits, hover) {
            let text = match nearest.1 {
                4 => format!("{}  K{} AMS ({})", a.label(nearest.2), nearest.3 + 1, if a.out_phase { "out-of-phase" } else { "in-phase" }),
                1 if nearest.3 == usize::MAX => format!("{}  measured remanence", a.label(nearest.2)),
                _ => format!("{}  K{} remanence", a.label(nearest.2), nearest.3 + 1),
            };
            plots::label_box(&p, rect, nearest.0, text, pal);
        }
    }
}

fn draw_net_inner(a: &Aniso, ui: &mut Ui, rect: Rect, prefs: &Prefs, pal: &Pal, zoom: &plots::NetView, border: bool) -> Vec<(egui::Pos2, u8, usize, usize)> {
    if border {
        ui.painter().rect(rect, 4.0, pal.bg, Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color), egui::StrokeKind::Inside);
    } else {
        ui.painter().rect_filled(rect, 0.0, pal.bg);
    }
    let p = ui.painter_at(rect);
    let net_rect = rect.shrink2(Vec2::new(0.0, 14.0));
    let net = plots::net_in_rect(net_rect, prefs.proj, zoom);
    net.frame(&p, pal, if a.geo { ["N", "E", "S", "W"] } else { ["+X", "+Y", "-X", "-Y"] });
    plots::text_bold(&p, rect.left_top() + Vec2::new(10.0, 10.0), Align2::LEFT_TOP, if a.geo { "GEO" } else { "SPEC" }, 12.5, pal.fg);
    plots::text(&p, rect.left_top() + Vec2::new(10.0, 28.0), Align2::LEFT_TOP, format!("{}, lower hemisphere", prefs.proj.label()), 11.5, pal.weak);
    if a.project.enabled {
        return draw_project_net(a, &p, &net, rect, pal);
    }
    // legend
    let mut y = rect.top() + 12.0;
    for k in 0..3 {
        let q = egui::pos2(rect.right() - 128.0, y + 6.0);
        plots::marker(&p, q, 5.0, K_MARK[k], K_COL[k], true, pal.bg, false);
        plots::marker(&p, q + Vec2::new(16.0, 0.0), 5.0, K_MARK[k], K_COL[k], false, pal.bg, false);
        plots::text(&p, q + Vec2::new(28.0, 0.0), Align2::LEFT_CENTER, format!("K{}", k + 1), 12.0, pal.fg);
        y += 17.0;
    }
    plots::text(&p, egui::pos2(rect.right() - 136.0, y + 4.0), Align2::LEFT_CENTER, "filled remanence, open AMS", 10.5, pal.weak);
    if !a.all {
        plots::marker(&p, egui::pos2(rect.right() - 130.0, y + 22.0), 2.6, Marker::Circle, pal.weak, true, pal.bg, false);
        plots::text(&p, egui::pos2(rect.right() - 122.0, y + 22.0), Align2::LEFT_CENTER, "measured remanences", 10.5, pal.weak);
    }
    let mut hits: Vec<(egui::Pos2, u8, usize, usize)> = vec![];
    if a.tensors.is_empty() {
        return hits;
    }
    // The selected cube of the followed file decides what the net emphasises; with no follow list it is
    // the tensor index, as before. Its axes get a yellow ring so the selection is visible on the stereonet.
    let sel_ti = a.follow_sel_name().and_then(|n| a.tensor_of_name(n));
    let emph = |i: usize| sel_ti.map_or(i == a.cur, |s| s == i);
    if !a.all {
        if a.follow_names.get(a.follow_sel).is_some_and(|n| a.tensor_of_name(n).is_none()) {
            // no tensor fit for this cube, but its measured remanences still belong on the net
            let name = a.follow_names[a.follow_sel].clone();
            if a.follow_meas.is_empty() {
                plots::text(&p, rect.left_top() + Vec2::new(10.0, 46.0), Align2::LEFT_TOP, format!("No remanence tensor for {}", name), 11.5, pal.weak);
            } else {
                for v in &a.follow_meas {
                    let (q, down) = net.pos(*v);
                    plots::marker(&p, q, 2.6, Marker::Circle, pal.weak, down, pal.bg, false);
                }
                plots::text(&p, rect.left_top() + Vec2::new(10.0, 46.0), Align2::LEFT_TOP, format!("No fitted remanence tensor for {name}: its n={} measured remanences are shown", a.follow_meas.len()), 11.5, pal.weak);
            }
            return hits;
        }
        let i = sel_ti.unwrap_or(a.cur).min(a.tensors.len() - 1);
        let m = a.matrix(i);
        for meas in a.tensors[i].measurements.iter().filter(|x| x.used) {
            let (q, down) = net.pos(mat_vec(&m, meas.vector));
            plots::marker(&p, q, 2.6, Marker::Circle, pal.weak, down, pal.bg, false);
            hits.push((q, 1, i, usize::MAX));
        }
    }
    let list: Vec<usize> = if a.all { (0..a.tensors.len()).collect() } else { vec![sel_ti.unwrap_or(a.cur).min(a.tensors.len() - 1)] };
    for &i in &list {
        let m = a.matrix(i);
        let strong = !a.all || emph(i);
        let r = 4.0 + if strong { 2.0 } else { 0.0 };
        if !a.hide_ams {
            if let Some(s) = a.ams_of(i) {
                let (_, v) = s.axes_of(a.out_phase);
                for k in 0..3 {
                    let (q, _) = net.pos(lower(mat_vec(&m, v[k])));
                    plots::marker(&p, q, r + 1.0, K_MARK[k], K_COL[k], false, pal.bg, a.picked.contains(&i));
                    hits.push((q, 4, i, k));
                }
            }
        }
        let t = &a.tensors[i];
        for k in 0..3 {
            let (q, _) = net.pos(lower(mat_vec(&m, t.vecs[k])));
            plots::marker(&p, q, r, K_MARK[k], K_COL[k], true, pal.bg, a.picked.contains(&i));
            if emph(i) {
                // yellow ring: the selected sub-specimen is recognisable on the net
                p.circle_stroke(q, r + 2.5, Stroke::new(1.8, SEL_YELLOW));
            }
            hits.push((q, 1, i, k));
        }
        if a.all && emph(i) {
            let (q, _) = net.pos(lower(mat_vec(&m, t.vecs[0])));
            plots::text(&p, q + Vec2::new(8.0, -8.0), Align2::LEFT_BOTTOM, a.label(i), 11.0, pal.fg);
        }
    }
    if zoom.is_zoomed() {
        plots::text(&p, egui::pos2(rect.left() + 8.0, rect.bottom() - 6.0), Align2::LEFT_BOTTOM, format!("zoom \u{d7}{:.1}   Esc resets", zoom.zoom), 11.0, pal.weak);
    }
    hits
}

const ARM_PARAMETERS: [&str; 20] = ["Mean tensor M (A/m)", "P", "Pj", "T", "L", "F", "Misfit (%)", "Positions (n)", "K1 remanence (A/m)", "K2 remanence (A/m)", "K3 remanence (A/m)", "K1 / mean", "K2 / mean", "K3 / mean", "K1 declination (°)", "K1 inclination (°)", "K2 declination (°)", "K2 inclination (°)", "K3 declination (°)", "K3 inclination (°)"];
fn arm_parameter_label(index: usize) -> String { ARM_PARAMETERS[index % ARM_PARAMETERS.len()].to_string() }
fn arm_parameter(cube: &crate::aniso_project::Cube, index: usize, kind: usize, geo: bool, a_mode: bool, out_phase: bool) -> Option<f64> {
    let raw = match kind { 0 => cube.aarm.as_ref(), 1 => cube.airm.as_ref(), _ => None };
    let t = raw.map(|r| if a_mode { r.a_mode_tensor().unwrap_or_else(|| r.clone()) } else { r.clone() });
    let ams = if kind == 2 { let s = cube.ams.as_ref()?; if out_phase && !s.has_out_phase() { return None; } Some(s.axes_of(out_phase)) } else { None };
    let k = if let Some(ref t) = t { t.k } else { ams.as_ref()?.0 };
    let axes = if let Some(ref t) = t { t.vecs } else { ams.as_ref()?.1 };
    let mean = (k[0] + k[1] + k[2]) / 3.0;
    let param = index % ARM_PARAMETERS.len();
    let value = match param {
        0 => t.as_ref()?.mean, 1 => k[0]/k[2], 2 => aniso::pj(k), 3 => aniso::shape_t(k), 4 => k[0]/k[1], 5 => k[1]/k[2], 6 => 100.0*t.as_ref()?.misfit, 7 => t.as_ref()?.n_positions as f64,
        8..=10 => t.as_ref()?.k[param - 8], 11..=13 => k[param - 11] / mean,
        _ => {
            let orient = match kind { 0 => cube.aarm_orient, 1 => cube.airm_orient, _ => cube.airm_orient.or(cube.aarm_orient) };
            let rotation = if geo { cube.ams.as_ref().and_then(|s| s.georot).or_else(|| orient.and_then(|o| o.matrix(Coord::Geo)))? } else { I3 };
            let (d, i) = to_di(lower(mat_vec(&rotation, axes[(param - 14) / 2])));
            if param % 2 == 0 { d } else { i }
        }
    };
    value.is_finite().then_some(value)
}
fn project_plot_points(a: &Aniso, axes: [usize; 2]) -> Vec<(String, String, f64, f64, bool, usize)> {
    let Some(project) = &a.project.project else { return Vec::new(); };
    let mut points = Vec::new();
    for kind in [2,1,0] { if !a.project.show[kind] { continue; }
        for (core,cubes) in &project.cubes { if !a.project.selected_cores.contains(core) { continue; } for (name,cube) in cubes {
            let selected = a.project.selected_cubes.contains(&(core.clone(),name.clone()));
            if let (Some(x),Some(y)) = (arm_parameter(cube,axes[0],kind,a.geo,a.a_mode,a.out_phase),arm_parameter(cube,axes[1],kind,a.geo,a.a_mode,a.out_phase)) { points.push((core.clone(),name.clone(),x,y,selected,kind)); }
        } }
    }
    points
}
fn project_scatter(a: &mut Aniso, ui: &mut Ui, rect: Rect, panel: usize, pal: &Pal) {
    let mut axes = a.plot_axes.unwrap_or([[0,2], [2,3], [1,5]])[panel];
    let colors = [Color32::from_rgb(160,55,40), Color32::from_rgb(80,155,230), Color32::from_rgb(180,110,210)];
    ui.horizontal_wrapped(|ui| { for (axis, label) in [(0,"X"),(1,"Y")] {
        egui::ComboBox::from_id_salt(("aniso_axis",panel,axis)).width(38.0).selected_text(label).show_ui(ui, |ui| {
            for n in 0..ARM_PARAMETERS.len() { ui.selectable_value(&mut axes[axis], n, arm_parameter_label(n)); }
        });
    }
        for (kind, label) in ["AARM", "AIRM", "AMS"].into_iter().enumerate() { if a.project.show[kind] { ui.colored_label(colors[kind], label); } }
    });
    a.plot_axes.get_or_insert([[0,2], [2,3], [1,5]])[panel] = axes;
    let plot = Rect::from_min_max(egui::pos2(rect.left()+74.0, ui.cursor().top()+22.0), egui::pos2(rect.right()-16.0, rect.bottom()-45.0));
    if plot.width() < 20.0 || plot.height() < 20.0 { return; }
    let points = project_plot_points(a, axes);
    let painter = ui.painter(); painter.rect_filled(plot, 0.0, pal.bg);
    painter.rect_stroke(plot, 0.0, Stroke::new(1.0,pal.grid), egui::StrokeKind::Inside);
    painter.text(egui::pos2(plot.center().x,rect.bottom()-3.0),Align2::CENTER_BOTTOM,arm_parameter_label(axes[0]),egui::FontId::proportional(12.0),pal.fg);
    painter.text(egui::pos2(rect.left()+2.0,plot.top()-2.0),Align2::LEFT_BOTTOM,format!("Y: {}",arm_parameter_label(axes[1])),egui::FontId::proportional(12.0),pal.fg);
    if points.is_empty() { painter.text(plot.center(),Align2::CENTER_CENTER,"No data for these parameters and visible types",egui::FontId::proportional(12.0),pal.weak); return; }
    let range = |v: Vec<f64>| { let min=v.iter().copied().fold(f64::INFINITY,f64::min); let max=v.iter().copied().fold(f64::NEG_INFINITY,f64::max); let pad=if max>min { (max-min)*0.08 } else { max.abs().max(1e-12)*0.05 }; (min-pad,max+pad) };
    let (xmin,xmax)=range(points.iter().map(|p|p.2).collect()); let (ymin,ymax)=range(points.iter().map(|p|p.3).collect());
    let resp = ui.interact(plot,ui.scope_id().with(("scatter",panel)),egui::Sense::click());
    let mut closest: Option<(f32,String,String,f64,f64,usize)> = None;
    for (core,name,x,y,selected,kind) in points {
        let q=egui::pos2(plot.left()+plot.width()*((x-xmin)/(xmax-xmin)) as f32,plot.bottom()-plot.height()*((y-ymin)/(ymax-ymin)) as f32);
        painter.circle_filled(q,if selected { 4.5 } else { 3.0 },if selected { SEL_YELLOW } else { colors[kind] });
        if let Some(pointer)=resp.hover_pos() { let d=pointer.distance(q); if d<12.0 && closest.as_ref().is_none_or(|c| d<=c.0) { closest=Some((d,core,name,x,y,kind)); } }
    }
    for (pos,text,align) in [(plot.left_bottom(),format!("{xmin:.3e}"),Align2::LEFT_TOP),(plot.right_bottom(),format!("{xmax:.3e}"),Align2::RIGHT_TOP),(plot.left_bottom(),format!("{ymin:.3e}"),Align2::RIGHT_BOTTOM),(plot.left_top(),format!("{ymax:.3e}"),Align2::RIGHT_TOP)] { painter.text(pos,align,text,egui::FontId::proportional(10.0),pal.weak); }
    if let Some((_,core,name,x,y,kind)) = closest { let clicked=resp.clicked(); resp.on_hover_text(format!("{core} / {name} · {}\n{}: {x:.4}\n{}: {y:.4}",["AARM","AIRM","AMS"][kind],arm_parameter_label(axes[0]),arm_parameter_label(axes[1]))); if clicked { let mods=ui.input(|i|i.modifiers); a.project.core=core; a.project.select_cube(&name,mods); } }
}

fn project_hover(a: &Aniso, net: &plots::Net, pointer: egui::Pos2) -> Option<(egui::Pos2, String)> {
    let project = a.project.project.as_ref()?;
    let mut best: Option<(f32, egui::Pos2, String)> = None;
    for kind in [2, 1, 0] {
        if !a.project.show[kind] { continue; }
        for (core, cubes) in &project.cubes {
            if !a.project.selected_cores.contains(core) { continue; }
            for (name, cube) in cubes {
                let raw = match kind { 0 => cube.aarm.as_ref(), 1 => cube.airm.as_ref(), _ => None };
                let tensor = raw.map(|t| if a.a_mode { t.a_mode_tensor().unwrap_or_else(|| t.clone()) } else { t.clone() });
                let axes = if kind == 2 { cube.ams.as_ref().and_then(|s| if a.out_phase && !s.has_out_phase() { None } else { Some(s.axes_of(a.out_phase).1) }) } else { tensor.as_ref().map(|t| t.vecs) };
                let Some(axes) = axes else { continue; };
                let orient = match kind { 0 => cube.aarm_orient, 1 => cube.airm_orient, _ => cube.airm_orient.or(cube.aarm_orient) };
                let rotation = if a.geo { let Some(m) = cube.ams.as_ref().and_then(|s| s.georot).or_else(|| orient.and_then(|o| o.matrix(Coord::Geo))) else { continue; }; m } else { I3 };
                for (axis, vector) in axes.iter().enumerate() {
                    let (pos, _) = net.pos(lower(mat_vec(&rotation, *vector)));
                    let distance = pos.distance(pointer);
                    if distance <= 12.0 && best.as_ref().is_none_or(|x| distance <= x.0) {
                        best = Some((distance, pos, format!("{core} / {name}   {} K{}", ["AARM", "AIRM", "AMS"][kind], axis + 1)));
                    }
                }
            }
        }
    }
    best.map(|(_, p, label)| (p, label))
}

fn draw_project_net(a: &Aniso, painter: &egui::Painter, net: &plots::Net, rect: Rect, pal: &Pal) -> Vec<(egui::Pos2, u8, usize, usize)> {
    let mut hits = Vec::new();
    let Some(project) = &a.project.project else { return hits; };
    let mut missing_geo = 0usize;
    let shades = [
        [Color32::from_rgb(160, 20, 20), Color32::from_rgb(15, 105, 35), Color32::from_rgb(20, 55, 160)],
        [Color32::from_rgb(215, 45, 45), Color32::from_rgb(35, 165, 65), Color32::from_rgb(40, 105, 220)],
        [Color32::from_rgb(255, 120, 120), Color32::from_rgb(115, 235, 140), Color32::from_rgb(120, 180, 255)],
    ];
    let outlines = [Color32::WHITE, Color32::BLACK, Color32::BLACK];
    let outline_widths = [0.9, 2.0, 1.3];
    let legend = rect.right_top() + Vec2::new(-150.0, 12.0);
    for (row, kind) in [2, 1, 0].into_iter().enumerate() {
        let y = legend.y + row as f32 * 17.0;
        plots::text(painter, egui::pos2(legend.x, y), Align2::LEFT_CENTER, ["AARM", "AIRM", "AMS"][kind], 11.0, pal.fg);
        for k in 0..3 { plots::marker_with_outline(painter, egui::pos2(legend.x + 66.0 + k as f32 * 22.0, y), 4.0, K_MARK[k], shades[kind][k], true, pal.bg, false, outlines[kind], outline_widths[kind]); }
    }
    plots::text(painter, egui::pos2(legend.x + 60.0, legend.y + 51.0), Align2::LEFT_CENTER, "K1   K2   K3", 10.0, pal.weak);
    for kind in [2, 1, 0] {
    for (core, cubes) in &project.cubes {
    for (name, cube) in cubes {
        let selected = a.project.selected_cubes.contains(&(core.clone(), name.clone()));
        if !a.project.selected_cores.contains(core) { continue; }
        let ams_rotation = cube.ams.as_ref().and_then(|s| s.georot);
            if !a.project.show[kind] { continue; }
            let raw = match kind { 0 => cube.aarm.as_ref(), 1 => cube.airm.as_ref(), _ => None };
            let tensor = raw.map(|t| if a.a_mode { t.a_mode_tensor().unwrap_or_else(|| t.clone()) } else { t.clone() });
            let axes = if kind == 2 { cube.ams.as_ref().and_then(|s| if a.out_phase && !s.has_out_phase() { None } else { Some(s.axes_of(a.out_phase).1) }) } else { tensor.as_ref().map(|t| t.vecs) };
            let Some(axes) = axes else { continue; };
            let orient = match kind { 0 => cube.aarm_orient, 1 => cube.airm_orient, _ => cube.airm_orient.or(cube.aarm_orient) };
            let rotation = if a.geo {
                let Some(rotation) = ams_rotation.or_else(|| orient.and_then(|o| o.matrix(Coord::Geo))) else { missing_geo += 1; continue; };
                rotation
            } else { I3 };
            let source_kind = if kind == 0 { crate::aniso_project::Kind::Aarm } else { crate::aniso_project::Kind::Airm };
            let tensor_index = project.links.iter().find(|l| l.core == *core && l.kind == source_kind).and_then(|l| a.files.iter().position(|f| *f == l.path)).and_then(|fi| a.tensors.iter().enumerate().find(|(i,t)| a.src.get(*i) == Some(&fi) && Aniso::canon_name(&t.name).eq_ignore_ascii_case(name)).map(|(i,_)| i));
            for k in 0..3 {
                let (q, _) = net.pos(lower(mat_vec(&rotation, axes[k])));
                let r = [4.0, 5.5, 7.0][kind] + if selected { 1.0 } else { 0.0 };
                plots::marker_with_outline(painter, q, r, K_MARK[k], shades[kind][k], true, pal.bg, selected || tensor_index.is_some_and(|i| a.picked.contains(&i)), outlines[kind], outline_widths[kind]);
                if let Some(i) = tensor_index { hits.push((q, if kind == 2 { 4 } else { 1 }, i, k)); }
            }
        }
    }
    }
    if missing_geo > 0 { plots::text(painter, rect.left_top() + Vec2::new(10.0, 46.0), Align2::LEFT_TOP, format!("No geographic orientation for n={missing_geo} datasets; those markers are hidden"), 11.5, pal.weak); }
    hits
}

fn detail(a: &Aniso, ui: &mut Ui, pal: &Pal) {
    if a.project.enabled && a.tensor_of_name(&a.project.cube).is_none() {
        ui.label(format!("{}: no fitted remanence tensor", a.project.cube));
        return;
    }
    let Some(t) = a.tensors.get(a.cur) else {
        ui.label(RichText::new("No specimen.").weak());
        return;
    };
    let m = a.matrix(a.cur);
    ui.label(RichText::new(a.label(a.cur)).strong().size(15.0));
    if let Some(f) = a.src.get(a.cur).and_then(|&k| a.files.get(k)) {
        ui.label(RichText::new(fname(f)).small().weak());
    }
    ui.horizontal(|ui| {
        ui.label(format!("Directions used: n={}    Misfit: {:.1} %", t.n_positions, t.misfit * 100.0));
        info_icon(ui, "Misfit: root mean square of the differences between the measured remanences and the ones the fitted tensor predicts, relative to the mean remanence. A misfit near or above the anisotropy degree (P - 1) means the tensor is poorly defined.");
    });
    let kn = t.k_norm();
    egui::Grid::new("an_axes").num_columns(4).striped(true).show(ui, |ui| {
        for h in ["", "k (norm.)", "Dec", "Inc"] {
            ui.label(RichText::new(h).strong());
        }
        ui.end_row();
        for k in 0..3 {
            let (d, i) = to_di(lower(mat_vec(&m, t.vecs[k])));
            ui.label(RichText::new(format!("K{}", k + 1)).color(K_COL[k]).strong());
            ui.label(format!("{:.4}", kn[k]));
            ui.label(format!("{d:.1}"));
            ui.label(format!("{i:.1}"));
            ui.end_row();
        }
    });
    ui.label(format!("P={:.3}  Pj={:.3}  T={:.3}  L={:.3}  F={:.3}", t.p(), t.pj(), t.t(), t.l(), t.f()));
    ui.label(format!("Mean remanence: {} A/m", arm_core::vbfmt::eng3(t.mean)));
    ui.separator();
    match a.ams_of(a.cur) {
        Some(s) => {
            let (k, v) = s.axes_of(a.out_phase);
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{} ({})", if a.out_phase { "Out-of-phase AMS" } else { "AMS" }, s.name)).strong().color(if a.out_phase { OOP_RED } else { ui.visuals().strong_text_color() }));
                info_icon(ui, "Angles between the remanence axes and the AMS axes of the same specimen (0° = parallel, 90° = perpendicular).");
            });
            let mean = (k[0] + k[1] + k[2]) / 3.0;
            egui::Grid::new("an_ams").num_columns(5).striped(true).show(ui, |ui| {
                for h in ["", "k (norm.)", "Dec", "Inc", "Angle"] {
                    ui.label(RichText::new(h).strong());
                }
                ui.end_row();
                for j in 0..3 {
                    let (d, i) = to_di(lower(mat_vec(&m, v[j])));
                    ui.label(RichText::new(format!("K{}", j + 1)).color(K_COL[j]).strong());
                    ui.label(format!("{:.4}", k[j] / mean));
                    ui.label(format!("{d:.1}"));
                    ui.label(format!("{i:.1}"));
                    ui.label(format!("{:.1}°", axis_angle(t.vecs[j], v[j])));
                    ui.end_row();
                }
            });
            ui.label(format!("Km={}  P={:.3}  T={:.3}", arm_core::vbfmt::eng3(s.km_of(a.out_phase)), k[0] / k[2], aniso::shape_t(k)));
        }
        None => {
            ui.label(RichText::new(if a.ams_set_of(a.cur).is_none() { "No AMS file for this JR6 file: choose one with Open AMS to compare the axes." } else { "No record with this specimen's name in the AMS file." }).weak());
        }
    }
    ui.separator();
    ui.horizontal(|ui| {
        ui.label(RichText::new("Measurements").strong());
        info_icon(ui, "Each line is one magnetizing direction: the Rema6 label as measured, the User-mode number it stands for, the measured remanence and the angle between that remanence and the field direction. Repeated directions: the last measurement is used, earlier ones are shown in grey.");
    });
    egui::ScrollArea::vertical().id_salt("an_meas").auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new("an_meas_g").num_columns(5).striped(true).show(ui, |ui| {
            for h in ["Label", "Dir.", "M [A/m]", "Dec/Inc", "Off"] {
                ui.label(RichText::new(h).strong());
            }
            ui.end_row();
            for meas in &t.measurements {
                let col = if meas.used { ui.visuals().text_color() } else { pal.weak };
                let (d, i) = to_di(meas.vector);
                ui.label(RichText::new(&meas.label).color(col).monospace());
                ui.label(RichText::new(format!("U{}", meas.position)).color(col).monospace());
                ui.label(RichText::new(arm_core::vbfmt::eng3(norm(meas.vector))).color(col));
                ui.label(RichText::new(format!("{d:.0}/{i:.0}")).color(col));
                let off = RichText::new(format!("{:.0}°", meas.off_angle)).color(if meas.off_angle > 45.0 { pal.sel } else { col });
                ui.label(off).on_hover_text("Angle between the remanence and the field direction; above 45° the label may be wrong");
                ui.end_row();
            }
        });
    });
}

fn table(a: &mut Aniso, ui: &mut Ui) {
    let mut pick = None;
    egui::ScrollArea::both().id_salt("an_tab").auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new("an_tab_g").striped(true).num_columns(14).show(ui, |ui| {
            for h in ["Specimen", "n", "Misfit %", "P", "Pj", "T", "K1 Dec/Inc", "K2 Dec/Inc", "K3 Dec/Inc", "AMS P", "AMS T", "K1 angle", "K3 angle"] {
                ui.label(RichText::new(h).strong());
            }
            ui.end_row();
            for i in 0..a.tensors.len() {
                let t = &a.tensors[i];
                let m = a.matrix(i);
                if ui.add(egui::Button::selectable(i == a.cur, RichText::new(a.label(i)).monospace())).clicked() {
                    pick = Some(i);
                }
                ui.label(format!("{}", t.n_positions));
                ui.label(format!("{:.1}", t.misfit * 100.0));
                ui.label(format!("{:.3}", t.p()));
                ui.label(format!("{:.3}", t.pj()));
                ui.label(format!("{:.3}", t.t()));
                for v in t.vecs {
                    let (d, inc) = to_di(lower(mat_vec(&m, v)));
                    ui.label(format!("{d:.0}/{inc:.0}"));
                }
                match a.ams_of(i) {
                    Some(s) => {
                        let (k, v) = s.axes_of(a.out_phase);
                        ui.label(format!("{:.3}", k[0] / k[2]));
                        ui.label(format!("{:.3}", aniso::shape_t(k)));
                        ui.label(format!("{:.0}°", axis_angle(t.vecs[0], v[0])));
                        ui.label(format!("{:.0}°", axis_angle(t.vecs[2], v[2])));
                    }
                    None => {
                        for _ in 0..4 {
                            ui.label("");
                        }
                    }
                }
                ui.end_row();
            }
        });
    });
    if let Some(i) = pick {
        a.cur = i;
        if a.project.enabled {
            if let Some(t) = a.tensors.get(i) { let name = Aniso::canon_name(&t.name).to_uppercase(); a.project.select_cube(&name, ui.input(|input| input.modifiers)); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_marker_buttons_filter_selected_and_all_specimens() {
        use crate::aniso_project::{Kind, Link, Project};
        let dir = std::env::temp_dir().join(format!("arm-project-marker-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        arm_core::demo::write_all(&dir).unwrap();
        let source = dir.join("demo_AIRM.jr6");
        let links = vec![Link { core: "CORE001".into(), kind: Kind::Aarm, path: source.clone() }, Link { core: "CORE001".into(), kind: Kind::Airm, path: source }, Link { core: "CORE001".into(), kind: Kind::Ams, path: dir.join("demo_AMS.ams") }];
        let project = Project::load(dir.join("project.json"), links, [12,0,12,90]).unwrap();
        let name = project.cubes["CORE001"].iter().find(|(_, c)| c.aarm.is_some() && c.airm.is_some() && c.ams.is_some()).unwrap().0.clone();
        let mut a = Aniso::default(); a.project.activate(project); a.project.cube = name; a.sync_project(&Prefs::default());
        let ctx = egui::Context::default();
        let mut count = 0;
        let mut run = |a: &Aniso| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let rect = egui::Rect::from_min_size(egui::pos2(0., 0.), Vec2::splat(600.));
                let net = plots::net_in_rect(rect, Prefs::default().proj, &plots::NetView::default());
                count = draw_project_net(a, ui.painter(), &net, rect, &Pal::new(true)).len();
            }); out.textures_delta.clear(); count
        };
        let all = run(&a); assert!(all > 9);
        a.project.selected_cubes.clear(); assert_eq!(run(&a), all);
        let all_points = project_plot_points(&a, [2, 3]);
        assert!(all_points.iter().any(|p| p.5 == 0) && all_points.iter().any(|p| p.5 == 1) && all_points.iter().any(|p| p.5 == 2));
        assert!(all_points.iter().all(|p| !p.4));
        a.project.show = [true, false, false]; let aarm = run(&a); assert!(aarm >= 3);
        assert!(project_plot_points(&a, [2, 3]).iter().all(|p| p.5 == 0));
        a.project.show = [false, true, false]; let airm = run(&a); assert!(airm >= 3);
        a.project.show = [false, false, true]; let ams = run(&a); assert!(ams >= 3);
        assert_eq!(all, aarm + airm + ams);
        a.project.show = [false, false, false]; assert_eq!(run(&a), 0);
    }

    #[test]
    fn project_core_change_keeps_each_cores_files_separate() {
        use crate::aniso_project::{Kind, Link, Project};
        let dir = std::env::temp_dir().join(format!("arm-project-core-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        arm_core::demo::write_all(&dir).unwrap();
        let first = dir.join("one.jr6"); let second = dir.join("two.jr6");
        std::fs::copy(dir.join("demo_AIRM.jr6"), &first).unwrap(); std::fs::copy(&first, &second).unwrap();
        let links = vec![Link { core: "ONE".into(), kind: Kind::Aarm, path: first.clone() }, Link { core: "TWO".into(), kind: Kind::Airm, path: second.clone() }];
        let project = Project::load(dir.join("project.json"), links, [12,0,12,90]).unwrap();
        let mut a = Aniso::default(); a.project.activate(project); let prefs = Prefs::default();
        a.sync_project(&prefs); assert_eq!(a.files, vec![first]);
        a.project.core = "TWO".into(); a.sync_project(&prefs); assert_eq!(a.files, vec![second]);
        assert_eq!(a.project.synced_core, "TWO");
    }
    #[test]
    fn project_hover_finds_ams_only_cubes_even_if_not_selected() {
        use crate::aniso_project::{Kind, Link, Project};
        let dir = std::env::temp_dir().join(format!("arm-hover-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        arm_core::demo::write_all(&dir).unwrap();
        let links = vec![Link { core: "CORE".into(), kind: Kind::Ams, path: dir.join("demo_AMS.ams") }];
        let mut project = Project::load(dir.join("p.json"), links, [12,0,12,90]).unwrap();
        let (name, cube) = project.cubes["CORE"].iter().find(|(_,c)| c.ams.is_some()).unwrap();
        let name = name.clone(); let axis = cube.ams.as_ref().unwrap().axes().1[0];
        project.cubes.get_mut("CORE").unwrap().retain(|n, _| *n == name);
        let mut a = Aniso::default(); a.project.activate(project); a.project.selected_cubes.clear();
        a.project.show = [false, false, true];
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), Vec2::splat(600.0));
        let net = plots::net_in_rect(rect, Prefs::default().proj, &plots::NetView::default());
        let (point, _) = net.pos(lower(axis));
        let (_, label) = project_hover(&a, &net, point).expect("AMS-only cube must be hoverable");
        assert!(label.contains(&name) && label.contains("AMS"));
    }

    #[test]
    fn plot_parameters_follow_the_chosen_remanence_source() {
        use crate::aniso_project::{Kind, Link, Project};
        let dir = std::env::temp_dir().join(format!("arm-project-params-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        arm_core::demo::write_all(&dir).unwrap();
        let source = dir.join("demo_AIRM.jr6");
        let links = vec![Link { core: "ONE".into(), kind: Kind::Aarm, path: source.clone() }, Link { core: "ONE".into(), kind: Kind::Airm, path: source }];
        let mut project = Project::load(dir.join("p.json"), links, [12,0,12,90]).unwrap();
        let cube = project.cubes.get_mut("ONE").unwrap().values_mut().find(|c| c.aarm.is_some() && c.airm.is_some()).unwrap();
        cube.aarm.as_mut().unwrap().k[0] *= 2.0;
        assert_ne!(arm_parameter(cube, 8, 0, false, false, false), arm_parameter(cube, 8, 1, false, false, false));
        assert!(arm_parameter(cube, 17, 0, false, false, false).is_some());
        assert!(arm_parameter(cube, 0, 2, false, false, false).is_none());
    }

    #[test]
    fn a_mode_toggle_switches_between_p15_and_a12() {
        let dir = std::env::temp_dir().join(format!("arm_ui_amode_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let jr6 = dir.join("p15_test.jr6");
        let k = [[2.0, 0.15, 0.0], [0.15, 1.4, 0.05], [0.0, 0.05, 1.0]];
        let m0 = [0.2, -0.1, 0.25];
        let mut content = String::new();
        for p in [1u32, 3, 5, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18] {
            let h = arm_core::aniso::position_dir(p).unwrap();
            let v = add(mat_vec(&k, h), m0);
            content.push_str(&format!(
                "S1        U{:<7} {:>6.2}{:>6.2}{:>6.2}   0   0   0   0   0   0   0 12  0  6  0   0\r\n",
                p, v[0], v[1], v[2]
            ));
        }
        std::fs::write(&jr6, content).unwrap();

        let mut a = Aniso::default();
        a.load(vec![jr6.clone()], &Prefs::default());
        assert_eq!(a.tensors.len(), 1);
        assert!(a.can_a_mode());
        assert!(!a.a_mode);
        assert_eq!(a.tensors[0].n_positions, 15);
        assert!((a.tensors[0].tensor[0][0] - k[0][0]).abs() > 0.025);

        a.a_mode = true;
        a.sync_scheme();
        assert_eq!(a.tensors[0].n_positions, 12);
        assert_eq!(a.tensors[0].measurements.iter().filter(|m| m.used).count(), 12);
        assert!((a.tensors[0].tensor[0][0] - k[0][0]).abs() < 0.02);
        assert!(a.table_text().contains("Remanence scheme: A_mode_U7_U18"));

        a.a_mode = false;
        a.sync_scheme();
        assert_eq!(a.tensors[0].n_positions, 15);
        assert!(a.table_text().contains("Remanence scheme: all_measured"));
    }
}
