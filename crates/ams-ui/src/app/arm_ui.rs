//! Native multi-specimen AIRM stereonet inside the split ARM view.

use super::{App, SlotData};
use crate::doc::Doc;
use crate::fdialog;
use crate::plots::{self, NetView, PlotOut, Pt, StereoOpts, Theme};
use ams_core::airm::{self, LoadedAirm};
use ams_core::coords::{CoordSys, Orientation};
use ams_core::density::project;
use ams_core::params::N_PARAMS;
use ams_core::tensor::Mat3;
use egui::{Align, Layout, Pos2, Rect, RichText, Stroke, Ui, UiBuilder, Vec2};
use std::path::PathBuf;

pub(super) struct ArmState {
    pub(super) doc_key: Option<PathBuf>,
    pub(super) manual_files: Vec<PathBuf>,
    pub(super) loaded: LoadedAirm,
    pub(super) doc_map: Vec<Option<usize>>,
    pub(super) arm_only_picked: Vec<usize>,
    pub(super) keep_arm_only: bool,
    pub(super) prev_doc_sel: Vec<bool>,
    pub(super) st_view: NetView,
    pub(super) err: Option<String>,
}

impl Default for ArmState {
    fn default() -> Self {
        Self {
            doc_key: None,
            manual_files: Vec::new(),
            loaded: LoadedAirm::default(),
            doc_map: Vec::new(),
            arm_only_picked: Vec::new(),
            keep_arm_only: false,
            prev_doc_sel: Vec::new(),
            st_view: NetView::default(),
            err: None,
        }
    }
}

impl ArmState {
    pub(super) fn n_tensors(&self) -> usize {
        self.loaded.tensors.len()
    }

    pub(super) fn clear_loaded(&mut self) {
        self.doc_key = None;
        self.manual_files.clear();
        self.loaded = LoadedAirm::default();
        self.doc_map.clear();
        self.arm_only_picked.clear();
        self.keep_arm_only = false;
        self.prev_doc_sel.clear();
        self.err = None;
    }

    pub(super) fn sync_for_doc(&mut self, doc: Option<&Doc>) {
        let cur_key = doc.map(|d| d.path.clone());
        if cur_key != self.doc_key {
            self.doc_key = cur_key;
            self.manual_files.clear();
            self.arm_only_picked.clear();
            self.keep_arm_only = false;
            self.err = None;
            self.loaded = match doc {
                Some(d) if !d.synthetic => {
                    let candidates = airm::discover_jr6_files(&d.path);
                    match airm::load_airm_from_files(&candidates) {
                        Ok(l) => l,
                        Err(e) => {
                            self.err = Some(e);
                            LoadedAirm::default()
                        }
                    }
                }
                _ => LoadedAirm::default(),
            };
            self.rebuild_doc_map(doc);
            self.prev_doc_sel = doc.map(|d| d.selected.clone()).unwrap_or_default();
            return;
        }
        if let Some(d) = doc {
            if d.specs.len() != self.prev_doc_sel.len() {
                self.rebuild_doc_map(Some(d));
                self.prev_doc_sel = d.selected.clone();
                self.arm_only_picked.clear();
                self.keep_arm_only = false;
            } else if d.selected != self.prev_doc_sel {
                if !self.keep_arm_only {
                    self.arm_only_picked.clear();
                }
                self.keep_arm_only = false;
                self.prev_doc_sel = d.selected.clone();
            } else {
                self.keep_arm_only = false;
            }
        } else {
            self.prev_doc_sel.clear();
        }
    }

    pub(super) fn open_manual(&mut self, paths: Vec<PathBuf>, doc: Option<&Doc>) {
        if paths.is_empty() {
            return;
        }
        self.manual_files = paths.clone();
        self.arm_only_picked.clear();
        self.keep_arm_only = false;
        match airm::load_airm_from_files(&paths) {
            Ok(l) => {
                self.loaded = l;
                self.err = None;
            }
            Err(e) => {
                self.loaded = LoadedAirm::default();
                self.err = Some(e);
            }
        }
        self.rebuild_doc_map(doc);
    }

    pub(super) fn rebuild_doc_map(&mut self, doc: Option<&Doc>) {
        self.doc_map = if let Some(d) = doc {
            self.loaded
                .tensors
                .iter()
                .map(|t| airm::match_spec_index(&t.name, &d.specs))
                .collect()
        } else {
            vec![None; self.loaded.tensors.len()]
        };
    }

    pub(super) fn is_selected(&self, ai: usize, doc: Option<&Doc>) -> bool {
        if let (Some(Some(di)), Some(d)) = (self.doc_map.get(ai), doc) {
            if d.selected.get(*di).copied().unwrap_or(false) {
                return true;
            }
        }
        self.arm_only_picked.contains(&ai)
    }

