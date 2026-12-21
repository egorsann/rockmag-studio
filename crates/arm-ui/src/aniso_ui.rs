//! Anisotropy of remanence (AIRM / AARM measured with Rema6's direction schemes) - not part of Remasoft.
//! Tensors come from the JR6 lines whose steps are Rema6 direction labels (U1..U18, P1..P15, A, B, C, D modes);
//! principal axes are compared with the AMS of the same specimens from an AGICO `.ams` file.

mod display;
use display::project_scatter;
use crate::app::info_icon;
use crate::plots::{self, Marker, Pal};
use crate::prefs::Prefs;
use ams_ui::plots as chart;
use arm_core::aniso::{self, AmsSpecimen, RemTensor};
use arm_core::dir::*;
use arm_core::orient::{Coord, OrientParams, Orientation};
use egui::{Align, Align2, Color32, Layout, Rect, RichText, Sense, Stroke, Ui, Vec2};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// K1 red squares, K2 green triangles, K3 blue circles.
const K_COL: [Color32; 3] = [Color32::from_rgb(0xe0, 0x30, 0x30), Color32::from_rgb(0x2e, 0xa8, 0x3c), Color32::from_rgb(0x30, 0x6c, 0xe8)];
/// red of the out-of-phase reminder (as in AMS Studio)
const OOP_RED: Color32 = Color32::from_rgb(0xe0, 0x20, 0x20);
const K_MARK: [Marker; 3] = [Marker::Square, Marker::Triangle, Marker::Circle];
/// ring around the axes of the selected sub-specimen on the net (user decision 2026-12-17)
const SEL_YELLOW: Color32 = Color32::from_rgb(255, 235, 40);
const ROW_H: f32 = 22.0;

pub(super) fn theme_of(pal: &Pal) -> chart::Theme {
    let accent = if pal.dark {
        Color32::from_rgb(106, 160, 255)
    } else {
        Color32::from_rgb(59, 130, 246)
    };
    chart::Theme { dark: pal.dark, k_colors: K_COL, accent }
}

/// Optional type filter held on the keyboard while rubber-band selecting in Project mode:
/// `1` = AARM, `2` = AIRM, `3` = AMS (combinations select the union).
pub(super) fn type_key_filter(ui: &Ui) -> Option<[bool; 3]> {
    ui.input(|i| {
        if i.modifiers.ctrl || i.modifiers.command || i.modifiers.alt {
            return None;
        }
        let a = i.key_down(egui::Key::Num1);
        let b = i.key_down(egui::Key::Num2);
        let c = i.key_down(egui::Key::Num3);
        (a || b || c).then_some([a, b, c])
    })
}

#[derive(Clone)]
pub struct AmsSet {
    pub path: PathBuf,
    pub recs: Vec<AmsSpecimen>,
}

#[derive(Clone)]
pub struct RowEntry {
    pub idx: usize,
    pub ti: Option<usize>,
    pub name: String,
}

#[derive(Clone)]
struct AnisoListDrag {
    anchor: usize,
    base_cubes: BTreeSet<(String, String)>,
    base_picked: Vec<usize>,
}

#[derive(Clone)]
struct ProjectNetHit {
    pos: egui::Pos2,
    core: String,
    name: String,
    kind: usize,
    axis: usize,
    dec: f64,
    inc: f64,
    ti: Option<usize>,
}

pub struct Aniso {
    pub project: crate::aniso_project::Workspace,
    pub show_detail_overlay: bool,
    pub show_table_overlay: bool,
    display: display::DisplayOptions,
    plot_axes: Option<[[usize; 2]; 3]>,
    pub list_filter: String,
    pub list_rev: bool,
    pub list_sel_only: bool,
    pub specs_open: bool,
    list_anchor: Option<usize>,
    list_drag: Option<AnisoListDrag>,
    pub maximized_pane: Option<usize>,
    pub pane_rects: [Option<Rect>; 4],
    pub pane_hover: [String; 4],
    pane_hover_next: [String; 4],
    pub pane_settings: [bool; 4],
    pane_arrow_rect: [Rect; 4],
    pub marker_size: f32,
    pub show_caption: bool,
    pub show_legend: bool,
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

impl Default for Aniso {
    fn default() -> Self {
        Self {
            project: Default::default(),
            show_detail_overlay: false,
            show_table_overlay: false,
            display: Default::default(),
            plot_axes: None,
            list_filter: String::new(),
            list_rev: false,
            list_sel_only: false,
            specs_open: true,
            list_anchor: None,
            list_drag: None,
            maximized_pane: None,
            pane_rects: [None; 4],
            pane_hover: Default::default(),
            pane_hover_next: Default::default(),
            pane_settings: [false; 4],
            pane_arrow_rect: [Rect::NOTHING; 4],
            marker_size: 4.5,
            show_caption: true,
            show_legend: true,
            files: Vec::new(),
            tensors: Vec::new(),
            full_tensors: Vec::new(),
            src: Vec::new(),
            labels: Vec::new(),
            orient: Vec::new(),
            ams_sets: Vec::new(),
            file_ams: Vec::new(),
            notes: Vec::new(),
            cur: 0,
            geo: false,
            all: false,
            hide_ams: false,
            out_phase: false,
            a_mode: false,
            scroll_cur: false,
            picked: Vec::new(),
            follow_names: Vec::new(),
            follow_sel: 0,
            picked_ext: None,
            follow_meas: Vec::new(),
            net_press: None,
            oop_hint: None,
            msg: None,
        }
    }
}

fn fname(p: &std::path::Path) -> String {
    p.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default()
}

impl Aniso {
    pub fn has_geo(&self) -> bool {
        let project_geo = self
            .project
            .project
            .as_ref()
            .filter(|_| self.project.enabled)
            .and_then(|p| p.cubes.get(&self.project.core))
            .is_some_and(|cubes| {
                cubes.values().any(|c| {
                    c.ams.as_ref().and_then(|s| s.georot).is_some()
                        || c.aarm_orient.or(c.airm_orient).is_some_and(|o| o.available(Coord::Geo))
                })
            });
        project_geo
            || (0..self.tensors.len()).any(|i| {
                self.ams_of(i).and_then(|s| s.georot).is_some()
                    || self.orient.get(i).copied().flatten().is_some_and(|o| o.available(Coord::Geo))
            })
    }

    pub fn has_out_phase(&self) -> bool {
        let project_out = self
            .project
            .project
            .as_ref()
            .filter(|_| self.project.enabled)
            .is_some_and(|p| p.cubes.values().flat_map(|m| m.values()).any(|c| c.ams.as_ref().is_some_and(|s| s.has_out_phase())));
        project_out || self.ams_sets.iter().any(|s| s.recs.iter().any(|r| r.has_out_phase()))
    }

    pub fn close_overlays(&mut self) -> bool {
        let mut closed = false;
        if self.project.close_modal() {
            closed = true;
        }
        if self.show_detail_overlay {
            self.show_detail_overlay = false;
            closed = true;
        }
        if self.show_table_overlay {
            self.show_table_overlay = false;
            closed = true;
        }
        if self.pane_settings.iter().any(|&o| o) {
            self.pane_settings = [false; 4];
            closed = true;
        }
        if self.maximized_pane.take().is_some() {
            closed = true;
        }
        closed
    }

    pub fn has_selection(&self) -> bool {
        if self.project.enabled {
            !self.project.selected_cubes.is_empty()
        } else {
            !self.picked.is_empty()
        }
    }

    pub fn clear_selection(&mut self) {
        if self.project.enabled {
            self.project.clear_cube_selection();
        }
        self.picked.clear();
    }

    pub fn is_any_zoomed(&self, net_zoom: &plots::NetView) -> bool {
        net_zoom.is_zoomed() || self.display.is_any_zoomed()
    }

    pub fn reset_all_zooms(&mut self, net_zoom: &mut plots::NetView) {
        net_zoom.reset();
        self.display.reset_all_zooms();
    }

    pub fn displayed_rows(&self) -> Vec<RowEntry> {
        let following = self.project.enabled || !self.follow_names.is_empty();
        let rows_n = if following { self.follow_names.len() } else { self.tensors.len() };
        let needle = self.list_filter.trim().to_ascii_lowercase();
        let mut rows: Vec<RowEntry> = (0..rows_n)
            .filter_map(|i| {
                let name = if following { self.follow_names[i].clone() } else { self.label(i).to_string() };
                let ti = if following { self.tensor_of_name(&self.follow_names[i]) } else { Some(i) };
                if !needle.is_empty() && !name.to_ascii_lowercase().contains(&needle) {
                    return None;
                }
                if self.list_sel_only {
                    let sel = if self.project.enabled {
                        self.project.selected_cubes.contains(&(self.project.core.clone(), name.clone()))
                    } else if let Some(t) = ti {
                        self.picked.contains(&t) || (self.picked.is_empty() && if following { i == self.follow_sel } else { i == self.cur })
                    } else {
                        self.picked.is_empty() && following && i == self.follow_sel
                    };
                    if !sel {
                        return None;
                    }
                }
                Some(RowEntry { idx: i, ti, name })
            })
            .collect();
        if self.list_rev {
            rows.sort_by(|a, b| b.name.to_ascii_lowercase().cmp(&a.name.to_ascii_lowercase()));
        }
        rows
    }

    pub fn select_all(&mut self) {
        if self.project.enabled {
            self.project.select_all_visible();
        } else {
            let rows = self.displayed_rows();
            let mut next = Vec::new();
            for r in rows {
                if let Some(ti) = r.ti {
                    if !next.contains(&ti) {
                        next.push(ti);
                    }
                }
            }
            next.sort_unstable();
            self.picked = next;
        }
    }

    pub fn invert_selection(&mut self) {
        if self.project.enabled {
            self.project.invert_selection();
        } else {
            let rows = self.displayed_rows();
            let mut next = self.picked.clone();
            for r in rows {
                if let Some(ti) = r.ti {
                    if let Some(pos) = next.iter().position(|&x| x == ti) {
                        next.remove(pos);
                    } else {
                        next.push(ti);
                    }
                }
            }
            next.sort_unstable();
            self.picked = next;
        }
    }

    pub fn step_subspecimen(&mut self, delta: i32) {
        let rows = self.displayed_rows();
        if rows.is_empty() {
            return;
        }
        let cur_pos = if self.project.enabled {
            rows.iter().position(|r| r.name == self.project.cube)
        } else if !self.follow_names.is_empty() {
            rows.iter().position(|r| r.idx == self.follow_sel)
        } else {
            rows.iter().position(|r| r.idx == self.cur)
        };
        let next_pos = match (cur_pos, delta > 0) {
            (Some(p), true) => (p as i32 + delta).clamp(0, rows.len() as i32 - 1) as usize,
            (Some(p), false) => (p as i32 + delta).clamp(0, rows.len() as i32 - 1) as usize,
            (None, true) => 0,
            (None, false) => rows.len() - 1,
        };
        let target = &rows[next_pos];
        if self.project.enabled {
            self.project.select_cube_in_core(&self.project.core.clone(), &target.name, egui::Modifiers::NONE);
            if !self.project.selected_cubes.contains(&(self.project.core.clone(), target.name.clone())) {
                self.project.selected_cubes.insert((self.project.core.clone(), target.name.clone()));
            }
        } else if !self.follow_names.is_empty() {
            self.follow_sel = target.idx;
            self.picked_ext = Some(target.idx);
        }
        if let Some(ti) = target.ti {
            self.cur = ti;
        }
        self.list_anchor = Some(next_pos);
        self.scroll_cur = true;
    }