    pub(super) fn selected_indices(&self, doc: Option<&Doc>) -> Vec<usize> {
        (0..self.loaded.tensors.len())
            .filter(|&ai| self.is_selected(ai, doc))
            .collect()
    }

    pub(super) fn spec_rot_end(&self, ai: usize, doc: Option<&Doc>, cs: CoordSys, orient: &Orientation) -> Mat3 {
        if let (Some(Some(di)), Some(d)) = (self.doc_map.get(ai), doc) {
            if let Some(sp) = d.specs.get(*di) {
                match (cs, &sp.georot, &sp.orient) {
                    (CoordSys::Geographic, Some(g), _) => return g.matrix(),
                    (CoordSys::Geographic, None, Some(ro)) => return ams_core::orient::geo_rotation(ro),
                    _ => {}
                }
            }
        }
        if let Some(ro) = self.loaded.row_orient.get(ai) {
            airm::jr6_rotation(ro, cs, orient)
        } else {
            orient.rotation(cs)
        }
    }

    pub(super) fn build_pts(&self, doc: Option<&Doc>, cs: CoordSys, orient: &Orientation) -> Vec<Pt> {
        self.loaded
            .tensors
            .iter()
            .enumerate()
            .map(|(ai, t)| {
                let rot = self.spec_rot_end(ai, doc, cs, orient);
                let di = airm::tensor_di(t, &rot);
                Pt {
                    idx: ai,
                    name: self.loaded.labels.get(ai).cloned().unwrap_or_else(|| t.name.clone()),
                    di,
                    vals: [f64::NAN; N_PARAMS],
                    sds: [0.0; 3],
                    selected: self.is_selected(ai, doc),
                    color: None,
                }
            })
            .collect()
    }

    /// Translate ARM-net selection events (`idx` = AIRM tensor index) into `Doc` specimen indices,
    /// keeping any unmatched AIRM-only specimens highlighted locally.
    pub(super) fn resolve_plot_out(&mut self, raw: PlotOut, doc: Option<&Doc>) -> PlotOut {
        let mut out = PlotOut {
            hover: raw.hover,
            ..Default::default()
        };

        if let Some(ai) = raw.click {
            match self.doc_map.get(ai).copied().flatten() {
                Some(di) => {
                    self.arm_only_picked.clear();
                    self.keep_arm_only = false;
                    out.click = Some(di);
                }
                None => {
                    let no_doc_sel = doc.map_or(true, |d| d.n_selected() == 0);
                    let only = no_doc_sel && self.arm_only_picked.as_slice() == [ai];
                    self.arm_only_picked.clear();
                    if !only {
                        self.arm_only_picked.push(ai);
                    }
                    self.keep_arm_only = true;
                    // Empty band clears Doc.selected so clicking an AIRM-only specimen unselects AMS cubes.
                    out.band = Some(Vec::new());
                }
            }
            return out;
        }

        if let Some(ais) = raw.toggle {
            let mut doc_indices = Vec::new();
            let mut any_arm_only = false;
            for ai in ais {
                match self.doc_map.get(ai).copied().flatten() {
                    Some(di) => {
                        if !doc_indices.contains(&di) {
                            doc_indices.push(di);
                        }
                    }
                    None => {
                        any_arm_only = true;
                        if let Some(pos) = self.arm_only_picked.iter().position(|&x| x == ai) {
                            self.arm_only_picked.remove(pos);
                        } else {
                            self.arm_only_picked.push(ai);
                        }
                    }
                }
            }
            if any_arm_only {
                self.keep_arm_only = true;
            }
            if !doc_indices.is_empty() {
                out.toggle = Some(doc_indices);
            }
            return out;
        }

        if let Some(ais) = raw.band {
            let mut doc_indices = Vec::new();
            let mut arm_only = Vec::new();
            for ai in ais {
                match self.doc_map.get(ai).copied().flatten() {
                    Some(di) => {
                        if !doc_indices.contains(&di) {
                            doc_indices.push(di);
                        }
                    }
                    None => {
                        if !arm_only.contains(&ai) {
                            arm_only.push(ai);
                        }
                    }
                }
            }
            self.arm_only_picked = arm_only;
            self.keep_arm_only = true;
            out.band = Some(doc_indices);
        }

        out
    }
}