    pub fn toggle_maximize_at(&mut self, pos: Option<egui::Pos2>) {
        if self.maximized_pane.is_some() {
            self.maximized_pane = None;
            return;
        }
        if !self.project.enabled {
            return;
        }
        if let Some(p) = pos {
            if let Some(slot) = self.pane_rects.iter().position(|r| r.is_some_and(|rect| rect.contains(p))) {
                self.maximized_pane = Some(slot);
                return;
            }
        }
        self.maximized_pane = Some(0);
    }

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
    egui::Panel::top("arm_aniso_toolbar")
        .show_separator_line(true)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let tables_cfg = egui::containers::menu::MenuConfig::new()
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
                egui::containers::menu::MenuButton::new("Tables")
                    .config(tables_cfg)
                    .ui(ui, |ui| {
                        let mut d_open = a.show_detail_overlay;
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut d_open, "Specimen details").changed() {
                                a.show_detail_overlay = d_open;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new("F1").weak().small());
                            });
                        });
                        let mut t_open = a.show_table_overlay;
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut t_open, "Anisotropy table").changed() {
                                a.show_table_overlay = t_open;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new("F2").weak().small());
                            });
                        });
                    });
                ui.radio_value(&mut a.geo, false, "Specimen").on_hover_text("Specimen coordinates (F5)");
                let has_geo = a.has_geo();
                ui.add_enabled_ui(has_geo, |ui| ui.radio_value(&mut a.geo, true, "Geographic").on_hover_text("Geographic coordinates (F6)"));
                info_icon(ui, "Geographic axes use the drill-core / Owens reorientation from the paired AMS _geo file when present, else the orientation in the JR6 lines. Both the remanence and the AMS axes are rotated together.");
                ui.separator();
                if !a.project.enabled { ui.checkbox(&mut a.all, "All specimens"); }
                if a.project.enabled {
                    for (i, label) in ["AARM", "AIRM", "AMS"].iter().enumerate() {
                        let tip = format!("Show/hide {label} (hold {} while drag-selecting on a plot to pick only {label})", i + 1);
                        if ui.selectable_label(a.project.show[i], *label).on_hover_text(tip).clicked() { a.project.show[i] = !a.project.show[i]; }
                    }
                    info_icon(
                        ui,
                        "Show or hide each anisotropy dataset on the stereonet and plots (AARM: anhysteretic remanence, AIRM: isothermal remanence, AMS: low-field susceptibility).\nHold 1 (AARM), 2 (AIRM), or 3 (AMS) while drag-selecting on any plot to pick only those types.",
                    );
                } else { ui.checkbox(&mut a.hide_ams, "Hide AMS"); }
                ui.separator();
                a.display.controls(ui);
                info_icon(
                    ui,
                    "K1 (red squares) is the maximum axis, K2 (green triangles) intermediate, K3 (blue circles) minimum.\nClick K1/K2/K3 to toggle an axis across all datasets, or open Axes & planes to toggle individual datasets and principal planes (K2\u{2013}K3, K1\u{2013}K3, K1\u{2013}K2).",
                );
                ui.separator();
                phase_buttons(a, ui, prefs);
                ui.separator();
                scheme_button(a, ui);
                info_icon(
                    ui,
                    "Fits the remanence tensor from only the 12 antipodal face-diagonal positions (U7\u{2013}U18), dropping unpaired axial steps (+X, +Y, +Z / U1\u{2013}U6) so any constant un-demagnetized residual cancels.",
                );
            });
        });
    if !a.specs_open {
        crate::app::collapsed_strip(ui, "an_specs_strip", "Show subspecimens list", "S\nu\nb\ns", &mut a.specs_open);
    } else {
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
        let total_n = if following { a.follow_names.len() } else { a.tensors.len() };
        let rows = a.displayed_rows();
        let is_filtering = !a.list_filter.trim().is_empty() || a.list_sel_only;
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Subspecimens (n={total_n})")).strong());
            info_icon(
                ui,
                "Cubes of the active core (or open file).\nClick selects; Ctrl+click toggles; Shift+click selects a range in the displayed order; drag sweeps rows.\nUse Q / E or Up / Down to step, Ctrl+A to select all, Shift+Ins to invert, Esc to clear.",
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("«").on_hover_text("Hide subspecimens list").clicked() {
                    a.specs_open = false;
                }
                if is_filtering {
                    ui.label(RichText::new(format!("(n={}) of (n={total_n})", rows.len())).small().weak());
                }
            });
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let sort = if a.list_rev { "Z-A" } else { "A-Z" };
            if ui.small_button(sort).on_hover_text("Sort subspecimens alphabetically / in reverse").clicked() {
                a.list_rev = !a.list_rev;
            }
            let clear_w = if a.list_filter.is_empty() { 0.0 } else { 22.0 };
            let w = (ui.available_width() - clear_w).max(40.0);
            ui.add(egui::TextEdit::singleline(&mut a.list_filter).hint_text("filter").desired_width(w));
            if !a.list_filter.is_empty() && ui.small_button("\u{d7}").on_hover_text("Clear filter").clicked() {
                a.list_filter.clear();
            }
        });
        ui.checkbox(&mut a.list_sel_only, "Selected only")
            .on_hover_text("Show only selected subspecimens (Ctrl+click toggles, Shift+click selects a range, drag sweeps)");
        let sel_n = if a.project.enabled { a.project.selected_cubes.len() } else { a.picked.len() };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new(format!("Selected (n={sel_n})")).small().strong());
            ui.add_enabled_ui(rows.iter().any(|r| r.ti.is_some()) || a.project.enabled, |ui| {
                if ui.small_button("Invert").on_hover_text("Invert selection (Shift+Ins)").clicked() {
                    a.invert_selection();
                }
            });
            ui.add_enabled_ui(sel_n > 0, |ui| {
                if ui.small_button("Clear").on_hover_text("Clear selection (Esc / Ctrl+Shift+F12)").clicked() {
                    a.clear_selection();
                }
            });
        });
        let wn = rows.iter().map(|r| r.name.chars().count()).max().unwrap_or(4);
        // Reserve bottom space for the export button first so it never collides with the scroll list.
        egui::Panel::bottom("an_specs_export").frame(egui::Frame::NONE).show(ui, |ui| {
            ui.add_space(4.0);
            if ui.add_enabled(!a.tensors.is_empty(), egui::Button::new("Save table (.csv) ...").min_size(Vec2::new(ui.available_width(), 26.0))).clicked() {
                a.save_table(prefs);
            }
        });
        let mods = ui.input(|i| i.modifiers);
        let down = ui.input(|i| i.pointer.primary_down());
        let pointer = ui.input(|i| i.pointer.interact_pos());
        if !down {
            a.list_drag = None;
        }
        let mut started: Option<usize> = None;
        let mut clicked: Option<usize> = None;
        let mut hot: Option<usize> = None;
        let scroll_cur = a.scroll_cur;
        egui::ScrollArea::vertical().id_salt("an_specs_scroll").auto_shrink([false, false]).show_rows(ui, ROW_H, rows.len(), |ui, range| {
            for pos in range {
                let row = &rows[pos];
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(40.0), ROW_H), Sense::click_and_drag());
                let (tail, mark, tip) = match row.ti {
                    Some(t) if a.ams_of(t).is_some() => (format!(" (n={})", a.tensors[t].n_positions), " AMS", "An AMS record of this specimen is open"),
                    Some(t) => (format!(" (n={})", a.tensors[t].n_positions), "", "No AMS record with this name"),
                    None => (String::new(), "", "No remanence tensor for this cube"),
                };
                let project_flags = a
                    .project
                    .project
                    .as_ref()
                    .filter(|_| a.project.enabled)
                    .and_then(|p| p.cubes.get(&a.project.core))
                    .and_then(|c| c.get(&row.name))
                    .map(|c| {
                        format!(
                            "{}{}{}",
                            if a.project.show[0] && c.aarm.is_some() { " AARM" } else { "" },
                            if a.project.show[1] && c.airm.is_some() { " AIRM" } else { "" },
                            if a.project.show[2] && c.ams.is_some() { " AMS" } else { "" }
                        )
                    });
                let text = if let Some(flags) = project_flags {
                    format!("{}{flags}", row.name)
                } else {
                    format!("{:<wn$}{tail}{mark}", row.name)
                };
                let is_cur = if a.project.enabled {
                    row.name == a.project.cube
                } else if following {
                    row.idx == a.follow_sel
                } else {
                    row.idx == a.cur
                };
                let sel = if a.project.enabled {
                    a.project.selected_cubes.contains(&(a.project.core.clone(), row.name.clone()))
                } else if !a.picked.is_empty() {
                    row.ti.is_some_and(|t| a.picked.contains(&t))
                } else {
                    is_cur
                };
                let v = ui.visuals();
                let bg = if sel {
                    v.selection.bg_fill
                } else if is_cur {
                    v.selection.bg_fill.gamma_multiply(0.55)
                } else if resp.hovered() {
                    v.widgets.hovered.weak_bg_fill
                } else {
                    Color32::TRANSPARENT
                };
                if bg != Color32::TRANSPARENT {
                    ui.painter().rect_filled(rect.shrink2(Vec2::new(1.0, 0.5)), 3.0, bg);
                }
                if sel {
                    let bar = Rect::from_min_max(rect.min + Vec2::new(1.0, 2.5), egui::pos2(rect.min.x + 4.0, rect.max.y - 2.5));
                    ui.painter().rect_filled(bar, 1.0, v.selection.stroke.color);
                }
                let col = if sel || is_cur { v.strong_text_color() } else { v.text_color() };
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(Rect::from_min_max(egui::pos2(rect.min.x + 8.0, rect.min.y), rect.max))
                        .layout(Layout::left_to_right(Align::Center)),
                );
                child.add(egui::Label::new(RichText::new(text).monospace().color(col)).truncate().selectable(false));
                if is_cur && scroll_cur {
                    resp.scroll_to_me(None);
                    a.scroll_cur = false;
                }
                let resp = resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(format!("{tip}\nClick selects; Ctrl+click toggles; Shift+click selects a range; drag sweeps rows"));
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
            let base_cubes = if additive { a.project.selected_cubes.clone() } else { Default::default() };
            let base_picked = if additive { a.picked.clone() } else { Vec::new() };
            a.list_drag = Some(AnisoListDrag { anchor: pos, base_cubes, base_picked });
        }
        if down && a.list_drag.is_some() {
            if let (Some(d), Some(cur_pos)) = (&a.list_drag, hot) {
                let (lo, hi) = (d.anchor.min(cur_pos), d.anchor.max(cur_pos));
                if a.project.enabled {
                    let mut next = d.base_cubes.clone();
                    for r in &rows[lo..=hi] {
                        next.insert((a.project.core.clone(), r.name.clone()));
                    }
                    a.project.selected_cubes = next;
                    a.project.cube = rows[cur_pos].name.clone();
                } else {
                    let mut next = d.base_picked.clone();
                    for r in &rows[lo..=hi] {
                        if let Some(ti) = r.ti {
                            if !next.contains(&ti) {
                                next.push(ti);
                            }
                        }
                    }
                    next.sort_unstable();
                    a.picked = next;
                    if let Some(ti) = rows[cur_pos].ti {
                        a.cur = ti;
                    }
                    if following {
                        a.follow_sel = rows[cur_pos].idx;
                    }
                }
                a.list_anchor = Some(d.anchor);
            }
        } else if let Some(pos) = clicked {
            let row = &rows[pos];
            if a.project.enabled {
                let order: Vec<String> = rows.iter().map(|r| r.name.clone()).collect();
                a.project.select_cube_in_order(&row.name, &order, mods);
            } else if mods.shift {
                let anchor = a.list_anchor.unwrap_or(pos).min(rows.len() - 1);
                let (lo, hi) = (anchor.min(pos), anchor.max(pos));
                if !(mods.ctrl || mods.command) {
                    a.picked.clear();
                }
                for r in &rows[lo..=hi] {
                    if let Some(ti) = r.ti {
                        if !a.picked.contains(&ti) {
                            a.picked.push(ti);
                        }
                    }
                }
                a.picked.sort_unstable();
                if following {
                    a.follow_sel = row.idx;
                    a.picked_ext = Some(row.idx);
                }
            } else if mods.ctrl || mods.command {
                if let Some(ti) = row.ti {
                    if let Some(p) = a.picked.iter().position(|&x| x == ti) {
                        a.picked.remove(p);
                    } else {
                        a.picked.push(ti);
                        a.picked.sort_unstable();
                    }
                }
                a.list_anchor = Some(pos);
            } else {
                a.picked.clear();
                if following {
                    a.follow_sel = row.idx;
                    a.picked_ext = Some(row.idx);
                }
                a.list_anchor = Some(pos);
            }
            if let Some(ti) = row.ti {
                a.cur = ti;
            }
        }
    });
    }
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
    // Collect hover readouts for this frame while displaying the previous frame's readouts in pane headers.
    a.pane_hover_next = Default::default();
    a.pane_rects = [None; 4];
    let mut out = None;
    egui::CentralPanel::default().frame(egui::Frame::NONE.inner_margin(4.0).fill(ui.visuals().panel_fill)).show(ui, |ui| {
        let rect = ui.available_rect_before_wrap();
        if a.project.enabled && rect.width() > 440.0 && rect.height() > 280.0 {
            if let Some(max_slot) = a.maximized_pane {
                a.pane_rects[max_slot] = Some(rect);
                if max_slot == 0 {
                    out = Some(rect);
                    let body = display::pane_frame(a, ui, rect, 0, "Stereonet", pal, None);
                    net(a, ui, body, prefs, pal, zoom);
                } else {
                    let panel = max_slot - 1;
                    ui.scope_builder(egui::UiBuilder::new().max_rect(rect).id_salt(("an_plot_max", panel)), |ui| project_scatter(a, ui, rect, panel, pal));
                }
            } else {
                let gap = 5.0;
                let mid = rect.center();
                let nets = Rect::from_min_max(rect.min, egui::pos2(mid.x - gap * 0.5, mid.y - gap * 0.5));
                let panels = [
                    Rect::from_min_max(egui::pos2(mid.x + gap * 0.5, rect.top()), egui::pos2(rect.right(), mid.y - gap * 0.5)),
                    Rect::from_min_max(egui::pos2(rect.left(), mid.y + gap * 0.5), egui::pos2(mid.x - gap * 0.5, rect.bottom())),
                    Rect::from_min_max(egui::pos2(mid.x + gap * 0.5, mid.y + gap * 0.5), rect.max),
                ];
                a.pane_rects[0] = Some(nets);
                out = Some(nets);
                let net_body = display::pane_frame(a, ui, nets, 0, "Stereonet", pal, None);
                net(a, ui, net_body, prefs, pal, zoom);
                for (index, prect) in panels.into_iter().enumerate() {
                    a.pane_rects[index + 1] = Some(prect);
                    ui.scope_builder(egui::UiBuilder::new().max_rect(prect).id_salt(("an_plot", index)), |ui| project_scatter(a, ui, prect, index, pal));
                }
            }
        } else {
            a.pane_rects[0] = Some(rect);
            out = Some(rect);
            let net_body = display::pane_frame(a, ui, rect, 0, "Stereonet", pal, None);
            net(a, ui, net_body, prefs, pal, zoom);
        }
    });
    if a.pane_hover != a.pane_hover_next {
        a.pane_hover = std::mem::take(&mut a.pane_hover_next);
        ctx.request_repaint();
    }
    out
}

/// AMS-style bottom status bar showing counts `(n=...)`, coordinate system, phase, and active file.
pub fn status_bar(a: &Aniso, ui: &mut Ui, pal: &Pal) {
    let (cells, _) = if a.project.enabled {
        let cores_n = a.project.project.as_ref().map_or(0, |p| p.cubes.len());
        let sub_n = a.project.project.as_ref().and_then(|p| p.cubes.get(&a.project.core)).map_or(0, |m| m.len());
        let vis_n = a.project.visible_names().len();
        let sel_n = a.project.selected_cubes.len();
        let fname_s = a.project.project.as_ref().map(|p| fname(&p.path)).unwrap_or_else(|| "No project".into());
        (
            vec![
                (format!("Cores (n={cores_n})"), Color32::from_rgb(255, 190, 245), 0.0f32),
                (format!("Cubes (n={sub_n})"), Color32::from_rgb(130, 235, 130), 0.0),
                (format!("Visible (n={vis_n})"), Color32::from_rgb(110, 240, 245), 0.0),
                (format!("Sel (n={sel_n})"), Color32::from_rgb(255, 245, 90), 0.0),
                (if a.geo { "GEO" } else { "SPEC" }.to_string(), Color32::from_rgb(180, 210, 255), 0.0),
                (if a.out_phase { "Out-of-phase" } else { "In-phase" }.to_string(), if a.out_phase { Color32::from_rgb(255, 150, 150) } else { Color32::from_rgb(180, 245, 180) }, 0.0),
                (format!("{}  \u{b7}  {fname_s}", a.project.core), Color32::from_rgb(140, 245, 140), 1.0),
            ],
            true,
        )
    } else {
        let tn = a.tensors.len();
        let ams_n = (0..tn).filter(|&i| a.ams_of(i).is_some()).count();
        let sel_n = a.picked.len();
        let cur_file = a.src.get(a.cur).and_then(|&fi| a.files.get(fi)).map(|p| fname(p)).unwrap_or_else(|| "NO FILE OPEN".into());
        (
            vec![
                (format!("Tensors (n={tn})"), Color32::from_rgb(255, 190, 245), 0.0f32),
                (format!("AMS (n={ams_n})"), Color32::from_rgb(130, 235, 130), 0.0),
                (format!("Sel (n={sel_n})"), Color32::from_rgb(255, 245, 90), 0.0),
                (if a.geo { "GEO" } else { "SPEC" }.to_string(), Color32::from_rgb(180, 210, 255), 0.0),
                (if a.out_phase { "Out-of-phase" } else { "In-phase" }.to_string(), if a.out_phase { Color32::from_rgb(255, 150, 150) } else { Color32::from_rgb(180, 245, 180) }, 0.0),
                (cur_file, Color32::from_rgb(140, 245, 140), 1.0),
            ],
            false,
        )
    };
    let h = 24.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
    let fixed_count = cells.iter().filter(|c| c.2 == 0.0).count();
    let fixed_w = 104.0;
    let flex = (rect.width() - fixed_count as f32 * fixed_w).max(80.0);
    let mut x = rect.min.x;
    for (text, col, f) in cells {
        let w = if f == 0.0 { fixed_w } else { flex };
        let r = Rect::from_min_size(egui::pos2(x, rect.min.y), Vec2::new(w, h));
        let col = if pal.dark { col.gamma_multiply(0.58) } else { col };
        ui.painter().rect_filled(r.shrink(1.0), 4.0, col);
        let tc = if pal.dark { Color32::WHITE } else { Color32::BLACK };
        ui.painter()
            .with_clip_rect(r)
            .text(egui::pos2(r.min.x + 8.0, r.center().y), Align2::LEFT_CENTER, text, egui::FontId::proportional(12.0), tc);
        x += w;
    }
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
    let th = theme_of(pal);
    let net_rect = rect.shrink2(Vec2::new(0.0, 14.0));
    let mods = ui.input(|i| i.modifiers);
    let resp = ui.interact(
        rect,
        ui.scope_id().with("aniso_stereo_net"),
        Sense::click_and_drag(),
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
    let (live, done) = if resp.dragged_by(egui::PointerButton::Middle) { (None, None) } else { chart::band(ui, &resp, "band") };
    a.net_press = live.map(|r| r.min);
    let hover = resp.hover_pos().or_else(|| ui.input(|i| i.pointer.hover_pos()));
    let p = ui.painter_at(rect);

    if a.project.enabled {
        let project_hits = draw_net_project(a, ui, rect, prefs, pal, zoom);
        if let Some(l) = live {
            chart::paint_band(ui, rect, l, &th);
        }
        let mask = crate::app::k_axis_mask(mods);
        let type_keys = type_key_filter(ui);
        let allows = |h: &ProjectNetHit| mask[h.axis] && type_keys.is_none_or(|tk| tk[h.kind]);
        if let Some(r) = done {
            let mut picked_keys: Vec<(String, String)> = Vec::new();
            for h in project_hits.iter().filter(|h| allows(h) && r.contains(h.pos)) {
                let key = (h.core.clone(), h.name.clone());
                if !picked_keys.contains(&key) {
                    picked_keys.push(key);
                }
            }
            a.project.apply_band_cubes(picked_keys, false);
        }
        let nearest = hover.and_then(|hp| {
            project_hits
                .iter()
                .filter_map(|h| {
                    let d = h.pos.distance(hp);
                    (d <= 10.0).then_some((d, h))
                })
                .min_by(|x, y| x.0.total_cmp(&y.0))
                .map(|(_, h)| h)
        });
        if let Some(h) = nearest {
            let kind_name = ["AARM", "AIRM", "AMS"][h.kind];
            a.pane_hover_next[0] = format!("{} / {} \u{b7} {kind_name} K{}   Dec = {:5.1}   Inc = {:4.1}", h.core, h.name, h.axis + 1, h.dec, h.inc);
            if mods.alt {
                chart::label_box(&p, rect, h.pos, format!("{} / {}   {kind_name} K{}", h.core, h.name, h.axis + 1), &th);
            }
            if resp.clicked() {
                a.project.select_cube_in_core(&h.core, &h.name, mods);
                if let Some(ti) = h.ti {
                    a.cur = ti;
                }
            }
        }
        return;
    }

    let hits = draw_net_inner(a, ui, rect, prefs, pal, zoom, false);
    if a.tensors.is_empty() {
        return;
    }
    if let Some(l) = live {
        chart::paint_band(ui, rect, l, &th);
    }
    let mask = crate::app::k_axis_mask(mods);
    if let Some(r) = done {
        a.picked = crate::app::aniso_band_pick(&hits, r, mask);
    }
    if let Some(nearest) = crate::app::nearest_hit(&hits, hover) {
        let label = match nearest.1 {
            4 => format!("{}  K{} AMS ({})", a.label(nearest.2), nearest.3 + 1, if a.out_phase { "out-of-phase" } else { "in-phase" }),
            1 if nearest.3 == usize::MAX => format!("{}  measured remanence", a.label(nearest.2)),
            _ => format!("{}  K{} remanence", a.label(nearest.2), nearest.3 + 1),
        };
        a.pane_hover_next[0] = label.clone();
        if mods.alt {
            chart::label_box(&p, rect, nearest.0, label, &th);
        }
        if resp.clicked() && nearest.3 != usize::MAX {
            let ti = nearest.2;
            let rows = a.displayed_rows();
            if mods.shift {
                let target_pos = rows.iter().position(|r| r.ti == Some(ti)).unwrap_or(0);
                let anchor_pos = a.list_anchor.unwrap_or(target_pos).min(rows.len().saturating_sub(1));
                if !(mods.ctrl || mods.command) {
                    a.picked.clear();
                }
                for r in &rows[anchor_pos.min(target_pos)..=anchor_pos.max(target_pos)] {
                    if let Some(t) = r.ti {
                        if !a.picked.contains(&t) {
                            a.picked.push(t);
                        }
                    }
                }
                a.picked.sort_unstable();
            } else if mods.ctrl || mods.command {
                if let Some(pos) = a.picked.iter().position(|&x| x == ti) {
                    a.picked.remove(pos);
                } else {
                    a.picked.push(ti);
                    a.picked.sort_unstable();
                }
                a.list_anchor = rows.iter().position(|r| r.ti == Some(ti));
            } else {
                a.picked.clear();
                a.cur = ti;
                if let Some(pos) = rows.iter().position(|r| r.ti == Some(ti)) {
                    a.list_anchor = Some(pos);
                    if !a.follow_names.is_empty() {
                        a.follow_sel = rows[pos].idx;
                        a.picked_ext = Some(rows[pos].idx);
                    }
                }
            }
        }
    }
}

fn draw_net_project(a: &Aniso, ui: &mut Ui, rect: Rect, prefs: &Prefs, pal: &Pal, zoom: &plots::NetView) -> Vec<ProjectNetHit> {
    ui.painter().rect_filled(rect, 0.0, pal.bg);
    let p = ui.painter_at(rect);
    let net_rect = rect.shrink2(Vec2::new(0.0, 14.0));
    let net = plots::net_in_rect(net_rect, prefs.proj, zoom);
    net.frame(&p, pal, if a.geo { ["N", "E", "S", "W"] } else { ["+X", "+Y", "-X", "-Y"] });
    if a.show_caption {
        plots::text_bold(&p, rect.left_top() + Vec2::new(10.0, 10.0), Align2::LEFT_TOP, if a.geo { "GEO" } else { "SPEC" }, 12.5, pal.fg);
        plots::text(&p, rect.left_top() + Vec2::new(10.0, 28.0), Align2::LEFT_TOP, format!("{}, lower hemisphere", prefs.proj.label()), 11.5, pal.weak);
    }
    let hits = draw_project_net_hits(a, &p, &net, rect, pal);
    if zoom.is_zoomed() {
        plots::text(&p, egui::pos2(rect.right() - 8.0, rect.bottom() - 6.0), Align2::RIGHT_BOTTOM, format!("zoom \u{d7}{:.1}   Esc resets", zoom.zoom), 11.0, pal.weak);
    }
    hits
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
    if a.show_caption {
        plots::text_bold(&p, rect.left_top() + Vec2::new(10.0, 10.0), Align2::LEFT_TOP, if a.geo { "GEO" } else { "SPEC" }, 12.5, pal.fg);
        plots::text(&p, rect.left_top() + Vec2::new(10.0, 28.0), Align2::LEFT_TOP, format!("{}, lower hemisphere", prefs.proj.label()), 11.5, pal.weak);
    }
    if a.project.enabled {
        return draw_project_net(a, &p, &net, rect, pal);
    }
    if a.show_legend {
        // legend
        let mut y = rect.top() + 12.0;
        for k in 0..3 {
            if a.display.hidden.iter().all(|row| row[k]) { continue; }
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
    // Draw one Jelinek mean principal plane per anisotropy type across the displayed cubes.
    let mut mean_tensors: [Vec<(M3, M3)>; 3] = Default::default();
    for &i in &list {
        let m = a.matrix(i);
        if !a.hide_ams {
            if let Some(s) = a.ams_of(i) {
                if !a.out_phase || s.has_out_phase() {
                    let tm = if a.out_phase { s.tensor_out } else { s.tensor };
                    mean_tensors[2].push((tm, m));
                }
            }
        }
        let kind = usize::from(a.src.get(i).and_then(|&idx| a.files.get(idx)).is_some_and(|path| path.to_string_lossy().to_ascii_uppercase().contains("AIRM")));
        mean_tensors[kind].push((a.tensors[i].tensor, m));
    }
    for kind in [2, 1, 0] {
        if !a.display.planes[kind].iter().any(|&on| on) {
            continue;
        }
        if let Some(mean_vecs) = mean_principal_axes(&mean_tensors[kind]) {
            for k in 0..3 {
                if a.display.planes[kind][k] {
                    display::plane(&p, &net, mean_vecs[k], K_COL[k], true);
                }
            }
        }
    }
    for &i in &list {
        let m = a.matrix(i);
        let strong = !a.all || emph(i);
        let r = (a.marker_size + if strong { 1.5 } else { -0.5 }).max(2.0);
        if !a.hide_ams {
            if let Some(s) = a.ams_of(i) {
                let (_, v) = s.axes_of(a.out_phase);
                for k in 0..3 {
                    let pole = lower(mat_vec(&m, v[k]));
                    if a.display.hidden[2][k] { continue; }
                    let (q, _) = net.pos(pole);
                    plots::marker(&p, q, r + 1.0, K_MARK[k], K_COL[k], false, pal.bg, a.picked.contains(&i));
                    hits.push((q, 4, i, k));
                }
            }
        }
        let t = &a.tensors[i];
        let kind = usize::from(a.src.get(i).and_then(|&idx| a.files.get(idx)).is_some_and(|path| path.to_string_lossy().to_ascii_uppercase().contains("AIRM")));
        for k in 0..3 {
            let pole = lower(mat_vec(&m, t.vecs[k]));
            if a.display.hidden[kind][k] { continue; }
            let (q, _) = net.pos(pole);
            plots::marker(&p, q, r, K_MARK[k], K_COL[k], true, pal.bg, a.picked.contains(&i));
            if emph(i) {
                // yellow ring: the selected sub-specimen is recognisable on the net
                p.circle_stroke(q, r + 2.5, Stroke::new(1.8, SEL_YELLOW));
            }
            hits.push((q, 1, i, k));
        }
        if let Some(k) = (0..3).find(|&k| a.all && emph(i) && !a.display.hidden[kind][k]) {
            let (q, _) = net.pos(lower(mat_vec(&m, t.vecs[k])));
            plots::text(&p, q + Vec2::new(8.0, -8.0), Align2::LEFT_BOTTOM, a.label(i), 11.0, pal.fg);
        }
    }
    if zoom.is_zoomed() {
        plots::text(&p, egui::pos2(rect.right() - 8.0, rect.bottom() - 6.0), Align2::RIGHT_BOTTOM, format!("zoom \u{d7}{:.1}   Esc resets", zoom.zoom), 11.0, pal.weak);
    }
    hits
}

const ARM_PARAMETERS: [&str; 20] = ["Mean remanence (A/m)", "P", "Pj", "T", "L", "F", "Misfit (%)", "Positions (n)", "K1 remanence (A/m)", "K2 remanence (A/m)", "K3 remanence (A/m)", "K1 / mean", "K2 / mean", "K3 / mean", "K1 declination (°)", "K1 inclination (°)", "K2 declination (°)", "K2 inclination (°)", "K3 declination (°)", "K3 inclination (°)"];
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
        if !axes.iter().all(|&index| a.display.shows_parameter(kind, index)) { continue; }
        for (core,cubes) in &project.cubes { if !a.project.selected_cores.contains(core) { continue; } for (name,cube) in cubes {
            let selected = a.project.selected_cubes.contains(&(core.clone(),name.clone()));
            if let (Some(x),Some(y)) = (arm_parameter(cube,axes[0],kind,a.geo,a.a_mode,a.out_phase),arm_parameter(cube,axes[1],kind,a.geo,a.a_mode,a.out_phase)) { points.push((core.clone(),name.clone(),x,y,selected,kind)); }
        } }
    }
    points
}
#[cfg(test)]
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
                    if a.display.hidden[kind][axis] { continue; }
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
    draw_project_net_hits(a, painter, net, rect, pal)
        .into_iter()
        .filter_map(|h| h.ti.map(|i| (h.pos, if h.kind == 2 { 4 } else { 1 }, i, h.axis)))
        .collect()
}