impl App {
    /// Right half of the split stereonet card when `ARM view` is active: renders all loaded AIRM tensors
    /// interactively and syncs selection both ways with `Doc`.
    pub(super) fn paint_arm_half(&mut self, ui: &mut Ui, rect: Rect, d: &SlotData, th: &Theme) -> PlotOut {
        self.arm.sync_for_doc(self.doc.as_ref());

        let head_rect = Rect::from_min_max(
            rect.min + Vec2::new(6.0, 2.0),
            Pos2::new(rect.max.x - 6.0, rect.min.y + 22.0),
        );
        let sel_indices = self.arm.selected_indices(self.doc.as_ref());
        let n_airm = self.arm.n_tensors();
        let header_text = if n_airm == 0 {
            "AIRM (n=0)".to_string()
        } else if sel_indices.len() == 1 {
            let ai = sel_indices[0];
            let t = &self.arm.loaded.tensors[ai];
            let name = self.arm.loaded.labels.get(ai).map(String::as_str).unwrap_or(&t.name);
            format!(
                "AIRM (n={n_airm}) — {name} · Pj {:.3} · T {:.2} · misfit {:.1}%",
                t.pj(),
                t.t(),
                t.misfit * 100.0
            )
        } else if sel_indices.len() > 1 {
            format!("AIRM (n={n_airm}) — selected (n={})", sel_indices.len())
        } else {
            format!("AIRM (n={n_airm})")
        };

        let mut open_clicked = false;
        let mut hui = ui.new_child(
            UiBuilder::new()
                .max_rect(head_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        hui.add(egui::Label::new(RichText::new(header_text).size(11.5).weak()).truncate());
        hui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(egui::Button::new("Open AIRM…").small())
                .on_hover_text("Choose one or more .jr6 / .jra AIRM files to display alongside AMS")
                .clicked()
            {
                open_clicked = true;
            }
        });

        let body = Rect::from_min_max(Pos2::new(rect.min.x, head_rect.max.y + 2.0), rect.max).shrink(4.0);
        if open_clicked {
            if let Some(files) = fdialog::FileDialog::new()
                .set_title("Open AIRM / JR6 file")
                .add_filter("JR6 remanence", &["jr6", "jra", "JR6", "JRA"])
                .pick_files()
            {
                self.arm.open_manual(files, self.doc.as_ref());
            }
        }

        if n_airm == 0 {
            let mut child = ui.new_child(UiBuilder::new().max_rect(body.shrink(6.0)));
            let msg = if let Some(err) = &self.arm.err {
                err.as_str()
            } else if self.doc.is_none() {
                "Open an AMS file or click Open AIRM… to view AIRM specimens."
            } else {
                "No companion AIRM (.jr6/.jra) file was found near this AMS file. Click Open AIRM… to load one."
            };
            child.add(egui::Label::new(RichText::new(msg).size(12.0).weak()).wrap());
            return PlotOut::default();
        }

        let pts = self.arm.build_pts(self.doc.as_ref(), self.coord, &self.orient);
        let opts = StereoOpts {
            show: self.show_k,
            size: self.marker,
            data: self.st_data,
            caption: self.st_caption,
            legend: self.st_legend,
            connect: false,
            foliation: false,
            planes: Vec::new(),
            k1_class: None,
            swir5: None,
        };
        let cs_label = match self.coord {
            CoordSys::Specimen => "SPEC · AIRM",
            CoordSys::Geographic => "GEO · AIRM",
            CoordSys::Paleo => "PALEO · AIRM",
            CoordSys::Tectonic => "TECT · AIRM",
        };
        let raw_out = ui
            .push_id("arm_stereo", |ui| {
                plots::stereonet(ui, body, &pts, &opts, th, cs_label, &mut self.arm.st_view)
            })
            .inner;

        // When exactly 1 AIRM specimen is selected, overlay its U1..U18 remanence directions as subtle dots.
        if sel_indices.len() == 1 {
            let ai = sel_indices[0];
            let rot = self.arm.spec_rot_end(ai, self.doc.as_ref(), self.coord, &self.orient);
            let m_di = ams_core::airm::meas_di(&self.arm.loaded.tensors[ai], &rot);
            let (c, r) = plots::net_geometry(body, &self.arm.st_view);
            let pa = ui.painter_at(body);
            let dot_fill = th.ink().gamma_multiply(0.45);
            let dot_stroke = Stroke::new(0.7, th.edge());
            for (dec, inc) in m_di {
                let (x, y) = project(dec, inc);
                let pos = Pos2::new(c.x + x as f32 * r, c.y - y as f32 * r);
                pa.circle_filled(pos, 2.5, dot_fill);
                pa.circle_stroke(pos, 2.5, dot_stroke);
            }
        }

        let _ = d;
        self.arm.resolve_plot_out(raw_out, self.doc.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ams_core::airm::{position_dir, tensors_from_rows, Jr6Orient, Jr6Row};
    use ams_core::ams::{Phase, Specimen};

    fn test_doc() -> Doc {
        let ph = Phase {
            km: 1e-4,
            sd: [0.0; 3],
            tensor: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            ftest: [0.0; 3],
            conf: [0.0; 3],
        };
        let specs = ["B20", "B28", "C10"]
            .into_iter()
            .map(|name| Specimen {
                name: name.to_string(),
                field_am: 300.0,
                freq_hz: 976.0,
                instrument: "KLY5".to_string(),
                volume_cm3: 10.0,
                orient: None,
                georot: None,
                inphase: ph.clone(),
                outphase: ph.clone(),
            })
            .collect();
        Doc {
            path: PathBuf::from("/tmp/test_012.ams"),
            raw: vec![0; 640 * 3],
            specs,
            active: vec![true; 3],
            selected: vec![false; 3],
            modified: false,
            synthetic: true,
            note: None,
        }
    }

    fn make_state(names: &[&str], doc: &Doc) -> ArmState {
        let k_true = [[2.5, 0.0, 0.0], [0.0, 1.5, 0.0], [0.0, 0.0, 1.0]];
        let mut rows = Vec::new();
        for &name in names {
            for pos in 1..=6u32 {
                let h = position_dir(pos).unwrap();
                rows.push(Jr6Row {
                    name: name.to_string(),
                    step: format!("U{pos}"),
                    vector: ams_core::tensor::mat_vec(&k_true, h),
                    az: 0.0,
                    dip: 0.0,
                    bed: (0.0, 0.0),
                    fold: (0.0, 0.0),
                    params: None,
                    prec: 0.0,
                });
            }
        }
        let tensors = tensors_from_rows(&rows);
        let n = tensors.len();
        let labels = tensors.iter().map(|t| t.name.clone()).collect();
        let mut st = ArmState {
            doc_key: Some(doc.path.clone()),
            loaded: LoadedAirm {
                files: vec![PathBuf::from("/tmp/test_012.jr6")],
                tensors,
                src: vec![0; n],
                labels,
                row_orient: vec![
                    Jr6Orient { az: 0.0, dip: 0.0, bed: (0.0, 0.0), fold: (0.0, 0.0), params: None };
                    n
                ],
            },
            prev_doc_sel: doc.selected.clone(),
            ..Default::default()
        };
        st.rebuild_doc_map(Some(doc));
        st
    }

    #[test]
    fn two_way_selection_syncs_matched_and_arm_only_specimens() {
        let mut doc = test_doc();
        // B20 -> doc[0], AIRM_ONLY -> None, 012_C10 -> doc[2]
        let mut st = make_state(&["B20", "AIRM_ONLY", "012_C10"], &doc);

        // 1) AMS -> ARM: selecting doc[2] highlights AIRM index 2
        doc.selected[2] = true;
        st.sync_for_doc(Some(&doc));
        assert!(st.is_selected(2, Some(&doc)));
        assert!(!st.is_selected(0, Some(&doc)));

        // 2) ARM -> AMS band: banding AIRM[0] (matched) and AIRM[1] (unmatched)
        let res = st.resolve_plot_out(
            PlotOut { band: Some(vec![0, 1]), ..Default::default() },
            Some(&doc),
        );
        assert_eq!(res.band, Some(vec![0]));
        doc.selected = vec![true, false, false];
        // Next frame sync keeps arm_only_picked[1] across the internal doc.selected change
        st.sync_for_doc(Some(&doc));
        assert!(st.is_selected(0, Some(&doc)));
        assert!(st.is_selected(1, Some(&doc)));

        // 3) External AMS selection change clears arm_only_picked
        doc.selected = vec![false, true, false];
        st.sync_for_doc(Some(&doc));
        assert!(!st.is_selected(1, Some(&doc)));
    }

    #[test]
    fn arm_click_on_unmatched_clears_doc_and_toggles_second_click() {
        let mut doc = test_doc();
        doc.selected[0] = true;
        let mut st = make_state(&["B20", "AIRM_ONLY"], &doc);
        st.sync_for_doc(Some(&doc));

        let res1 = st.resolve_plot_out(PlotOut { click: Some(1), ..Default::default() }, Some(&doc));
        assert_eq!(res1.band, Some(Vec::new()));
        doc.selected = vec![false, false, false];
        st.sync_for_doc(Some(&doc));
        assert!(st.is_selected(1, Some(&doc)));

        // Second click on same AIRM-only specimen clears it
        let _ = st.resolve_plot_out(PlotOut { click: Some(1), ..Default::default() }, Some(&doc));
        assert!(!st.is_selected(1, Some(&doc)));
    }
}