/// Computes Jelinek mean principal axes (K1, K2, K3, lower hemisphere) from `(tensor, rotation)` pairs.
/// Each tensor is normalized by the magnitude of its mean diagonal so K1 >= K2 >= K3 ordering is preserved.
fn mean_principal_axes(tensors: &[(M3, M3)]) -> Option<[V3; 3]> {
    let mut sum = [[0.0f64; 3]; 3];
    let mut n = 0usize;
    for (t, rot) in tensors {
        if !t.iter().flatten().all(|x| x.is_finite()) {
            continue;
        }
        let m = (t[0][0] + t[1][1] + t[2][2]) / 3.0;
        let scale = if m.is_finite() && m.abs() > 1e-30 { m.abs() } else { 1.0 };
        for i in 0..3 {
            for j in 0..3 {
                let mut acc = 0.0;
                for p in 0..3 {
                    let rp = rot[i][p];
                    for q in 0..3 {
                        acc += rp * (t[p][q] / scale) * rot[j][q];
                    }
                }
                sum[i][j] += acc;
            }
        }
        n += 1;
    }
    if n == 0 {
        return None;
    }
    let nf = n as f64;
    let mut avg = [[0.0f64; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            avg[i][j] = 0.5 * (sum[i][j] + sum[j][i]) / nf;
        }
    }
    let (_, v) = eigen_sym(&avg);
    Some([lower(v[0]), lower(v[1]), lower(v[2])])
}

fn draw_project_net_hits(a: &Aniso, painter: &egui::Painter, net: &plots::Net, rect: Rect, pal: &Pal) -> Vec<ProjectNetHit> {
    let mut hits = Vec::new();
    let Some(project) = &a.project.project else { return hits; };
    let mut missing_geo = 0usize;
    let shades = [
        [Color32::from_rgb(160, 20, 20), Color32::from_rgb(15, 105, 35), Color32::from_rgb(20, 55, 160)],
        [Color32::from_rgb(215, 45, 45), Color32::from_rgb(35, 165, 65), Color32::from_rgb(40, 105, 220)],
        [Color32::from_rgb(255, 120, 120), Color32::from_rgb(115, 235, 140), Color32::from_rgb(120, 180, 255)],
    ];
    let outlines = [Color32::WHITE, Color32::BLACK, Color32::BLACK];
    let outline_widths = [1.0, 1.5, 1.0];
    let mut markers = Vec::new();
    if a.show_legend {
        let legend = rect.right_top() + Vec2::new(-150.0, 12.0);
        for (row, kind) in [2, 1, 0].into_iter().enumerate() {
            if !a.project.show[kind] { continue; }
            let y = legend.y + row as f32 * 17.0;
            plots::text(painter, egui::pos2(legend.x, y), Align2::LEFT_CENTER, ["AARM", "AIRM", "AMS"][kind], 11.0, pal.fg);
            for k in 0..3 { if a.display.hidden[kind][k] { continue; } plots::marker_with_outline(painter, egui::pos2(legend.x + 66.0 + k as f32 * 22.0, y), 4.0, K_MARK[k], shades[kind][k], true, pal.bg, false, outlines[kind], outline_widths[kind]); }
        }
        plots::text(painter, egui::pos2(legend.x + 60.0, legend.y + 51.0), Align2::LEFT_CENTER, "K1   K2   K3", 10.0, pal.weak);
    }
    for kind in [2, 1, 0] {
        for (core, cubes) in &project.cubes {
            if !a.project.selected_cores.contains(core) || !a.project.show[kind] { continue; }
            let want_planes = a.display.planes[kind].iter().any(|&on| on);
            let mut core_tensors: Vec<(M3, M3)> = Vec::new();
            for (name, cube) in cubes {
                let selected = a.project.selected_cubes.contains(&(core.clone(), name.clone()));
                let ams_rotation = cube.ams.as_ref().and_then(|s| s.georot);
                let raw = match kind { 0 => cube.aarm.as_ref(), 1 => cube.airm.as_ref(), _ => None };
                let tensor = raw.map(|t| if a.a_mode { t.a_mode_tensor().unwrap_or_else(|| t.clone()) } else { t.clone() });
                let axes = if kind == 2 { cube.ams.as_ref().and_then(|s| if a.out_phase && !s.has_out_phase() { None } else { Some(s.axes_of(a.out_phase).1) }) } else { tensor.as_ref().map(|t| t.vecs) };
                let Some(axes) = axes else { continue; };
                let orient = match kind { 0 => cube.aarm_orient, 1 => cube.airm_orient, _ => cube.airm_orient.or(cube.aarm_orient) };
                let rotation = if a.geo {
                    let Some(rotation) = ams_rotation.or_else(|| orient.and_then(|o| o.matrix(Coord::Geo))) else { missing_geo += 1; continue; };
                    rotation
                } else { I3 };
                if want_planes {
                    let tm = if kind == 2 {
                        cube.ams.as_ref().map(|s| if a.out_phase { s.tensor_out } else { s.tensor })
                    } else {
                        tensor.as_ref().map(|t| t.tensor)
                    };
                    if let Some(m3) = tm {
                        core_tensors.push((m3, rotation));
                    }
                }
                let source_kind = if kind == 0 { crate::aniso_project::Kind::Aarm } else { crate::aniso_project::Kind::Airm };
                let tensor_index = project.links.iter().find(|l| l.core == *core && l.kind == source_kind).and_then(|l| a.files.iter().position(|f| *f == l.path)).and_then(|fi| a.tensors.iter().enumerate().find(|(i,t)| a.src.get(*i) == Some(&fi) && Aniso::canon_name(&t.name).eq_ignore_ascii_case(name)).map(|(i,_)| i));
                for k in 0..3 {
                    let pole = lower(mat_vec(&rotation, axes[k]));
                    if a.display.hidden[kind][k] { continue; }
                    let (q, _) = net.pos(pole);
                    let (dec, inc) = to_di(pole);
                    markers.push((selected || tensor_index.is_some_and(|i| a.picked.contains(&i)), kind, k, q));
                    hits.push(ProjectNetHit { pos: q, core: core.clone(), name: name.clone(), kind, axis: k, dec, inc, ti: tensor_index });
                }
            }
            if want_planes {
                if let Some(mean_vecs) = mean_principal_axes(&core_tensors) {
                    for k in 0..3 {
                        if a.display.planes[kind][k] {
                            display::plane(painter, net, mean_vecs[k], shades[kind][k], true);
                        }
                    }
                }
            }
        }
    }
    // Keep the axes above even a dense set of planes. Preserve K colours on selection.
    markers.sort_by_key(|m| m.0);
    let radii = [
        (a.marker_size - 0.5).max(2.0),
        (a.marker_size + 0.7).max(2.5),
        (a.marker_size + 1.9).max(3.0),
    ];
    for (selected, kind, k, q) in markers {
        let r = radii[kind] + if selected { 1.0 } else { 0.0 };
        if selected {
            painter.circle_stroke(q, r + 2.7, Stroke::new(1.9, if pal.dark { SEL_YELLOW } else { Color32::from_rgb(233, 142, 0) }));
        }
        plots::marker_with_outline(painter, q, r, K_MARK[k], shades[kind][k], true, pal.bg, false, outlines[kind], outline_widths[kind]);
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
        for kind in 0..3 {
            a.project.show = std::array::from_fn(|i| i == kind);
            let count = run(&a);
            for axis in 0..3 {
                a.display.hidden[kind] = std::array::from_fn(|k| k != axis);
                assert_eq!(run(&a) * 3, count);
                for k in 0..3 {
                    assert_eq!(!project_plot_points(&a, [11+k, 2]).is_empty(), axis == k);
                }
            }
            a.display.hidden[kind] = [true;3];
            a.display.planes[kind] = [true;3];
            assert_eq!(run(&a), 0);
            assert!(!project_plot_points(&a, [2,3]).is_empty());
        }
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
        a.display.hidden[2][0] = true;
        assert!(project_hover(&a, &net, point).is_none());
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

    fn run_frame(ctx: &egui::Context, a: &mut Aniso, prefs: &mut Prefs, zoom: &mut plots::NetView, time: f64, events: Vec<egui::Event>) -> Rect {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1400., 900.))),
            time: Some(time),
            focused: true,
            events,
            ..Default::default()
        };
        let mut net_rect = Rect::NOTHING;
        let mut out = ctx.run_ui(input, |ui| {
            net_rect = page(a, ui, prefs, &Pal::new(true), zoom).unwrap_or(Rect::NOTHING);
        });
        out.textures_delta.clear();
        net_rect
    }

    fn make_project_aniso(tag: &str) -> (Aniso, Prefs, String, String) {
        use crate::aniso_project::{Kind, Link, Project};
        let dir = std::env::temp_dir().join(format!("arm-aniso-ux-{tag}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        arm_core::demo::write_all(&dir).unwrap();
        let links = vec![
            Link { core: "CORE001".into(), kind: Kind::Aarm, path: dir.join("demo_AIRM.jr6") },
            Link { core: "CORE001".into(), kind: Kind::Ams, path: dir.join("demo_AMS.ams") },
        ];
        let project = Project::load(dir.join("project.json"), links, [12, 0, 12, 90]).unwrap();
        let cube_name = project.cubes["CORE001"].iter().find(|(_, c)| c.ams.is_some()).unwrap().0.clone();
        let mut a = Aniso::default();
        a.project.activate(project);
        let prefs = Prefs::default();
        a.sync_project(&prefs);
        (a, prefs, "CORE001".into(), cube_name)
    }

    #[test]
    fn project_stereonet_click_ctrl_shift_and_band_select_work_including_ams_only() {
        let (mut a, mut prefs, core, ams_cube) = make_project_aniso("stereo");
        // Keep the AMS-only cube isolated so no overlapping marker steals the click.
        {
            let cubes = a.project.project.as_mut().unwrap().cubes.get_mut(&core).unwrap();
            cubes.retain(|n, _| *n == ams_cube);
            let c = cubes.get_mut(&ams_cube).unwrap();
            c.aarm = None;
            c.airm = None;
        }
        let ctx = egui::Context::default();
        let mut zoom = plots::NetView::default();
        let mut t = 0.1;
        // Settle layout frames so pane_rects[0] matches the painted stereonet exactly.
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![]);
        t += 0.05;
        let net_rect = run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![]);
        t += 0.05;
        let body = Rect::from_min_max(egui::pos2(net_rect.min.x + 4.0, net_rect.min.y + 30.0), egui::pos2(net_rect.max.x - 4.0, net_rect.max.y - 4.0));
        let net_geo = plots::net_in_rect(body.shrink2(Vec2::new(0.0, 14.0)), prefs.proj, &zoom);
        let ams_k1 = a.project.project.as_ref().unwrap().cubes[&core][&ams_cube].ams.as_ref().unwrap().axes_of(false).1[0];
        let (k1_pos, _) = net_geo.pos(lower(ams_k1));

        // Plain left-click selects the AMS-only cube.
        a.project.selected_cubes.clear();
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerMoved(k1_pos)]);
        t += 0.05;
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerButton { pos: k1_pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }]);
        t += 0.05;
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerButton { pos: k1_pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
        t += 0.05;
        assert!(a.project.selected_cubes.contains(&(core.clone(), ams_cube.clone())), "plain click on AMS-only K1 must select cube");

        // Ctrl+left-click toggles the same cube off.
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerButton { pos: k1_pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::CTRL }]);
        t += 0.05;
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerButton { pos: k1_pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::CTRL }]);
        t += 0.05;
        assert!(!a.project.selected_cubes.contains(&(core.clone(), ams_cube.clone())), "Ctrl+click on selected cube must toggle it off");

        // Rubber-band drag across the entire net picks AMS-only cube when holding key 3 (AMS).
        let p0 = egui::pos2(body.left() + 8.0, body.top() + 8.0);
        let p1 = egui::pos2(body.right() - 8.0, body.bottom() - 8.0);
        let key3 = egui::Event::Key { key: egui::Key::Num3, physical_key: Some(egui::Key::Num3), pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerMoved(p0), key3]);
        t += 0.05;
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerButton { pos: p0, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }]);
        t += 0.05;
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerMoved(p1)]);
        t += 0.05;
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerButton { pos: p1, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
        assert!(a.project.selected_cubes.contains(&(core.clone(), ams_cube.clone())), "drag-select holding 3 must pick AMS cube");
    }

    #[test]
    fn subspecimens_drag_select_sweeps_replace_and_additive() {
        let (mut a, mut prefs, core, _) = make_project_aniso("listdrag");
        let names = a.project.visible_names_of(&core);
        assert!(names.len() >= 3);
        let ctx = egui::Context::default();
        let mut zoom = plots::NetView::default();
        let mut t = 0.1;
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![]);
        t += 0.05;
        // Click row 0..=2 with plain drag: start inside an_specs scroll area (x ~= 80, scan painted text rect for names[0] and names[2]).
        let capture_row_pos = |a: &mut Aniso, prefs: &mut Prefs, zoom: &mut plots::NetView, t: f64, want: &str| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1400., 900.))),
                time: Some(t),
                focused: true,
                ..Default::default()
            };
            let out = ctx.run_ui(input, |ui| {
                page(a, ui, prefs, &Pal::new(true), zoom);
            });
            out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(txt) if txt.pos.x < 220.0 && txt.galley.job.text.starts_with(want) => Some(txt.pos + Vec2::new(20.0, txt.galley.size().y * 0.5)),
                _ => None,
            }).expect("row text rendered")
        };
        let r0 = capture_row_pos(&mut a, &mut prefs, &mut zoom, t, &names[0]);
        t += 0.05;
        let r2 = capture_row_pos(&mut a, &mut prefs, &mut zoom, t, &names[2]);
        t += 0.05;
        a.project.selected_cubes.clear();
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerMoved(r0)]);
        t += 0.05;
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerButton { pos: r0, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }]);
        t += 0.05;
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerMoved(r2)]);
        t += 0.05;
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerButton { pos: r2, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
        assert!(a.project.selected_cubes.contains(&(core.clone(), names[0].clone())));
        assert!(a.project.selected_cubes.contains(&(core.clone(), names[1].clone())));
        assert!(a.project.selected_cubes.contains(&(core.clone(), names[2].clone())));
    }

    #[test]
    fn scatter_and_polar_band_select_replace_and_additive() {
        let (mut a, mut prefs, core, _) = make_project_aniso("scatterband");
        let names = a.project.visible_names_of(&core);
        assert!(names.len() >= 2);
        let ctx = egui::Context::default();
        let mut zoom = plots::NetView::default();
        let mut t = 0.1;
        // Enable polar on panel 1 (slot 2) so both Cartesian (panel 0) and Polar (panel 1) are tested.
        a.display.set_polar_for_test(1, true);
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![]);
        t += 0.05;
        let cart = a.pane_rects[1].expect("cartesian pane rect");
        let polar = a.pane_rects[2].expect("polar pane rect");

        // Drag across Cartesian plot (replace), starting well inside the plot area below header/controls/legend.
        a.project.selected_cubes.clear();
        let c0 = cart.min + Vec2::new(20.0, 90.0);
        let c1 = cart.max - Vec2::new(10.0, 12.0);
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerMoved(c0)]);
        t += 0.05;
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerButton { pos: c0, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }]);
        t += 0.05;
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerMoved(c1)]);
        t += 0.05;
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerButton { pos: c1, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
        t += 0.05;
        assert!(!a.project.selected_cubes.is_empty(), "Cartesian rubber-band drag must select cubes (cart={cart:?}, c0={c0:?}, c1={c1:?})");

        // Drag across Polar plot (replace).
        a.project.selected_cubes.clear();
        let p0 = polar.min + Vec2::new(20.0, 90.0);
        let p1 = polar.max - Vec2::new(10.0, 12.0);
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerMoved(p0)]);
        t += 0.05;
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerButton { pos: p0, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }]);
        t += 0.05;
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerMoved(p1)]);
        t += 0.05;
        run_frame(&ctx, &mut a, &mut prefs, &mut zoom, t, vec![egui::Event::PointerButton { pos: p1, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
        assert!(!a.project.selected_cubes.is_empty(), "Polar rubber-band drag must select cubes (polar={polar:?}, p0={p0:?}, p1={p1:?})");
    }

    #[test]
    fn axes_and_planes_menu_stays_open_across_ticks_until_escape_or_outside_click() {
        let (mut a, mut prefs, _, _) = make_project_aniso("axesmenu");
        let ctx = egui::Context::default();
        let mut zoom = plots::NetView::default();
        let mut t = 0.1;

        let find_text = |a: &mut Aniso, prefs: &mut Prefs, zoom: &mut plots::NetView, t: f64, needle: &str, events: Vec<egui::Event>| -> Option<egui::Pos2> {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1400., 900.))),
                time: Some(t),
                focused: true,
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                page(a, ui, prefs, &Pal::new(true), zoom);
            });
            out.textures_delta.clear();
            out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(txt) if txt.galley.job.text == needle => Some(txt.pos + txt.galley.size() * 0.5),
                _ => None,
            })
        };

        // Open "Axes & planes" menu.
        let btn = find_text(&mut a, &mut prefs, &mut zoom, t, "Axes & planes", vec![]).expect("Axes & planes button");
        t += 0.05;
        find_text(&mut a, &mut prefs, &mut zoom, t, "Axes & planes", vec![egui::Event::PointerMoved(btn)]);
        t += 0.05;
        find_text(&mut a, &mut prefs, &mut zoom, t, "Axes & planes", vec![egui::Event::PointerButton { pos: btn, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }]);
        t += 0.05;
        find_text(&mut a, &mut prefs, &mut zoom, t, "Axes & planes", vec![egui::Event::PointerButton { pos: btn, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
        t += 0.05;
        assert!(egui::Popup::is_any_open(&ctx), "Axes & planes popup must open");

        // Locate the first checkbox in the popup grid (right of "AARM" label) and click it.
        let aarm_pos = find_text(&mut a, &mut prefs, &mut zoom, t, "AARM", vec![]).expect("AARM row in popup");
        let _ = aarm_pos;
        // Click "Reset axes and planes" button or first checkbox inside popup via known popup rect:
        // find the "K2–K3" column header and "AARM" row inside the open popup area (below the toolbar).
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1400., 900.))),
            time: Some(t),
            focused: true,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            page(&mut a, ui, &mut prefs, &Pal::new(true), &mut zoom);
        });
        out.textures_delta.clear();
        let type_pos = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(txt) if txt.galley.job.text == "Type" => Some(txt.pos),
            _ => None,
        }).next().expect("Type header inside popup");
        let k1_x = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(txt) if txt.galley.job.text == "K1" && txt.pos.x > type_pos.x && (txt.pos.y - type_pos.y).abs() < 6.0 => Some(txt.pos.x + txt.galley.size().x * 0.5),
            _ => None,
        }).next().expect("K1 header inside popup");
        let row_y = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(txt) if txt.galley.job.text == "AARM" && (txt.pos.x - type_pos.x).abs() < 6.0 && txt.pos.y > type_pos.y + 4.0 => Some(txt.pos.y + txt.galley.size().y * 0.5),
            _ => None,
        }).next().expect("AARM label inside popup");
        let chk_pos = egui::pos2(k1_x, row_y);
        t += 0.05;
        find_text(&mut a, &mut prefs, &mut zoom, t, "Axes & planes", vec![egui::Event::PointerMoved(chk_pos)]);
        t += 0.05;
        find_text(&mut a, &mut prefs, &mut zoom, t, "Axes & planes", vec![egui::Event::PointerButton { pos: chk_pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }]);
        t += 0.05;
        find_text(&mut a, &mut prefs, &mut zoom, t, "Axes & planes", vec![egui::Event::PointerButton { pos: chk_pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
        t += 0.05;
        assert!(a.display.hidden[0][0], "clicking AARM K1 checkbox must toggle it off (chk_pos={chk_pos:?}, hidden={:?})", a.display.hidden);
        assert!(egui::Popup::is_any_open(&ctx), "Axes & planes popup must stay open after toggling a checkbox");

        // Pressing Esc closes the popup.
        find_text(&mut a, &mut prefs, &mut zoom, t, "Axes & planes", vec![egui::Event::Key { key: egui::Key::Escape, physical_key: Some(egui::Key::Escape), pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]);
        t += 0.05;
        find_text(&mut a, &mut prefs, &mut zoom, t, "Axes & planes", vec![]);
        assert!(!egui::Popup::is_any_open(&ctx), "Esc must close Axes & planes popup");

        // Reopen and verify clicking outside also closes it.
        t += 0.05;
        find_text(&mut a, &mut prefs, &mut zoom, t, "Axes & planes", vec![egui::Event::PointerMoved(btn)]);
        t += 0.05;
        find_text(&mut a, &mut prefs, &mut zoom, t, "Axes & planes", vec![egui::Event::PointerButton { pos: btn, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }]);
        t += 0.05;
        find_text(&mut a, &mut prefs, &mut zoom, t, "Axes & planes", vec![egui::Event::PointerButton { pos: btn, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
        t += 0.05;
        assert!(egui::Popup::is_any_open(&ctx), "Axes & planes popup must reopen");
        let outside = egui::pos2(1300.0, 800.0);
        find_text(&mut a, &mut prefs, &mut zoom, t, "Axes & planes", vec![egui::Event::PointerMoved(outside)]);
        t += 0.05;
        find_text(&mut a, &mut prefs, &mut zoom, t, "Axes & planes", vec![egui::Event::PointerButton { pos: outside, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }]);
        t += 0.05;
        find_text(&mut a, &mut prefs, &mut zoom, t, "Axes & planes", vec![egui::Event::PointerButton { pos: outside, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
        t += 0.05;
        find_text(&mut a, &mut prefs, &mut zoom, t, "Axes & planes", vec![]);
        assert!(!egui::Popup::is_any_open(&ctx), "clicking outside must close Axes & planes popup");
    }

    #[test]
    fn aniso_escape_order_and_shortcuts_in_app() {
        let ctx = egui::Context::default();
        ctx.begin_pass(egui::RawInput::default());
        let mut app = crate::app::App::new_embedded(&ctx, vec![]);
        let (mut a, _, _, _) = make_project_aniso("esc");
        a.show_detail_overlay = true;
        a.maximized_pane = Some(1);
        a.display.zoom_for_test(0);
        app.aniso = a;
        app.mode = crate::app::Mode::Aniso;
        app.aniso_zoom.zoom = 2.0;

        let step = |app: &mut crate::app::App, t: f64, key: egui::Key, mods: egui::Modifiers| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1400., 900.))),
                time: Some(t),
                focused: true,
                events: vec![egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: mods }],
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                app.apply_tab_style(ui.ctx());
                egui::CentralPanel::default().show(ui, |ui| app.ui_tab(ui));
            });
            out.textures_delta.clear();
        };

        // 1st Esc closes overlays & maximized pane, keeping selection and zooms.
        step(&mut app, 0.1, egui::Key::Escape, egui::Modifiers::NONE);
        assert!(!app.aniso.show_detail_overlay);
        assert!(app.aniso.maximized_pane.is_none());
        assert!(app.aniso.has_selection());
        assert!(app.aniso.is_any_zoomed(&app.aniso_zoom));

        // 2nd Esc clears selection, keeping zooms.
        step(&mut app, 0.2, egui::Key::Escape, egui::Modifiers::NONE);
        assert!(!app.aniso.has_selection());
        assert!(app.aniso.is_any_zoomed(&app.aniso_zoom));

        // 3rd Esc resets both stereonet and scatter zooms.
        step(&mut app, 0.3, egui::Key::Escape, egui::Modifiers::NONE);
        assert!(!app.aniso.is_any_zoomed(&app.aniso_zoom));

        // Ctrl+A selects all, Shift+Insert inverts, Ctrl+Shift+F12 clears.
        step(&mut app, 0.4, egui::Key::A, egui::Modifiers::CTRL);
        assert!(!app.aniso.project.selected_cubes.is_empty());
        step(&mut app, 0.5, egui::Key::Insert, egui::Modifiers::SHIFT);
        assert!(app.aniso.project.selected_cubes.is_empty());
        step(&mut app, 0.6, egui::Key::A, egui::Modifiers::CTRL);
        step(&mut app, 0.7, egui::Key::F12, egui::Modifiers::CTRL | egui::Modifiers::SHIFT);
        assert!(app.aniso.project.selected_cubes.is_empty());

        // F1/F2 toggle overlays; Ctrl+B toggles sidebar; Ctrl+Shift+Space maximizes pane.
        step(&mut app, 0.8, egui::Key::F1, egui::Modifiers::NONE);
        assert!(app.aniso.show_detail_overlay);
        step(&mut app, 0.9, egui::Key::F2, egui::Modifiers::NONE);
        assert!(app.aniso.show_table_overlay);
        let before_open = app.prefs.browser_open;
        step(&mut app, 1.0, egui::Key::B, egui::Modifiers::CTRL);
        assert_eq!(app.prefs.browser_open, !before_open);
        step(&mut app, 1.1, egui::Key::Space, egui::Modifiers::CTRL | egui::Modifiers::SHIFT);
        assert!(app.aniso.maximized_pane.is_some());
    }

    #[test]
    fn mean_principal_axes_recovers_orthogonal_mean_and_preserves_sign() {
        let diag = [[3.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 1.0]];
        let v = mean_principal_axes(&[(diag, I3), (diag, I3)]).expect("mean axes");
        assert!(dot(v[0], [1.0, 0.0, 0.0]).abs() > 0.999);
        assert!(dot(v[1], [0.0, 1.0, 0.0]).abs() > 0.999);
        assert!(dot(v[2], [0.0, 0.0, 1.0]).abs() > 0.999);
        assert!(dot(v[0], v[1]).abs() < 1e-9 && dot(v[1], v[2]).abs() < 1e-9 && dot(v[0], v[2]).abs() < 1e-9);

        // Negative (diamagnetic) mean tensor preserves K1 >= K2 >= K3 ordering.
        let neg = [[-1.0, 0.0, 0.0], [0.0, -2.0, 0.0], [0.0, 0.0, -3.0]];
        let vn = mean_principal_axes(&[(neg, I3)]).expect("negative mean axes");
        assert!(dot(vn[0], [1.0, 0.0, 0.0]).abs() > 0.999, "K1 must remain largest eigenvalue (-1)");
        assert!(dot(vn[2], [0.0, 0.0, 1.0]).abs() > 0.999, "K3 must remain smallest eigenvalue (-3)");
    }

    #[test]
    fn project_net_draws_one_mean_plane_per_specimen_not_per_cube() {
        use crate::aniso_project::{Kind, Link, Project};
        let dir = std::env::temp_dir().join(format!(
            "arm-mean-planes-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        arm_core::demo::write_all(&dir).unwrap();
        let f1 = dir.join("c1.jr6");
        let f2 = dir.join("c2.jr6");
        std::fs::copy(dir.join("demo_AIRM.jr6"), &f1).unwrap();
        std::fs::copy(dir.join("demo_AIRM.jr6"), &f2).unwrap();
        let links = vec![
            Link { core: "CORE1".into(), kind: Kind::Aarm, path: f1 },
            Link { core: "CORE2".into(), kind: Kind::Aarm, path: f2 },
        ];
        let project = Project::load(dir.join("project.json"), links, [12, 0, 12, 90]).unwrap();
        assert!(project.cubes["CORE1"].len() >= 2, "demo AIRM should have multiple cubes per core");
        let mut a = Aniso::default();
        a.project.activate(project);
        a.geo = false;
        a.project.show = [true, false, false];
        a.display.hidden[0] = [true; 3];
        a.display.planes[0][2] = true; // K1-K2 plane

        let count_planes = |aniso: &Aniso| -> usize {
            let ctx = egui::Context::default();
            let rect = Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(600.0));
            let net = plots::net_in_rect(rect, Prefs::default().proj, &plots::NetView::default());
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ui| {
                let _ = draw_project_net_hits(aniso, ui.painter(), &net, rect, &Pal::new(true));
            });
            out.textures_delta.clear();
            let mut n = 0usize;
            for cs in &out.shapes {
                if let egui::Shape::Path(p) = &cs.shape {
                    if p.points.len() >= 100 {
                        n += 1;
                    }
                }
            }
            n
        };

        a.project.selected_cores = ["CORE1".to_string()].into_iter().collect();
        assert_eq!(count_planes(&a), 1, "1 selected core must draw exactly 1 mean K1-K2 plane");

        a.project.selected_cores = ["CORE1".to_string(), "CORE2".to_string()].into_iter().collect();
        assert_eq!(count_planes(&a), 2, "2 selected cores must draw exactly 2 mean K1-K2 planes");
    }

    #[test]
    fn aniso_toolbar_and_collapsible_subspecimens_strip() {
        let mut a = Aniso::default();
        let mut prefs = Prefs::default();
        let mut zoom = plots::NetView::default();
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1280.0, 800.0));
        for dark in [true, false] {
            crate::app::apply_style(&ctx, dark);
            let pal = Pal::new(dark);
            a.specs_open = true;
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ui| {
                let _ = page(&mut a, ui, &mut prefs, &pal, &mut zoom);
            });
            out.textures_delta.clear();
            let texts: Vec<String> = out.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
                _ => None,
            }).collect();
            assert!(texts.iter().any(|t| t == "Tables"), "toolbar must render Tables");
            assert!(texts.iter().any(|t| t.starts_with("Subspecimens (n=")), "sidebar header must render");

            a.specs_open = false;
            let mut out2 = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ui| {
                let _ = page(&mut a, ui, &mut prefs, &pal, &mut zoom);
            });
            out2.textures_delta.clear();
            let texts2: Vec<String> = out2.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
                _ => None,
            }).collect();
            assert!(texts2.iter().any(|t| t.contains('»')), "collapsed strip must render expand button");
            assert!(!texts2.iter().any(|t| t.starts_with("Subspecimens (n=")), "collapsed strip must hide full sidebar");
        }
    }
}
