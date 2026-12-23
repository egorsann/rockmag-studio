//! Multi-fabric (AARM / AIRM / AMS) overlays, comparison windows, and synced sub-specimen list
//! rendered natively inside the AMS major tab's 4-pane engine and deferred pop-out viewports.

use super::aniso_project::{kind_pill_colors, pill, Cube, Kind};
use super::pane_cfg::PaneCfg;
use super::{info_icon, App};
use crate::fdialog;
use crate::plots::{self, PlotOut, Pt, StereoOpts, Theme};
use ams_core::airm::{self, Jr6Orient, RemTensor};
use ams_core::ams::{Axes, Specimen};
use ams_core::coords::{CoordSys, Orientation};
use ams_core::density::project;
use ams_core::orient::geo_rotation;
use ams_core::params::{param_values_vol, N_PARAMS, PARAM_LABELS, REF_VOLUME};
use ams_core::tensor::{dot, norm, rotate_tensor, Mat3, Vec3};
use egui::{Align, Align2, Color32, FontId, Key, Layout, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, Vec2};
use std::collections::BTreeSet;

pub(super) const TYPE_NAMES: [&str; 3] = ["AARM", "AIRM", "AMS"];
const PLANE_NAMES: [&str; 3] = ["K2–K3", "K1–K3", "K1–K2"];
const SEL_YELLOW_DARK: Color32 = Color32::from_rgb(255, 235, 40);
const SEL_YELLOW_LIGHT: Color32 = Color32::from_rgb(233, 142, 0);

/// Exact 3-shade RGB + outline scheme ported from ARM Anisotropy (`arm-ui/src/aniso_ui.rs:1619-1625`):
/// - index 0 (AARM): darkest red/green/blue + white outline
/// - index 1 (AIRM): darker red/green/blue + thicker black outline
/// - index 2 (AMS): brightest red/green/blue + black outline
pub(super) const STEREO_SHADES: [[Color32; 3]; 3] = [
    [Color32::from_rgb(160, 20, 20), Color32::from_rgb(15, 105, 35), Color32::from_rgb(20, 55, 160)],
    [Color32::from_rgb(215, 45, 45), Color32::from_rgb(35, 165, 65), Color32::from_rgb(40, 105, 220)],
    [Color32::from_rgb(255, 120, 120), Color32::from_rgb(115, 235, 140), Color32::from_rgb(120, 180, 255)],
];
const STEREO_OUTLINES: [Color32; 3] = [Color32::WHITE, Color32::BLACK, Color32::BLACK];
const STEREO_OUTLINE_WIDTHS: [f32; 3] = [1.1, 1.8, 1.0];

pub(super) fn dataset_colors(dark: bool) -> [Color32; 3] {
    if dark {
        [
            Color32::from_rgb(255, 148, 97),  // AARM coral
            Color32::from_rgb(85, 199, 245),  // AIRM sky
            Color32::from_rgb(199, 153, 255), // AMS violet
        ]
    } else {
        [
            Color32::from_rgb(217, 70, 32),   // AARM burnt orange
            Color32::from_rgb(2, 132, 199),   // AIRM deep sky
            Color32::from_rgb(124, 58, 237),  // AMS violet
        ]
    }
}

fn sel_ring_color(dark: bool) -> Color32 {
    if dark { SEL_YELLOW_DARK } else { SEL_YELLOW_LIGHT }
}

fn marker_outline(_dark: bool) -> Color32 {
    Color32::from_rgb(10, 10, 12)
}

fn type_key_filter(ui: &Ui) -> Option<[bool; 3]> {
    ui.input(|i| {
        if i.modifiers.ctrl || i.modifiers.command {
            return None;
        }
        let a = i.key_down(Key::Num1);
        let b = i.key_down(Key::Num2);
        let c = i.key_down(Key::Num3);
        (a || b || c).then_some([a, b, c])
    })
}

/// Latch (union-accumulate) held `1`/`2`/`3` dataset filter keys across the active rubber-band drag
/// so multi-key combos (`1+2`, `1+3`, `2+3`) survive slightly staggered key releases before mouse-up.
fn drag_type_filter(ui: &Ui, id: egui::Id, live: Option<Rect>, done: Option<Rect>) -> Option<[bool; 3]> {
    let key = id.with("aniso_type_latch");
    let now = type_key_filter(ui);
    if live.is_some() {
        let prev = ui.memory(|mem| mem.data.get_temp::<[bool; 3]>(key));
        let merged = match (prev, now) {
            (Some(p), Some(n)) => Some([p[0] || n[0], p[1] || n[1], p[2] || n[2]]),
            (Some(p), None) => Some(p),
            (None, Some(n)) => Some(n),
            (None, None) => None,
        };
        if let Some(m) = merged {
            ui.memory_mut(|mem| mem.data.insert_temp(key, m));
        }
        return merged;
    }
    if done.is_some() {
        let latched = ui.memory(|mem| mem.data.get_temp::<[bool; 3]>(key));
        ui.memory_mut(|mem| mem.data.remove::<[bool; 3]>(key));
        return match (latched, now) {
            (Some(p), Some(n)) => Some([p[0] || n[0], p[1] || n[1], p[2] || n[2]]),
            (Some(p), None) => Some(p),
            (None, Some(n)) => Some(n),
            (None, None) => None,
        };
    }
    ui.memory_mut(|mem| mem.data.remove::<[bool; 3]>(key));
    now
}

fn paint_filter_badge(ui: &Ui, bounds: Rect, band: Rect, mask: [bool; 3], dark: bool) {
    let mut parts = Vec::new();
    for (i, on) in mask.iter().enumerate() {
        if *on {
            parts.push(TYPE_NAMES[i]);
        }
    }
    if parts.is_empty() {
        return;
    }
    let label = format!("{} only", parts.join(" + "));
    let pa = ui.painter_at(bounds);
    let fg = if dark { Color32::WHITE } else { Color32::BLACK };
    let bg = if dark {
        Color32::from_rgba_unmultiplied(24, 30, 40, 230)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 235)
    };
    let g = pa.layout_no_wrap(label, FontId::proportional(11.0), fg);
    let size = g.size() + Vec2::new(10.0, 4.0);
    let pos = Pos2::new(
        band.min.x.clamp(bounds.min.x + 2.0, (bounds.max.x - size.x - 2.0).max(bounds.min.x + 2.0)),
        (band.min.y - size.y - 3.0).max(bounds.min.y + 2.0),
    );
    let r = Rect::from_min_size(pos, size);
    pa.rect_filled(r, 4.0, bg);
    pa.rect_stroke(r, 4.0, Stroke::new(1.0, sel_ring_color(dark)), egui::StrokeKind::Inside);
    pa.galley(r.min + Vec2::new(5.0, 2.0), g, fg);
}

fn norm_name(s: &str) -> String {
    s.trim()
        .trim_matches(|c: char| !c.is_ascii_alphanumeric())
        .to_ascii_uppercase()
}

fn canonical_for_core(core: &str, name: &str) -> String {
    let n = norm_name(name);
    match n.split_once('_') {
        Some((p, r)) if (!p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())) || p == core => {
            r.to_string()
        }
        _ => n,
    }
}

fn rot_for_ams(sp: &Specimen, cs: CoordSys, fallback: &Orientation) -> Mat3 {
    match (cs, &sp.georot, &sp.orient) {
        (CoordSys::Geographic, Some(g), _) => g.matrix(),
        (CoordSys::Geographic, None, Some(ro)) => geo_rotation(ro),
        _ => fallback.rotation(cs),
    }
}

fn jr6_has_local_orient(o: &Jr6Orient) -> bool {
    o.az.abs() > 1e-9 || o.dip.abs() > 1e-9 || o.bed.0.abs() > 1e-9 || o.bed.1.abs() > 1e-9
}

fn rot_for_rem(
    o: Option<&Jr6Orient>,
    ams_sp: Option<&Specimen>,
    shared_core_geo: Option<ams_core::georot::GeoRot>,
    cs: CoordSys,
    fallback: &Orientation,
) -> Mat3 {
    match cs {
        CoordSys::Specimen => fallback.rotation(cs),
        CoordSys::Geographic => {
            if let Some(sp) = ams_sp {
                match (&sp.georot, &sp.orient) {
                    (Some(g), _) => return g.matrix(),
                    (None, Some(ro)) => return geo_rotation(ro),
                    _ => {}
                }
            }
            if let Some(jo) = o.filter(|jo| jr6_has_local_orient(jo)) {
                return airm::jr6_rotation(jo, cs, fallback);
            }
            if let Some(g) = shared_core_geo {
                return g.matrix();
            }
            fallback.rotation(cs)
        }
        CoordSys::Paleo | CoordSys::Tectonic => {
            if let Some(jo) = o {
                airm::jr6_rotation(jo, cs, fallback)
            } else {
                fallback.rotation(cs)
            }
        }
    }
}

fn cube_ams_tensor_end(sp: &Specimen, rot: &Mat3, out_phase: bool) -> (Mat3, Axes, f64) {
    let ph = if out_phase { &sp.outphase } else { &sp.inphase };
    let t = rotate_tensor(&ph.tensor, rot);
    let ax = Axes::from_tensor(&t);
    (t, ax, ph.km)
}

fn cube_rem_tensor_end(t: &RemTensor, rot: &Mat3) -> Mat3 {
    let end = airm::ned_tensor_to_end(&t.tensor);
    rotate_tensor(&end, rot)
}

fn jelinek_normalize_tensor(t: &Mat3) -> Option<Mat3> {
    let denom = ((t[0][0] + t[1][1] + t[2][2]) / 3.0).abs();
    if !denom.is_finite() || denom <= 1e-30 {
        return None;
    }
    let inv = 1.0 / denom;
    Some([
        [t[0][0] * inv, t[0][1] * inv, t[0][2] * inv],
        [t[1][0] * inv, t[1][1] * inv, t[1][2] * inv],
        [t[2][0] * inv, t[2][1] * inv, t[2][2] * inv],
    ])
}

fn axis_angle_deg(a: (f64, f64), b: (f64, f64)) -> f64 {
    let va = ams_core::tensor::from_dec_inc(a.0, a.1);
    let vb = ams_core::tensor::from_dec_inc(b.0, b.1);
    dot(va, vb).abs().clamp(0.0, 1.0).acos().to_degrees()
}

fn draw_shape(
    pa: &egui::Painter,
    at: Pos2,
    shape: u8,
    size: f32,
    fill: Color32,
    outline: Color32,
    stroke_w: f32,
    selected: bool,
    dark: bool,
) {
    let r = if selected { size + 1.0 } else { size };
    let st = Stroke::new(stroke_w, outline);
    match shape {
        0 => {
            // Square (K1 / AARM)
            let rect = Rect::from_center_size(at, Vec2::splat(r * 1.8));
            if fill != Color32::TRANSPARENT {
                pa.rect_filled(rect, 0.0, fill);
            }
            pa.rect_stroke(rect, 0.0, st, egui::StrokeKind::Middle);
        }
        1 => {
            // Triangle (K2 / AIRM)
            let pts = vec![
                Pos2::new(at.x, at.y - r * 1.25),
                Pos2::new(at.x + r * 1.15, at.y + r * 0.9),
                Pos2::new(at.x - r * 1.15, at.y + r * 0.9),
            ];
            pa.add(Shape::convex_polygon(pts, fill, st));
        }
        _ => {
            // Circle (K3 / AMS)
            if fill != Color32::TRANSPARENT {
                pa.circle_filled(at, r, fill);
            }
            pa.circle_stroke(at, r, st);
        }
    }
    if selected {
        pa.circle_stroke(at, r + 3.2, Stroke::new(2.0, sel_ring_color(dark)));
    }
}

/// Convert a plane pole `[E, N, D]` into `(dip_dir, dip)` degrees for `plots::PlaneDraw`.
fn pole_to_dip_dir_dip(pole: Vec3) -> Option<(f64, f64)> {
    let n_len = norm(pole);
    if !n_len.is_finite() || n_len <= 1e-12 {
        return None;
    }
    let mut n = [pole[0] / n_len, pole[1] / n_len, pole[2] / n_len];
    if n[2] < 0.0 {
        n = [-n[0], -n[1], -n[2]];
    }
    let dip = n[2].clamp(0.0, 1.0).acos().to_degrees();
    let dip_dir = if dip < 1e-6 {
        0.0
    } else {
        (-n[0]).atan2(-n[1]).to_degrees().rem_euclid(360.0)
    };
    Some((dip_dir, dip))
}

#[derive(Clone)]
struct StereoHit {
    pos: Pos2,
    core: String,
    cube: String,
    kind: usize,
    axis: usize,
    dec: f64,
    inc: f64,
}

#[derive(Clone)]
struct XySample {
    core: String,
    cube: String,
    kind: usize,
    mean_val: f64,
    vals: [f64; N_PARAMS],
    selected: bool,
}

impl App {
    /// Keep `self.doc` aligned with the active core's linked `.ams` file and sync selection two-way.
    pub(super) fn sync_aniso_project_doc(&mut self, ctx: &egui::Context) {
        if !self.aniso_project.enabled {
            return;
        }
        // Keep AMS-only specimens from the open SpecSet visible with purple `S` pills.
        if let Some(set) = &self.set {
            let mains = set.mains();
            self.aniso_project.sync_ams_set(&mains);
        }
        // Lazily load any selected AMS-only core from `ams_extra`.
        let sel_cores: Vec<String> = self.aniso_project.selected_cores.iter().cloned().collect();
        for core in sel_cores {
            self.aniso_project.ensure_core_loaded(&core);
        }
        let active_core = self.aniso_project.core.clone();
        if !active_core.is_empty() {
            self.aniso_project.ensure_core_loaded(&active_core);
        }
        // Keep AMS row of `hidden` aligned with `show_k`.
        for k in 0..3 {
            self.aniso_project.hidden[2][k] = !self.show_k[k];
        }
        // 1. Open active core's AMS file if it changed.
        let ams_path_opt = self.aniso_project.active_core_ams_path();
        let mut opened_now = false;
        if let Some(ams_path) = ams_path_opt.clone() {
            let cur_path = self.doc.as_ref().map(|d| d.path.clone());
            if cur_path.as_ref() != Some(&ams_path) && ams_path.is_file() {
                self.open_path(ams_path);
                opened_now = true;
                let _ = ctx;
            }
        }
        // Default to Geographic whenever geographic orientation is available (unless a saved view exists).
        let core_changed = self.aniso_project.last_synced_core.as_deref() != Some(active_core.as_str());
        if self.aniso_project.pending_default_geo || core_changed {
            if !opened_now {
                if let Some(ams_path) = ams_path_opt.as_ref() {
                    if ams_core::depjson::read_view_for(ams_path).is_none() {
                        let has_geo = self.aniso_project.has_geo_for_core(&active_core)
                            || self.doc.as_ref().is_some_and(|d| {
                                d.path == *ams_path
                                    && d.specs.iter().any(|s| s.georot.is_some() || s.orient.is_some())
                            });
                        self.coord = if has_geo { CoordSys::Geographic } else { CoordSys::Specimen };
                        self.dirty = true;
                        self.refresh();
                    }
                } else {
                    self.coord = if self.aniso_project.has_geo_for_core(&active_core) {
                        CoordSys::Geographic
                    } else {
                        CoordSys::Specimen
                    };
                    self.dirty = true;
                    self.refresh();
                }
            }
            self.aniso_project.pending_default_geo = false;
            self.aniso_project.last_synced_core = Some(active_core);
        }
        let core = self.aniso_project.core.clone();
        let Some(doc) = self.doc.as_mut() else {
            return;
        };
        let doc_path = doc.path.clone();
        let path_matches_core = self
            .aniso_project
            .active_core_ams_path()
            .is_some_and(|p| p == doc_path);
        if !path_matches_core {
            return;
        }

        // First frame after opening this doc: initialize tracking from Doc.selected -> selected_cubes.
        if self.aniso_project.last_doc_path.as_ref() != Some(&doc_path)
            || self.aniso_project.last_doc_sel.len() != doc.selected.len()
        {
            if !self.aniso_project.dirty_to_doc {
                // Pull doc's initial selection for the active core.
                for (i, sp) in doc.specs.iter().enumerate() {
                    let key = (core.clone(), canonical_for_core(&core, &sp.name));
                    if doc.selected[i] {
                        self.aniso_project.selected_cubes.insert(key);
                    }
                }
            }
            self.aniso_project.last_doc_path = Some(doc_path.clone());
            self.aniso_project.last_doc_sel = doc.selected.clone();
        }

        if self.aniso_project.dirty_to_doc {
            for (i, sp) in doc.specs.iter().enumerate() {
                let key = (core.clone(), canonical_for_core(&core, &sp.name));
                doc.selected[i] = self.aniso_project.selected_cubes.contains(&key);
            }
            self.aniso_project.last_doc_sel = doc.selected.clone();
            self.aniso_project.dirty_to_doc = false;
        } else if doc.selected != self.aniso_project.last_doc_sel {
            // Doc side changed (e.g. Core viewer, GIS map, or native AMS plot click): mirror into selected_cubes.
            for (i, sp) in doc.specs.iter().enumerate() {
                let key = (core.clone(), canonical_for_core(&core, &sp.name));
                if doc.selected[i] {
                    self.aniso_project.selected_cubes.insert(key);
                } else {
                    self.aniso_project.selected_cubes.remove(&key);
                }
            }
            self.aniso_project.last_doc_sel = doc.selected.clone();
        }
    }

    /// Slim multi-fabric toolbar rendered directly below `ams_toolbar` when an anisotropy project is active.
    pub(super) fn draw_aniso_bar(&mut self, ui: &mut Ui) {
        let dark = self.dark;
        let ds_cols = dataset_colors(dark);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            for (i, label) in TYPE_NAMES.iter().enumerate() {
                let on = self.aniso_project.show[i];
                let txt = if on {
                    RichText::new(*label).color(ds_cols[i]).strong()
                } else {
                    RichText::new(*label).weak()
                };
                if ui
                    .selectable_label(on, txt)
                    .on_hover_text(format!(
                        "Show/hide {label} (key {}) — hold {} while drag-selecting on any plot to filter to {label}",
                        ["A", "S", "D"][i],
                        i + 1
                    ))
                    .clicked()
                {
                    self.aniso_project.show[i] = !on;
                }
            }
            info_icon(
                ui,
                "Multi-fabric project layers (AARM, AIRM, AMS).\nPress A (AARM), S (AIRM), or D (AMS) to show/hide datasets.\nHold 1 (AARM), 2 (AIRM), or 3 (AMS) while drag-selecting on any plot to pick only those datasets.",
            );
            ui.separator();
            for k in 0..3 {
                let on = self.aniso_project.hidden.iter().all(|row| !row[k]);
                let txt = if on {
                    RichText::new(format!("K{}", k + 1))
                        .color(self.k_colors[k])
                        .strong()
                } else {
                    RichText::new(format!("K{}", k + 1)).weak()
                };
                if ui
                    .selectable_label(on, txt)
                    .on_hover_text("Toggle this axis across AARM, AIRM, and AMS (use Axes & planes for per-dataset control)")
                    .clicked()
                {
                    for row in &mut self.aniso_project.hidden {
                        row[k] = on;
                    }
                    self.show_k[k] = !on;
                }
            }
            let cfg = egui::containers::menu::MenuConfig::new()
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
            egui::containers::menu::MenuButton::new("Axes & planes")
                .config(cfg)
                .ui(ui, |ui| {
                    self.draw_aniso_layers_grid(ui);
                });

            if self.aniso_project.has_a_mode() {
                ui.separator();
                ui.toggle_value(&mut self.aniso_project.a_mode, "A-mode (12 pos)")
                    .on_hover_text("Fit remanence tensors from the 12 antipodal face-diagonal positions (U7–U18) only");
                info_icon(
                    ui,
                    "Drops unpaired axial positions (U1–U6) so any constant un-demagnetized residual cancels when fitting AARM / AIRM tensors.",
                );
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .small_button("Export CSV…")
                    .on_hover_text("Export comparison table for all selected specimens")
                    .clicked()
                {
                    self.export_aniso_table_csv();
                }
                ui.toggle_value(&mut self.aniso_project.show_table_win, "Aniso table")
                    .on_hover_text("Compare AARM, AIRM, and AMS parameters across selected cores");
                ui.toggle_value(&mut self.aniso_project.show_detail_win, "Details")
                    .on_hover_text("Compare principal axes and pairwise angles for the active subspecimen");
            });
        });
    }

    /// Shared 3×6 `(AARM, AIRM, AMS) × (K1, K2, K3, K2–K3, K1–K3, K1–K2)` grid used by both
    /// `Axes & planes ▾` and the Stereonet `▸` options popup (docked and popped out).
    pub(super) fn draw_aniso_layers_grid(&mut self, ui: &mut Ui) {
        let ds_cols = dataset_colors(self.dark);
        egui::Grid::new("ams_aniso_layers")
            .spacing([10.0, 6.0])
            .show(ui, |ui| {
                ui.strong("Type");
                for k in 0..3 {
                    ui.colored_label(self.k_colors[k], format!("K{}", k + 1));
                }
                for pname in PLANE_NAMES {
                    ui.strong(pname);
                }
                ui.end_row();
                for (kind, name) in TYPE_NAMES.iter().enumerate() {
                    let mut ds_on = self.aniso_project.show[kind];
                    if ui
                        .checkbox(&mut ds_on, RichText::new(*name).color(ds_cols[kind]).strong())
                        .on_hover_text(format!("Show/hide {name} dataset"))
                        .changed()
                    {
                        self.aniso_project.show[kind] = ds_on;
                    }
                    for k in 0..3 {
                        let mut shown = if kind == 2 {
                            self.show_k[k]
                        } else {
                            !self.aniso_project.hidden[kind][k]
                        };
                        if ui
                            .checkbox(&mut shown, "")
                            .on_hover_text(format!("{name} K{}", k + 1))
                            .changed()
                        {
                            self.aniso_project.hidden[kind][k] = !shown;
                            if kind == 2 {
                                self.show_k[k] = shown;
                            }
                        }
                    }
                    for (k, pname) in PLANE_NAMES.iter().enumerate() {
                        ui.checkbox(&mut self.aniso_project.planes[kind][k], "")
                            .on_hover_text(format!(
                                "Mean {name} {pname} plane per specimen (normal to mean K{})",
                                k + 1
                            ));
                    }
                    ui.end_row();
                }
            });
        ui.horizontal(|ui| {
            if ui.button("Reset axes and planes").clicked() {
                self.aniso_project.show = [true; 3];
                self.aniso_project.hidden = [[false; 3]; 3];
                self.aniso_project.planes = [[false; 3]; 3];
                self.show_k = [true; 3];
            }
            info_icon(
                ui,
                "Tick datasets and axes per type, or principal planes to draw one Jelinek mean plane per (specimen, type). Press Esc or click outside to close.",
            );
        });
    }

    /// Unified `Sub-specimens (n=...)` sidebar for the active core when an anisotropy project is open.
    pub(super) fn project_specimens_ui(&mut self, ui: &mut Ui) {
        let dark = self.dark;
        let core = self.aniso_project.core.clone();
        let all_names: Vec<String> = self
            .aniso_project
            .project
            .as_ref()
            .and_then(|p| p.cubes.get(&core))
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        let names = self.aniso_project.displayed_cube_names();
        let is_filtering = !self.aniso_project.sub_filter.trim().is_empty()
            || self.aniso_project.sub_sel_only;
        ui.horizontal(|ui| {
            ui.strong(format!("Sub-specimens (n={})", all_names.len()));
            info_icon(
                ui,
                "Cubes of the active specimen across AARM (A), AIRM (I), and AMS (S).\nClick selects; Ctrl+click toggles; Shift+click selects a range; drag sweeps.\nSynced with Core viewer, GIS map, and all 4 plots.",
            );
            if is_filtering {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("(n={}) of (n={})", names.len(), all_names.len()))
                            .small()
                            .weak(),
                    );
                });
            }
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let sort = if self.aniso_project.sub_rev { "Z-A" } else { "A-Z" };
            if ui.small_button(sort).on_hover_text("Reverse alphabetical sort").clicked() {
                self.aniso_project.sub_rev = !self.aniso_project.sub_rev;
            }
            let clear_w = if self.aniso_project.sub_filter.is_empty() { 0.0 } else { 22.0 };
            let w = (ui.available_width() - clear_w).max(40.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.aniso_project.sub_filter)
                    .hint_text("filter")
                    .desired_width(w),
            );
            if !self.aniso_project.sub_filter.is_empty() && ui.small_button("×").clicked() {
                self.aniso_project.sub_filter.clear();
            }
        });
        ui.checkbox(&mut self.aniso_project.sub_sel_only, "Selected only");
        let sel_n = self.aniso_project.selected_cubes.len();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new(format!("Selected (n={sel_n})")).small().strong());
            if ui.small_button("Invert").on_hover_text("Invert selection (Shift+Ins)").clicked() {
                self.aniso_project.invert_cubes();
            }
            if ui
                .add_enabled(sel_n > 0, egui::Button::new("Clear").small())
                .on_hover_text("Clear selection (Esc / Ctrl+Shift+F12)")
                .clicked()
            {
                self.aniso_project.clear_cubes();
            }
        });
        ui.separator();

        let mods = ui.input(|i| i.modifiers);
        let down = ui.input(|i| i.pointer.primary_down());
        let pointer = ui.input(|i| i.pointer.interact_pos());
        if !down {
            self.aniso_project.cube_drag = None;
        }
        let mut started: Option<usize> = None;
        let mut clicked: Option<usize> = None;
        let mut hot: Option<usize> = None;
        let row_h = 22.0;
        let cubes_map = self
            .aniso_project
            .project
            .as_ref()
            .and_then(|p| p.cubes.get(&core))
            .cloned()
            .unwrap_or_default();

        egui::ScrollArea::vertical()
            .id_salt("ams_aniso_project_subspecs")
            .auto_shrink([false, false])
            .show_rows(ui, row_h, names.len(), |ui, range| {
                for pos in range {
                    let name = &names[pos];
                    let cube = cubes_map.get(name);
                    let key = (core.clone(), name.clone());
                    let sel = self.aniso_project.selected_cubes.contains(&key);
                    let cur = self.aniso_project.cube == *name;
                    let (rect, resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width().max(40.0), row_h),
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
                    if sel || cur {
                        let bar = Rect::from_min_max(rect.min, Pos2::new(rect.min.x + 3.0, rect.max.y));
                        ui.painter().rect_filled(
                            bar,
                            1.5,
                            if cur {
                                ui.visuals().selection.stroke.color
                            } else {
                                ui.visuals().selection.stroke.color.gamma_multiply(0.6)
                            },
                        );
                    }
                    let inner = rect.shrink2(Vec2::new(6.0, 1.0));
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(inner)
                            .layout(Layout::left_to_right(Align::Center)),
                    );
                    let mut lbl = RichText::new(name).size(11.5);
                    if sel || cur {
                        lbl = lbl.strong().color(ui.visuals().strong_text_color());
                    }
                    let name_w = (child.available_width() - 62.0).max(24.0);
                    child.add_sized(
                        [name_w, 18.0],
                        egui::Label::new(lbl).truncate().selectable(false),
                    );
                    child.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if let Some(c) = cube {
                            for (has, kind, ch) in [
                                (c.ams.is_some(), Kind::Ams, "S"),
                                (c.airm.is_some(), Kind::Airm, "I"),
                                (c.aarm.is_some(), Kind::Aarm, "A"),
                            ] {
                                if has {
                                    let (pbg, pfg) = kind_pill_colors(kind, dark);
                                    pill(ui, ch, pbg, pfg);
                                }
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
                }
            });

        if let Some(pos) = started {
            let additive = mods.ctrl || mods.command || mods.shift;
            let base = if additive {
                self.aniso_project.selected_cubes.clone()
            } else {
                BTreeSet::new()
            };
            self.aniso_project.cube_drag = Some((pos, base));
        }
        if let (Some((anchor, base)), Some(cur)) = (self.aniso_project.cube_drag.clone(), hot) {
            let (lo, hi) = (anchor.min(cur), anchor.max(cur));
            let mut next = base;
            for n in &names[lo..=hi] {
                next.insert((core.clone(), n.clone()));
            }
            self.aniso_project.selected_cubes = next;
            self.aniso_project.cube = names[cur].clone();
            self.aniso_project.cube_anchor = Some((core.clone(), names[anchor].clone()));
            self.aniso_project.dirty_to_doc = true;
        } else if let Some(pos) = clicked {
            let n = names[pos].clone();
            let key = (core.clone(), n.clone());
            if mods.shift {
                let anchor_pos = self
                    .aniso_project
                    .cube_anchor
                    .as_ref()
                    .filter(|(ac, _)| ac == &core)
                    .and_then(|(_, an)| names.iter().position(|x| x == an))
                    .unwrap_or(pos);
                let (lo, hi) = (anchor_pos.min(pos), anchor_pos.max(pos));
                if !(mods.ctrl || mods.command) {
                    self.aniso_project.selected_cubes.clear();
                }
                for item in &names[lo..=hi] {
                    self.aniso_project.selected_cubes.insert((core.clone(), item.clone()));
                }
                self.aniso_project.cube = n;
            } else if mods.ctrl || mods.command {
                if !self.aniso_project.selected_cubes.remove(&key) {
                    self.aniso_project.selected_cubes.insert(key.clone());
                }
                self.aniso_project.cube = n;
                self.aniso_project.cube_anchor = Some(key);
            } else {
                self.aniso_project.selected_cubes.clear();
                self.aniso_project.selected_cubes.insert(key.clone());
                self.aniso_project.cube = n;
                self.aniso_project.cube_anchor = Some(key);
            }
            self.aniso_project.dirty_to_doc = true;
        }
    }

    /// Return the live open `self.doc` specimen matching `(core, cname)`, if that core's AMS file is active.
    fn live_doc_ams_spec(&self, core: &str, cname: &str) -> Option<&Specimen> {
        let doc = self.doc.as_ref()?;
        let active_path = self.aniso_project.active_core_ams_path();
        let matches_core = self.aniso_project.core == core
            && active_path.is_some_and(|p| p == doc.path);
        if !matches_core {
            return None;
        }
        doc.specs
            .iter()
            .find(|sp| canonical_for_core(core, &sp.name) == cname)
    }

    /// Core-level drill-core `GeoRot::Core` shared across cubes of `core` (prefers live `self.doc`).
    fn core_shared_georot(&self, core: &str) -> Option<ams_core::georot::GeoRot> {
        if let Some(doc) = self.doc.as_ref() {
            let active_path = self.aniso_project.active_core_ams_path();
            if self.aniso_project.core == core && active_path.is_some_and(|p| p == doc.path) {
                if let Some(g) = doc
                    .specs
                    .iter()
                    .find_map(|sp| match sp.georot {
                        Some(g @ ams_core::georot::GeoRot::Core(_)) => Some(g),
                        _ => None,
                    })
                {
                    return Some(g);
                }
            }
        }
        self.aniso_project
            .project
            .as_ref()?
            .cubes
            .get(core)?
            .values()
            .find_map(|c| match c.ams.as_ref().and_then(|sp| sp.georot) {
                Some(g @ ams_core::georot::GeoRot::Core(_)) => Some(g),
                _ => None,
            })
    }

    /// Compact selector for which anisotropy types receive Mean tensor / Conf. ellipse / Bootstrap overlays.
    pub(super) fn draw_aniso_overlay_types_ui(&mut self, ui: &mut Ui) {
        let ds_cols = dataset_colors(self.dark);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Apply to:").small().weak());
            for (kind, name) in TYPE_NAMES.iter().enumerate() {
                ui.add_enabled_ui(self.aniso_project.show[kind], |ui| {
                    ui.checkbox(
                        &mut self.aniso_project.overlay_types[kind],
                        RichText::new(*name).color(ds_cols[kind]).strong(),
                    )
                    .on_hover_text(format!(
                        "Compute and draw Mean tensor, Conf. ellipses, and Bootstrap for {name}"
                    ));
                });
            }
        });
    }

    /// Compute Jelinek/bootstrap `GroupStats` and principal axis directions for one anisotropy type
    /// (`0 = AARM`, `1 = AIRM`, `2 = AMS`) across selected cores (honoring the `self.filter` selection toggle).
    /// AARM and AIRM remanence tensors are Jelinek-normalized so strong cubes do not dominate weaker ones;
    /// AMS tensors stay as stored for Anisoft 6 parity.
    pub(super) fn project_group_stats_and_pts(
        &self,
        kind: usize,
    ) -> (Option<ams_core::stats::GroupStats>, Vec<[(f64, f64); 3]>) {
        let Some(proj) = self.aniso_project.project.as_ref() else {
            return (None, Vec::new());
        };
        let mut tensors: Vec<Mat3> = Vec::new();
        let mut kms: Vec<f64> = Vec::new();
        let mut pts: Vec<[(f64, f64); 3]> = Vec::new();
        let active_path = self.aniso_project.active_core_ams_path();
        for core in &self.aniso_project.selected_cores {
            let Some(cubes) = proj.cubes.get(core) else {
                continue;
            };
            let shared_geo = self.core_shared_georot(core);
            for (cname, cube) in cubes {
                let selected = self
                    .aniso_project
                    .selected_cubes
                    .contains(&(core.clone(), cname.clone()));
                if self.filter != 0 && !selected {
                    continue;
                }
                let ams_sp = self.live_doc_ams_spec(core, cname).or(cube.ams.as_ref());
                match kind {
                    0 | 1 => {
                        let (t_opt, o_opt) = if kind == 0 {
                            (&cube.aarm, &cube.aarm_orient)
                        } else {
                            (&cube.airm, &cube.airm_orient)
                        };
                        let Some(t_raw) = t_opt else { continue };
                        let t = self.aniso_project.effective_rem(t_raw);
                        let rot = rot_for_rem(o_opt.as_ref(), ams_sp, shared_geo, self.coord, &self.orient);
                        let t_end = cube_rem_tensor_end(&t, &rot);
                        let Some(t_norm) = jelinek_normalize_tensor(&t_end) else { continue };
                        tensors.push(t_norm);
                        kms.push(t.mean);
                        pts.push(airm::tensor_di(&t, &rot));
                    }
                    _ => {
                        let Some(sp) = ams_sp else { continue };
                        if let Some(doc) = self.doc.as_ref() {
                            if self.aniso_project.core == *core
                                && active_path.as_ref().is_some_and(|p| p == &doc.path)
                            {
                                if let Some(idx) = doc
                                    .specs
                                    .iter()
                                    .position(|d| canonical_for_core(core, &d.name) == *cname)
                                {
                                    if !doc.active[idx] {
                                        continue;
                                    }
                                }
                            }
                        }
                        let rot = rot_for_ams(sp, self.coord, &self.orient);
                        let (t_end, ax, km) = cube_ams_tensor_end(sp, &rot, self.out_phase);
                        tensors.push(t_end);
                        kms.push(km);
                        pts.push(ax.dec_inc);
                    }
                }
            }
        }
        (ams_core::stats::group_stats(&tensors, &kms), pts)
    }

    /// Multi-fabric stereonet drawn natively inside AMS's slot-0 card (both docked and popped out).
    /// Strict back-to-front Z-order: veins/planes -> AMS -> AIRM -> AARM.
    pub(super) fn paint_project_stereo(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        doc_pts: &[Pt],
        mut ams_opts: StereoOpts,
        th: &Theme,
        cs_label: &str,
    ) -> PlotOut {
        ams_opts.show = if self.aniso_project.show[2] {
            [
                ams_opts.show[0] && !self.aniso_project.hidden[2][0],
                ams_opts.show[1] && !self.aniso_project.hidden[2][1],
                ams_opts.show[2] && !self.aniso_project.hidden[2][2],
            ]
        } else {
            [false; 3]
        };
        let use_three_shade_ams = (self.aniso_project.show[0] || self.aniso_project.show[1])
            && !self.color[0].on
            && !self.st_swir5
            && !self.st_k1c;
        let st_th = Theme {
            dark: th.dark,
            k_colors: if use_three_shade_ams { STEREO_SHADES[2] } else { th.k_colors },
            accent: th.accent,
        };
        let active_core = self.aniso_project.core.clone();
        let active_ams_loaded = !doc_pts.is_empty();
        let size = (self.marker - 0.5).clamp(3.0, 12.0);

        struct StereoDraw {
            hit: StereoHit,
            fill: Color32,
            outline: Color32,
            stroke_w: f32,
            selected: bool,
            draw: bool,
        }
        // Pass buffers indexed by kind: 0 = AARM (top), 1 = AIRM (middle), 2 = AMS (bottom).
        let mut draws: [Vec<StereoDraw>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        let mut extra_planes: Vec<plots::PlaneDraw> = Vec::new();

        if let Some(proj) = self.aniso_project.project.as_ref() {
            for core in self.aniso_project.selected_cores.clone() {
                let Some(cubes) = proj.cubes.get(&core) else {
                    continue;
                };
                let shared_geo = self.core_shared_georot(&core);
                let mut mean_acc: [Vec<Mat3>; 3] = [Vec::new(), Vec::new(), Vec::new()];
                for (cname, cube) in cubes {
                    let selected = self
                        .aniso_project
                        .selected_cubes
                        .contains(&(core.clone(), cname.clone()));
                    let ams_sp = self.live_doc_ams_spec(&core, cname).or(cube.ams.as_ref());
                    // AARM (kind=0) & AIRM (kind=1)
                    for (kind, (t_opt, o_opt)) in [
                        (&cube.aarm, &cube.aarm_orient),
                        (&cube.airm, &cube.airm_orient),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let Some(t_raw) = t_opt else { continue };
                        let t = self.aniso_project.effective_rem(t_raw);
                        let rot = rot_for_rem(o_opt.as_ref(), ams_sp, shared_geo, self.coord, &self.orient);
                        let t_end = cube_rem_tensor_end(&t, &rot);
                        mean_acc[kind].push(t_end);
                        if !self.aniso_project.show[kind] {
                            continue;
                        }
                        let di = airm::tensor_di(&t, &rot);
                        for a in 0..3 {
                            if self.aniso_project.hidden[kind][a] {
                                continue;
                            }
                            draws[kind].push(StereoDraw {
                                hit: StereoHit {
                                    pos: Pos2::ZERO,
                                    core: core.clone(),
                                    cube: cname.clone(),
                                    kind,
                                    axis: a,
                                    dec: di[a].0,
                                    inc: di[a].1,
                                },
                                fill: STEREO_SHADES[kind][a],
                                outline: STEREO_OUTLINES[kind],
                                stroke_w: STEREO_OUTLINE_WIDTHS[kind],
                                selected,
                                draw: true,
                            });
                        }
                    }
                    // AMS (kind=2)
                    if let Some(sp) = ams_sp {
                        let rot = rot_for_ams(sp, self.coord, &self.orient);
                        let (t_end, ax, _) = cube_ams_tensor_end(sp, &rot, self.out_phase);
                        mean_acc[2].push(t_end);
                        if self.aniso_project.show[2] {
                            // Draw AMS markers for secondary selected cores (active core already painted by plots::stereonet_ex).
                            let draw_extra = core != active_core || !active_ams_loaded;
                            for a in 0..3 {
                                if self.aniso_project.hidden[2][a] {
                                    continue;
                                }
                                draws[2].push(StereoDraw {
                                    hit: StereoHit {
                                        pos: Pos2::ZERO,
                                        core: core.clone(),
                                        cube: cname.clone(),
                                        kind: 2,
                                        axis: a,
                                        dec: ax.dec_inc[a].0,
                                        inc: ax.dec_inc[a].1,
                                    },
                                    fill: st_th.k_colors[a],
                                    outline: STEREO_OUTLINES[2],
                                    stroke_w: STEREO_OUTLINE_WIDTHS[2],
                                    selected,
                                    draw: draw_extra,
                                });
                            }
                        }
                    }
                }
                // Feed Jelinek mean principal planes into `ams_opts.planes` so they draw at the very back
                // alongside veins/hand-entered planes, strictly underneath all AMS, AIRM, and AARM markers.
                for kind in 0..3 {
                    if !self.aniso_project.show[kind]
                        || !self.aniso_project.planes[kind].iter().any(|&v| v)
                    {
                        continue;
                    }
                    if let Some(mean_vecs) = airm::mean_principal_axes(&mean_acc[kind]) {
                        for k in 0..3 {
                            if self.aniso_project.planes[kind][k] {
                                if let Some((dip_dir, dip)) = pole_to_dip_dir_dip(mean_vecs[k]) {
                                    extra_planes.push(plots::PlaneDraw {
                                        dip_dir,
                                        dip,
                                        color: STEREO_SHADES[kind][k].gamma_multiply(0.85),
                                        name: format!("{} {}", TYPE_NAMES[kind], PLANE_NAMES[k]),
                                        show_label: false,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
        let overlay_gs: [Option<ams_core::stats::GroupStats>; 3] =
            if self.st_overlay.mean || self.st_overlay.boot {
                [0usize, 1, 2].map(|kind| {
                    if self.aniso_project.show[kind] && self.aniso_project.overlay_types[kind] {
                        self.project_group_stats_and_pts(kind).0
                    } else {
                        None
                    }
                })
            } else {
                [None, None, None]
            };
        if self.st_overlay.mean && self.st_overlay.planes.iter().any(|&v| v) {
            for kind in 0..3 {
                let Some(gs) = overlay_gs[kind].as_ref() else { continue };
                for k in 0..3 {
                    if self.st_overlay.planes[k] {
                        if let Some((dip_dir, dip)) = pole_to_dip_dir_dip(gs.vecs[k]) {
                            extra_planes.push(plots::PlaneDraw {
                                dip_dir,
                                dip,
                                color: STEREO_SHADES[kind][k],
                                name: format!("{} mean {}", TYPE_NAMES[kind], PLANE_NAMES[k]),
                                show_label: false,
                            });
                        }
                    }
                }
            }
        }
        ams_opts.planes.extend(extra_planes);

        let base_pts: &[Pt] = if self.aniso_project.show[2] { doc_pts } else { &[] };
        let (mut out, resp) = plots::stereonet_ex(ui, rect, base_pts, &ams_opts, &st_th, cs_label, &mut self.st_view, false);

        if self.aniso_project.project.is_none() {
            return out;
        }
        let (c, r) = plots::net_geometry(rect, &self.st_view);
        let pa = ui.painter_at(rect);
        let mut hits: Vec<StereoHit> = Vec::new();

        // Draw markers strictly back-to-front: AMS (2) -> AIRM (1) -> AARM (0).
        // Within each fabric, draw unselected before selected.
        for kind in [2usize, 1, 0] {
            for sel_pass in [false, true] {
                for d in &mut draws[kind] {
                    if d.selected != sel_pass {
                        continue;
                    }
                    let (x, y) = project(d.hit.dec, d.hit.inc);
                    let at = Pos2::new(c.x + x as f32 * r, c.y - y as f32 * r);
                    d.hit.pos = at;
                    if self.st_data {
                        if d.draw {
                            draw_shape(&pa, at, d.hit.axis as u8, size, d.fill, d.outline, d.stroke_w, d.selected, th.dark);
                        }
                        hits.push(d.hit.clone());
                    }
                }
            }
        }

        // Draw Mean tensor / Jelinek confidence ellipses / Bootstrap clouds & ellipses back-to-front:
        // AMS (2) -> AIRM (1) -> AARM (0). Mean planes are already painted at the very back via `ams_opts.planes`.
        if self.st_overlay.mean || self.st_overlay.boot {
            for kind in [2usize, 1, 0] {
                let Some(gs) = overlay_gs[kind].as_ref() else { continue };
                let show_axes = [
                    !self.aniso_project.hidden[kind][0],
                    !self.aniso_project.hidden[kind][1],
                    !self.aniso_project.hidden[kind][2],
                ];
                let kc = if kind == 2 && !use_three_shade_ams {
                    st_th.k_colors
                } else {
                    STEREO_SHADES[kind]
                };
                super::analysis_ui::draw_stereo_overlay_styled(
                    &pa,
                    c,
                    r,
                    gs,
                    &self.st_overlay,
                    show_axes,
                    kc,
                    STEREO_OUTLINES[kind],
                    STEREO_OUTLINE_WIDTHS[kind],
                    false,
                );
            }
        }

        // Compact dataset legend at top-left (below SPEC/GEO label), staying completely clear of the
        // bottom-left K1/K2/K3, K1 class, and SWIR5 legends drawn by `plots::stereonet`.
        let mut row_idx = 0usize;
        for (kind, name) in TYPE_NAMES.iter().enumerate() {
            if !self.aniso_project.show[kind] {
                continue;
            }
            let lx = rect.min.x + 12.0;
            let ly = rect.min.y + 32.0 + row_idx as f32 * 16.0;
            let label = format!("{name}  key {}", kind + 1);
            let g = pa.layout_no_wrap(label, FontId::proportional(10.5), th.ink());
            pa.galley(Pos2::new(lx, ly - g.size().y * 0.5), g, th.ink());
            for a in 0..3 {
                if self.aniso_project.hidden[kind][a] {
                    continue;
                }
                let at = Pos2::new(lx + 78.0 + a as f32 * 12.5, ly);
                draw_shape(
                    &pa,
                    at,
                    a as u8,
                    3.6,
                    STEREO_SHADES[kind][a],
                    STEREO_OUTLINES[kind],
                    STEREO_OUTLINE_WIDTHS[kind],
                    false,
                    th.dark,
                );
            }
            row_idx += 1;
        }

        // Pointer interaction (hover + click/Ctrl+click + left/right rubber-band with 1/2/3 & Ctrl/Alt/Shift filters).
        // Uses the single `Response` returned by `stereonet_ex(..., false)` so there is no competing `ui.interact`.
        let (live_band, done_band) = plots::band(ui, &resp, "aniso_st_band");
        let t_mask = drag_type_filter(ui, resp.id, live_band, done_band);
        if let Some(b) = live_band {
            plots::paint_band(ui, rect, b, th);
            if let Some(m) = t_mask {
                paint_filter_badge(ui, rect, b, m, th.dark);
            }
        }
        let hover_pos = ui.input(|i| i.pointer.hover_pos()).filter(|p| rect.contains(*p));
        let click_t_mask = type_key_filter(ui);
        let nearest = hover_pos.and_then(|hp| {
            hits.iter()
                .filter(|h| click_t_mask.map_or(true, |m| m[h.kind]) && h.pos.distance(hp) <= 10.0)
                .min_by(|a, b| {
                    let (da, db) = (a.pos.distance(hp), b.pos.distance(hp));
                    if (da - db).abs() <= 1.5 {
                        a.kind.cmp(&b.kind).then_with(|| da.total_cmp(&db))
                    } else {
                        da.total_cmp(&db)
                    }
                })
        });
        if let Some(h) = nearest {
            let txt = format!(
                "{} {} / {} K{}  Dec {:5.1}° Inc {:4.1}°",
                TYPE_NAMES[h.kind],
                h.core,
                h.cube,
                h.axis + 1,
                h.dec,
                h.inc
            );
            out.hover = Some(txt.clone());
            if ui.input(|i| i.modifiers.alt) {
                plots::label_box_r(&pa, rect, h.pos, size + 3.0, txt, th);
            }
        }
        let mods = ui.input(|i| i.modifiers);
        if let Some(b) = done_band {
            let k_mask = plots::axis_mask(mods);
            let mut next = if mods.ctrl || mods.command || mods.shift {
                self.aniso_project.selected_cubes.clone()
            } else {
                BTreeSet::new()
            };
            for h in &hits {
                if b.contains(h.pos)
                    && k_mask[h.axis]
                    && t_mask.map_or(true, |m| m[h.kind])
                {
                    next.insert((h.core.clone(), h.cube.clone()));
                }
            }
            self.aniso_project.selected_cubes = next;
            self.sync_doc_selection_immediate();
        } else if resp.clicked() {
            if let Some(h) = nearest {
                let key = (h.core.clone(), h.cube.clone());
                if mods.ctrl || mods.command {
                    if !self.aniso_project.selected_cubes.remove(&key) {
                        self.aniso_project.selected_cubes.insert(key.clone());
                    }
                } else {
                    self.aniso_project.selected_cubes.clear();
                    self.aniso_project.selected_cubes.insert(key.clone());
                }
                self.aniso_project.cube = h.cube.clone();
                self.aniso_project.core = h.core.clone();
                self.sync_doc_selection_immediate();
            }
        }
        out
    }

    /// Collect parameter samples across all selected cores and enabled datasets for slots 1..=3.
    fn project_xy_samples(&self) -> Vec<XySample> {
        let Some(proj) = self.aniso_project.project.as_ref() else {
            return Vec::new();
        };
        let mut samples = Vec::new();
        for core in &self.aniso_project.selected_cores {
            let Some(cubes) = proj.cubes.get(core) else {
                continue;
            };
            let shared_geo = self.core_shared_georot(core);
            for (cname, cube) in cubes {
                let selected = self
                    .aniso_project
                    .selected_cubes
                    .contains(&(core.clone(), cname.clone()));
                let ams_sp = self.live_doc_ams_spec(core, cname).or(cube.ams.as_ref());
                for (kind, (t_opt, o_opt)) in [
                    (&cube.aarm, &cube.aarm_orient),
                    (&cube.airm, &cube.airm_orient),
                ]
                .into_iter()
                .enumerate()
                {
                    if !self.aniso_project.show[kind] {
                        continue;
                    }
                    let Some(t_raw) = t_opt else { continue };
                    let t = self.aniso_project.effective_rem(t_raw);
                    let rot = rot_for_rem(o_opt.as_ref(), ams_sp, shared_geo, self.coord, &self.orient);
                    let (vals, _) = airm::rem_tensor_params(&t, &rot);
                    samples.push(XySample {
                        core: core.clone(),
                        cube: cname.clone(),
                        kind,
                        mean_val: t.mean,
                        vals,
                        selected,
                    });
                }
                if self.aniso_project.show[2] {
                    if let Some(sp) = ams_sp {
                        let rot = rot_for_ams(sp, self.coord, &self.orient);
                        let (_, ax, km) = cube_ams_tensor_end(sp, &rot, self.out_phase);
                        let ph = if self.out_phase { &sp.outphase } else { &sp.inphase };
                        let vol = if sp.volume_cm3 > 0.0 { sp.volume_cm3 } else { REF_VOLUME };
                        let mut vals = param_values_vol(km, &ax, ph, vol);
                        vals[ams_core::params::PHASE_ANGLE] =
                            ams_core::params::phase_angle(sp.inphase.km, sp.outphase.km);
                        if let Some(doc) = self.doc.as_ref() {
                            let active_path = self.aniso_project.active_core_ams_path();
                            if self.aniso_project.core == *core
                                && active_path.is_some_and(|p| p == doc.path)
                            {
                                if let Some(idx) = doc
                                    .specs
                                    .iter()
                                    .position(|d| canonical_for_core(core, &d.name) == *cname)
                                {
                                    if let Some(v) = self.dev.get(idx) {
                                        vals[ams_core::params::K1_DEV] = v[0];
                                        vals[ams_core::params::K3_DEV] = v[1];
                                    }
                                }
                            }
                        }
                        samples.push(XySample {
                            core: core.clone(),
                            cube: cname.clone(),
                            kind: 2,
                            mean_val: km,
                            vals,
                            selected,
                        });
                    }
                }
            }
        }
        samples
    }

    /// Multi-fabric scatter or polar plot drawn natively inside AMS's slots 1..=3 cards (docked & popped out).
    pub(super) fn paint_project_xy(
        &mut self,
        ui: &mut Ui,
        k: usize,
        rect: Rect,
        c: &PaneCfg,
        th: &Theme,
    ) -> PlotOut {
        let mut out = PlotOut::default();
        let samples = self.project_xy_samples();
        let ds_cols = dataset_colors(th.dark);
        let is_polar = k == 2 && c.polar;
        let shown: Vec<&XySample> = samples
            .iter()
            .filter(|s| !c.sel_only || s.selected)
            .collect();

        let (x_p, y_p) = if is_polar {
            (5usize, if self.use_p { 3 } else { 4 })
        } else {
            (c.x.param.min(N_PARAMS - 1), c.y.param.min(N_PARAMS - 1))
        };
        let x_log = !is_polar && c.x.log && plots::log_makes_sense(x_p);
        let y_log = if is_polar {
            c.polar_log
        } else {
            c.y.log && plots::log_makes_sense(y_p)
        };
        let size = (self.marker - 0.3).clamp(3.2, 11.0);
        let mut hits: Vec<(Pos2, &XySample, f64, f64)> = Vec::new();
        let mut plotted_kinds = [false; 3];
        let pa = ui.painter_at(rect);

        if is_polar {
            let max_p = shown
                .iter()
                .map(|s| s.vals[y_p])
                .filter(|v| v.is_finite() && *v > 1.0)
                .fold(1.05f64, f64::max);
            let pname = if self.use_p { "P" } else { "Pj" };
            let (resp, _mid, to_pos) = plots::polar_axes(
                ui,
                rect,
                max_p,
                pname,
                c.polar_log,
                th,
                match k { 0 => "aniso_pol_0", 1 => "aniso_pol_1", _ => "aniso_pol_2" },
                &mut self.views[k],
            );
            // Draw markers strictly back-to-front: AMS (2) -> AIRM (1) -> AARM (0).
            for kind in [2usize, 1, 0] {
                for sel_pass in [false, true] {
                    for s in shown.iter().filter(|s| s.kind == kind && s.selected == sel_pass) {
                        let (t, pv) = (s.vals[5], s.vals[y_p]);
                        if !t.is_finite() || !pv.is_finite() || pv <= 0.0 {
                            continue;
                        }
                        let at = to_pos(t.clamp(-1.0, 1.0), pv.max(1.0));
                        draw_shape(&pa, at, s.kind as u8, size, ds_cols[s.kind], marker_outline(th.dark), 1.15, s.selected, th.dark);
                        plotted_kinds[s.kind] = true;
                        hits.push((at, s, t, pv));
                    }
                }
            }
            self.finish_xy_interaction(ui, &resp, rect, &pa, &hits, x_p, y_p, size, th, &mut out);
        } else {
            let plot = Rect::from_min_max(
                rect.min + Vec2::new(56.0, 14.0),
                rect.max - Vec2::new(16.0, 32.0),
            );
            if plot.width() < 40.0 || plot.height() < 30.0 {
                return out;
            }
            let valid: Vec<(&XySample, f64, f64)> = shown
                .iter()
                .filter_map(|&s| {
                    let (xv, yv) = (s.vals[x_p], s.vals[y_p]);
                    if !xv.is_finite() || !yv.is_finite() {
                        return None;
                    }
                    if (x_log && xv <= 0.0) || (y_log && yv <= 0.0) {
                        return None;
                    }
                    Some((s, xv, yv))
                })
                .collect();
            let tr = |v: f64, lg: bool| if lg { v.log10() } else { v };
            let xm = plots::axis_marks_vals(x_p, x_log, valid.iter().map(|(_, x, _)| *x), 1.0);
            let ym = plots::axis_marks_vals(y_p, y_log, valid.iter().map(|(_, _, y)| *y), 1.0);
            let (mut x0, mut x1) = valid
                .iter()
                .map(|(_, x, _)| tr(*x, x_log))
                .chain(xm.iter().map(|m| m.at))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), tx| {
                    (a.min(tx), b.max(tx))
                });
            let (mut y0, mut y1) = valid
                .iter()
                .map(|(_, _, y)| tr(*y, y_log))
                .chain(ym.iter().map(|m| m.at))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), ty| {
                    (a.min(ty), b.max(ty))
                });
            if valid.is_empty() || !x0.is_finite() || !y0.is_finite() {
                pa.text(
                    plot.center(),
                    Align2::CENTER_CENTER,
                    "No finite values for selected axes",
                    FontId::proportional(12.0),
                    th.faint(),
                );
                return out;
            }
            let px = if x1 > x0 { (x1 - x0) * 0.08 } else { 0.5 };
            let py = if y1 > y0 { (y1 - y0) * 0.08 } else { 0.5 };
            x0 -= px;
            x1 += px;
            y0 -= py;
            y1 += py;
            if x_p == 5 {
                x0 = -1.0;
                x1 = 1.0;
            }
            if y_p == 5 {
                y0 = -1.0;
                y1 = 1.0;
            }
            if !c.x.auto {
                let (a, b) = (tr(c.x.min, x_log), tr(c.x.max, x_log));
                if a.is_finite() && b.is_finite() && b > a {
                    x0 = a;
                    x1 = b;
                }
            }
            if !c.y.auto {
                let (a, b) = (tr(c.y.min, y_log), tr(c.y.max, y_log));
                if a.is_finite() && b.is_finite() && b > a {
                    y0 = a;
                    y1 = b;
                }
            }

            let resp = ui.interact(
                rect,
                ui.scope_id().with(("aniso_xy", k)),
                Sense::click_and_drag(),
            );
            plots::handle_zoom(ui, &resp, plot, &mut self.views[k]);
            let v = self.views[k];
            let (vx0, vx1) = (x0 + v.x.0 * (x1 - x0), x0 + v.x.1 * (x1 - x0));
            let (vy0, vy1) = (y0 + v.y.0 * (y1 - y0), y0 + v.y.1 * (y1 - y0));

            let grid_stroke = Stroke::new(1.0, th.faint().gamma_multiply(0.35));
            for i in 0..=4 {
                let f = i as f32 / 4.0;
                let gx = plot.left() + f * plot.width();
                let gy = plot.bottom() - f * plot.height();
                pa.line_segment([Pos2::new(gx, plot.top()), Pos2::new(gx, plot.bottom())], grid_stroke);
                pa.line_segment([Pos2::new(plot.left(), gy), Pos2::new(plot.right(), gy)], grid_stroke);
                let xv = vx0 + f as f64 * (vx1 - vx0);
                let yv = vy0 + f as f64 * (vy1 - vy0);
                let fmt = |val: f64, lg: bool| {
                    let raw = if lg { 10.0f64.powf(val) } else { val };
                    if raw.abs() >= 100.0 || (raw.abs() > 0.0 && raw.abs() < 1e-2) {
                        format!("{raw:.1e}")
                    } else {
                        format!("{raw:.2}")
                    }
                };
                pa.text(
                    Pos2::new(gx, plot.bottom() + 4.0),
                    Align2::CENTER_TOP,
                    fmt(xv, x_log),
                    FontId::proportional(10.0),
                    th.faint(),
                );
                pa.text(
                    Pos2::new(plot.left() - 6.0, gy),
                    Align2::RIGHT_CENTER,
                    fmt(yv, y_log),
                    FontId::proportional(10.0),
                    th.faint(),
                );
            }
            pa.rect_stroke(plot, 0.0, Stroke::new(1.0, th.line()), egui::StrokeKind::Inside);
            pa.text(
                Pos2::new(plot.center().x, rect.bottom() - 4.0),
                Align2::CENTER_BOTTOM,
                format!("{}{}", PARAM_LABELS[x_p], if x_log { " (log)" } else { "" }),
                FontId::proportional(11.0),
                th.ink(),
            );
            pa.text(
                Pos2::new(rect.left() + 6.0, rect.top() + 2.0),
                Align2::LEFT_TOP,
                format!("{}{}", PARAM_LABELS[y_p], if y_log { " (log)" } else { "" }),
                FontId::proportional(11.0),
                th.ink(),
            );

            let ppa = ui.painter_at(plot);
            let frame2d = plots::Frame2D::new(plot, (vx0, vx1), (vy0, vy1));
            if c.zero && !y_log && vy0 < 0.0 && vy1 > 0.0 {
                ppa.line_segment(
                    [frame2d.to_screen(vx0, 0.0), frame2d.to_screen(vx1, 0.0)],
                    Stroke::new(1.2, th.line()),
                );
            }
            if c.diag {
                let (a, b) = (vx0.max(vy0), vx1.min(vy1));
                if b > a {
                    ppa.line_segment(
                        [frame2d.to_screen(a, a), frame2d.to_screen(b, b)],
                        Stroke::new(1.2, th.faint()),
                    );
                }
            }
            plots::ref_lines(&ppa, &frame2d, th, &xm, true);
            plots::ref_lines(&ppa, &frame2d, th, &ym, false);
            // Draw markers strictly back-to-front: AMS (2) -> AIRM (1) -> AARM (0).
            for kind in [2usize, 1, 0] {
                for sel_pass in [false, true] {
                    for (s, xv, yv) in valid.iter().filter(|(s, _, _)| s.kind == kind && s.selected == sel_pass) {
                        let u = ((tr(*xv, x_log) - vx0) / (vx1 - vx0).max(1e-18)) as f32;
                        let w = ((tr(*yv, y_log) - vy0) / (vy1 - vy0).max(1e-18)) as f32;
                        let at = Pos2::new(
                            plot.left() + u * plot.width(),
                            plot.bottom() - w * plot.height(),
                        );
                        if plot.expand(8.0).contains(at) {
                            draw_shape(&ppa, at, s.kind as u8, size, ds_cols[s.kind], marker_outline(th.dark), 1.15, s.selected, th.dark);
                            plotted_kinds[s.kind] = true;
                            hits.push((at, s, *xv, *yv));
                        }
                    }
                }
            }
            self.finish_xy_interaction(ui, &resp, plot, &ppa, &hits, x_p, y_p, size, th, &mut out);
        }

        // Compact legend at top-right: only show datasets that have finite plotted points on these axes.
        let mut rx = rect.right() - 10.0;
        let ly = rect.top() + 8.0;
        for kind in (0..3).rev() {
            if !self.aniso_project.show[kind] || !plotted_kinds[kind] {
                continue;
            }
            let name = format!("{}  {}", TYPE_NAMES[kind], kind + 1);
            let g = pa.layout_no_wrap(name, FontId::proportional(10.0), ds_cols[kind]);
            let w = g.size().x;
            pa.galley(Pos2::new(rx - w, ly - g.size().y * 0.5), g, ds_cols[kind]);
            draw_shape(&pa, Pos2::new(rx - w - 9.0, ly), kind as u8, 3.4, ds_cols[kind], marker_outline(th.dark), 1.0, false, th.dark);
            rx -= w + 24.0;
        }
        if self.views[k].is_zoomed() {
            pa.text(
                Pos2::new(rect.max.x - 8.0, rect.max.y - 4.0),
                Align2::RIGHT_BOTTOM,
                plots::zoom_view_badge(&self.views[k]),
                FontId::proportional(11.0),
                th.faint(),
            );
        }
        out
    }

    /// Push `aniso_project.selected_cubes` into `self.doc.selected` immediately for same-frame visual sync.
    fn sync_doc_selection_immediate(&mut self) {
        self.aniso_project.dirty_to_doc = true;
        let core = self.aniso_project.core.clone();
        let Some(doc) = self.doc.as_mut() else {
            return;
        };
        let path_matches = self
            .aniso_project
            .active_core_ams_path()
            .is_some_and(|p| p == doc.path);
        if !path_matches {
            return;
        }
        for (i, sp) in doc.specs.iter().enumerate() {
            let key = (core.clone(), canonical_for_core(&core, &sp.name));
            doc.selected[i] = self.aniso_project.selected_cubes.contains(&key);
        }
        self.aniso_project.last_doc_path = Some(doc.path.clone());
        self.aniso_project.last_doc_sel = doc.selected.clone();
        self.aniso_project.dirty_to_doc = false;
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_xy_interaction(
        &mut self,
        ui: &mut Ui,
        resp: &egui::Response,
        bounds: Rect,
        pa: &egui::Painter,
        hits: &[(Pos2, &XySample, f64, f64)],
        x_p: usize,
        y_p: usize,
        size: f32,
        th: &Theme,
        out: &mut PlotOut,
    ) {
        let (live_band, done_band) = plots::band(ui, resp, "aniso_xy_band");
        let t_mask = drag_type_filter(ui, resp.id, live_band, done_band);
        if let Some(b) = live_band {
            plots::paint_band(ui, bounds, b, th);
            if let Some(m) = t_mask {
                paint_filter_badge(ui, bounds, b, m, th.dark);
            }
        }
        let hover_pos = ui.input(|i| i.pointer.hover_pos()).filter(|p| bounds.contains(*p));
        let click_t_mask = type_key_filter(ui);
        let nearest = hover_pos.and_then(|hp| {
            hits.iter()
                .filter(|(pos, s, _, _)| click_t_mask.map_or(true, |m| m[s.kind]) && pos.distance(hp) <= 10.0)
                .min_by(|a, b| {
                    let (da, db) = (a.0.distance(hp), b.0.distance(hp));
                    if (da - db).abs() <= 1.5 {
                        a.1.kind.cmp(&b.1.kind).then_with(|| da.total_cmp(&db))
                    } else {
                        da.total_cmp(&db)
                    }
                })
        });
        if let Some((pos, s, xv, yv)) = nearest {
            let txt = format!(
                "{} {} / {}  {}={:.3}  {}={:.3}",
                TYPE_NAMES[s.kind], s.core, s.cube, PARAM_LABELS[x_p], xv, PARAM_LABELS[y_p], yv
            );
            out.hover = Some(txt.clone());
            if ui.input(|i| i.modifiers.alt) {
                plots::label_box_r(pa, bounds, *pos, size + 3.0, txt, th);
            }
        }
        let mods = ui.input(|i| i.modifiers);
        if let Some(b) = done_band {
            let mut next = if mods.ctrl || mods.command || mods.shift {
                self.aniso_project.selected_cubes.clone()
            } else {
                BTreeSet::new()
            };
            for (pos, s, _, _) in hits {
                if b.contains(*pos) && t_mask.map_or(true, |m| m[s.kind]) {
                    next.insert((s.core.clone(), s.cube.clone()));
                }
            }
            self.aniso_project.selected_cubes = next;
            self.sync_doc_selection_immediate();
        } else if resp.clicked() {
            if let Some((_, s, _, _)) = nearest {
                let key = (s.core.clone(), s.cube.clone());
                if mods.ctrl || mods.command {
                    if !self.aniso_project.selected_cubes.remove(&key) {
                        self.aniso_project.selected_cubes.insert(key.clone());
                    }
                } else {
                    self.aniso_project.selected_cubes.clear();
                    self.aniso_project.selected_cubes.insert(key.clone());
                }
                self.aniso_project.core = s.core.clone();
                self.aniso_project.cube = s.cube.clone();
                self.sync_doc_selection_immediate();
            }
        }
    }

    /// Comparison windows: active cube `Specimen details` and multi-core `Anisotropy table`.
    pub(super) fn draw_aniso_windows(&mut self, ctx: &egui::Context) {
        if !self.aniso_project.enabled {
            return;
        }
        let ds_cols = dataset_colors(self.dark);
        if self.aniso_project.show_detail_win {
            let mut open = self.aniso_project.show_detail_win;
            egui::Window::new("Anisotropy specimen details")
                .id(egui::Id::unique("ams_aniso_detail_win"))
                .open(&mut open)
                .resizable(true)
                .default_width(500.0)
                .show(ctx, |ui| {
                    let core = self.aniso_project.core.clone();
                    let cname = self.aniso_project.cube.clone();
                    let cube: Option<Cube> = self
                        .aniso_project
                        .project
                        .as_ref()
                        .and_then(|p| p.cubes.get(&core))
                        .and_then(|m| m.get(&cname))
                        .cloned();
                    let Some(cube) = cube else {
                        ui.weak("Select a subspecimen to inspect.");
                        return;
                    };
                    ui.strong(format!("{core} / {cname}"));
                    ui.separator();
                    let mut axes_by_kind: [Option<[(f64, f64); 3]>; 3] = [None, None, None];
                    egui::Grid::new("ams_aniso_detail_grid")
                        .striped(true)
                        .spacing([12.0, 4.0])
                        .show(ui, |ui| {
                            for h in ["Dataset", "K1 (D/I)", "K2 (D/I)", "K3 (D/I)", "Pj", "T", "L", "F", "Misfit"] {
                                ui.strong(h);
                            }
                            ui.end_row();
                            let shared_geo = self.core_shared_georot(&core);
                            let live_ams = self.live_doc_ams_spec(&core, &cname).or(cube.ams.as_ref());
                            for (kind, (t_opt, o_opt)) in [
                                (&cube.aarm, &cube.aarm_orient),
                                (&cube.airm, &cube.airm_orient),
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                if let Some(t_raw) = t_opt {
                                    let t = self.aniso_project.effective_rem(t_raw);
                                    let rot = rot_for_rem(o_opt.as_ref(), live_ams, shared_geo, self.coord, &self.orient);
                                    let (vals, di) = airm::rem_tensor_params(&t, &rot);
                                    axes_by_kind[kind] = Some(di);
                                    ui.colored_label(ds_cols[kind], TYPE_NAMES[kind]);
                                    for a in 0..3 {
                                        ui.monospace(format!("{:5.1}/{:4.1}", di[a].0, di[a].1));
                                    }
                                    ui.monospace(format!("{:.3}", vals[4]));
                                    ui.monospace(format!("{:+.2}", vals[5]));
                                    ui.monospace(format!("{:.3}", vals[1]));
                                    ui.monospace(format!("{:.3}", vals[2]));
                                    ui.monospace(format!("{:.1}%", t.misfit * 100.0));
                                    ui.end_row();
                                }
                            }
                            if let Some(sp) = live_ams {
                                let rot = rot_for_ams(sp, self.coord, &self.orient);
                                let (_, ax, km) = cube_ams_tensor_end(sp, &rot, self.out_phase);
                                let ph = if self.out_phase { &sp.outphase } else { &sp.inphase };
                                let vol = if sp.volume_cm3 > 0.0 { sp.volume_cm3 } else { REF_VOLUME };
                                let vals = param_values_vol(km, &ax, ph, vol);
                                axes_by_kind[2] = Some(ax.dec_inc);
                                ui.colored_label(ds_cols[2], "AMS");
                                for a in 0..3 {
                                    ui.monospace(format!("{:5.1}/{:4.1}", ax.dec_inc[a].0, ax.dec_inc[a].1));
                                }
                                ui.monospace(format!("{:.3}", vals[4]));
                                ui.monospace(format!("{:+.2}", vals[5]));
                                ui.monospace(format!("{:.3}", vals[1]));
                                ui.monospace(format!("{:.3}", vals[2]));
                                ui.monospace("—");
                                ui.end_row();
                            }
                        });
                    ui.separator();
                    ui.strong("Pairwise axis angles (°)");
                    for (i, j) in [(0, 1), (0, 2), (1, 2)] {
                        if let (Some(a), Some(b)) = (axes_by_kind[i], axes_by_kind[j]) {
                            ui.monospace(format!(
                                "{} ↔ {}:  ∠K1 {:4.1}°   ∠K2 {:4.1}°   ∠K3 {:4.1}°",
                                TYPE_NAMES[i],
                                TYPE_NAMES[j],
                                axis_angle_deg(a[0], b[0]),
                                axis_angle_deg(a[1], b[1]),
                                axis_angle_deg(a[2], b[2]),
                            ));
                        }
                    }
                });
            self.aniso_project.show_detail_win = open;
        }

        if self.aniso_project.show_table_win {
            let mut open = self.aniso_project.show_table_win;
            let mut export = false;
            let samples = self.project_xy_samples();
            egui::Window::new("Anisotropy comparison table")
                .id(egui::Id::unique("ams_aniso_table_win"))
                .open(&mut open)
                .resizable(true)
                .default_size(Vec2::new(820.0, 320.0))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(format!("Rows (n={})", samples.len()));
                        if ui.button("Save CSV…").clicked() {
                            export = true;
                        }
                    });
                    ui.separator();
                    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                        egui::Grid::new("ams_aniso_cmp_table")
                            .striped(true)
                            .spacing([12.0, 3.0])
                            .show(ui, |ui| {
                                for h in ["Core", "Cube", "Type", "Mean", "Pj", "T", "L", "F", "K1 D/I", "K2 D/I", "K3 D/I"] {
                                    ui.strong(h);
                                }
                                ui.end_row();
                                for s in &samples {
                                    ui.label(&s.core);
                                    ui.label(&s.cube);
                                    ui.colored_label(ds_cols[s.kind], TYPE_NAMES[s.kind]);
                                    ui.monospace(format!("{:.3e}", s.mean_val));
                                    ui.monospace(format!("{:.3}", s.vals[4]));
                                    ui.monospace(format!("{:+.2}", s.vals[5]));
                                    ui.monospace(format!("{:.3}", s.vals[1]));
                                    ui.monospace(format!("{:.3}", s.vals[2]));
                                    for a in 0..3 {
                                        ui.monospace(format!(
                                            "{:5.1}/{:4.1}",
                                            s.vals[12 + 2 * a],
                                            s.vals[13 + 2 * a]
                                        ));
                                    }
                                    ui.end_row();
                                }
                            });
                    });
                });
            self.aniso_project.show_table_win = open;
            if export {
                self.export_aniso_table_csv();
            }
        }
    }

    pub(super) fn export_aniso_table_csv(&mut self) {
        let samples = self.project_xy_samples();
        let Some(path) = fdialog::FileDialog::new()
            .set_title("Export anisotropy comparison table")
            .set_file_name("anisotropy_comparison.csv")
            .add_filter("CSV", &["csv"])
            .save_file()
        else {
            return;
        };
        let mut csv = String::from("core,cube,type,mean,L,F,P,Pj,T,K1_dec,K1_inc,K2_dec,K2_inc,K3_dec,K3_inc\n");
        for s in samples {
            csv.push_str(&format!(
                "{},{},{},{:.6e},{:.4},{:.4},{:.4},{:.4},{:.4},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2}\n",
                s.core,
                s.cube,
                TYPE_NAMES[s.kind],
                s.mean_val,
                s.vals[1],
                s.vals[2],
                s.vals[3],
                s.vals[4],
                s.vals[5],
                s.vals[12],
                s.vals[13],
                s.vals[14],
                s.vals[15],
                s.vals[16],
                s.vals[17],
            ));
        }
        if let Err(e) = std::fs::write(&path, csv) {
            self.aniso_project.message = format!("{}: {e}", path.display());
        }
    }

    /// Status bar cells when in multi-fabric anisotropy project mode.
    pub(super) fn project_status_cells(&self) -> Vec<(String, Color32, f32)> {
        let Some(p) = &self.aniso_project.project else {
            return Vec::new();
        };
        let cores_n = self.aniso_project.core_list().len();
        let (mut n_aarm, mut n_airm, mut n_ams) = (0usize, 0usize, 0usize);
        for core in &self.aniso_project.selected_cores {
            if let Some(m) = p.cubes.get(core) {
                for c in m.values() {
                    if c.aarm.is_some() { n_aarm += 1; }
                    if c.airm.is_some() { n_airm += 1; }
                    if c.ams.is_some() { n_ams += 1; }
                }
            }
        }
        let n_sel = self.aniso_project.selected_cubes.len();
        let pname = p.path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let phase = if self.out_phase { "Out-of-phase" } else { "In-phase" };
        let coord = match self.coord {
            CoordSys::Specimen => "SPEC",
            CoordSys::Geographic => "GEO",
            CoordSys::Paleo => "PALEO",
            CoordSys::Tectonic => "TECTO",
        };
        vec![
            (format!("Cores (n={cores_n})"), Color32::from_rgb(255, 190, 245), 0.0),
            (format!("AARM (n={n_aarm})"), Color32::from_rgb(255, 178, 130), 0.0),
            (format!("AIRM (n={n_airm})"), Color32::from_rgb(110, 220, 250), 0.0),
            (format!("AMS (n={n_ams})"), Color32::from_rgb(210, 175, 255), 0.0),
            (format!("NSel = {n_sel}"), Color32::from_rgb(255, 245, 90), 0.0),
            (coord.to_string(), Color32::from_rgb(110, 240, 245), 1.0),
            (pname, Color32::from_rgb(140, 245, 140), 1.0),
            (phase.to_string(), Color32::from_rgb(60, 170, 235), 1.0),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::aniso_project::{AnisoProject, Link};
    use ams_core::tensor::mat_vec;

    fn write_jr6(path: &std::path::Path, cube: &str) {
        let mut text = String::new();
        let k_true = [[3.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 1.0]];
        for pos in 1..=18u32 {
            let h = airm::position_dir(pos).unwrap();
            let m = mat_vec(&k_true, h);
            text.push_str(&format!(
                "{cube} U{pos} {:.4} {:.4} {:.4} -2 0 0\n",
                m[0],
                m[1],
                m[2]
            ));
        }
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn project_mode_renders_all_panes_popout_and_toggles_in_dark_and_light() {
        let dir = std::env::temp_dir().join(format!(
            "ams-merge-ui-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let aarm = dir.join("ER001_AARM_use.jr6");
        let airm = dir.join("ER001_AIRM_use.jr6");
        write_jr6(&aarm, "B12");
        write_jr6(&airm, "B12");
        let proj = AnisoProject::load(
            dir.join("ER_anisotropy_rockmag_dependancy.json"),
            vec![
                Link { core: "ER001".into(), kind: Kind::Aarm, path: aarm },
                Link { core: "ER001".into(), kind: Kind::Airm, path: airm },
            ],
        )
        .unwrap();

        let ctx = egui::Context::default();
        let mut app = App::create(&ctx, None);
        app.set = None;
        app.sd = Default::default();
        app.aniso_project.activate(proj);
        app.aniso_project.planes[0][2] = true; // mean AARM K1-K2 plane
        app.aniso_project.show_detail_win = true;
        app.aniso_project.show_table_win = true;
        assert!(app.aniso_project.has_a_mode());

        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
        for dark in [true, false] {
            app.set_global_theme(&ctx, dark);
            let mut texts = Vec::new();
            for _ in 0..2 {
                let mut out = ctx.run_ui(
                    egui::RawInput { screen_rect: Some(screen), ..Default::default() },
                    |ui| { app.ui_tab(ui); },
                );
                out.textures_delta.clear();
                texts = out.shapes.iter().filter_map(|s| match &s.shape {
                    Shape::Text(t) => Some(t.galley.job.text.clone()),
                    _ => None,
                }).collect();
            }
            assert!(texts.iter().any(|t| t == "AARM"), "multi-fabric bar must show AARM");
            assert!(texts.iter().any(|t| t == "AIRM"), "multi-fabric bar must show AIRM");
            assert!(texts.iter().any(|t| t == "A-mode (12 pos)"), "multi-fabric bar must show A-mode toggle");
            let expected_cores = format!("Cores (n={})", app.aniso_project.core_list().len());
            assert!(
                app.aniso_project.core_list().iter().any(|c| c == "ER001"),
                "core_list must include project core ER001"
            );
            assert!(
                texts.iter().any(|t| t == &expected_cores),
                "status bar must show {expected_cores}"
            );
            assert!(texts.iter().any(|t| t == "Anisotropy specimen details"), "details window must render");
            assert!(texts.iter().any(|t| t == "Anisotropy comparison table"), "comparison table must render");
            assert!(!texts.iter().any(|t| t == "ARM view"), "legacy split ARM view toggle must be hidden in project mode");
        }

        // Toggle polar on bottom-right pane & render a popped-out stereonet viewport.
        app.panes[2].polar = true;
        let mut out_pol = ctx.run_ui(
            egui::RawInput { screen_rect: Some(screen), ..Default::default() },
            |ui| { app.ui_tab(ui); },
        );
        out_pol.textures_delta.clear();

        app.aniso_project.a_mode = true;
        app.aniso_project.selected_cubes.insert(("ER001".into(), "B12".into()));
        app.popped.push((super::super::pane_layout::PaneId::Stereo, None));
        app.pane_settings[0] = true;
        let mut pop_texts = Vec::new();
        let mut pop_shapes_check = Vec::new();
        for _ in 0..2 {
            let mut out_pop = ctx.run_ui(
                egui::RawInput { screen_rect: Some(screen), ..Default::default() },
                |ui| {
                    let _ = app.render_popout_viewport(ui, super::super::pane_layout::PaneId::Stereo, &ctx);
                },
            );
            out_pop.textures_delta.clear();
            pop_texts = out_pop.shapes.iter().filter_map(|s| match &s.shape {
                Shape::Text(t) => Some(t.galley.job.text.clone()),
                _ => None,
            }).collect();
            pop_shapes_check = out_pop.shapes;
        }
        assert!(pop_texts.iter().any(|t| t.starts_with("AARM")), "popped-out stereonet must draw AARM overlay");
        assert!(pop_texts.iter().any(|t| t.starts_with("AIRM")), "popped-out stereonet must draw AIRM overlay");
        assert!(pop_texts.iter().any(|t| t == "AMS"), "stereonet popup must expose AMS row");
        assert!(pop_texts.iter().any(|t| t == "K2–K3"), "stereonet popup must expose principal planes");

        // Verify top-left dataset legend does not overlap bottom-left K1/K2/K3 legend.
        let mut ds_rect: Option<Rect> = None;
        let mut k_rects: Vec<Rect> = Vec::new();
        for s in &pop_shapes_check {
            if let Shape::Text(t) = &s.shape {
                let txt = t.galley.job.text.as_str();
                if txt == "AARM  key 1" {
                    ds_rect = Some(t.visual_bounding_rect());
                } else if matches!(txt, "K1" | "K2" | "K3") {
                    k_rects.push(t.visual_bounding_rect());
                }
            }
        }
        let dr = ds_rect.expect("AARM  key 1 legend must be drawn");
        for kr in &k_rects {
            assert!(!dr.intersects(*kr), "dataset legend {dr:?} must not overlap K legend {kr:?}");
        }
    }

    #[test]
    fn drag_select_keys_1_2_3_filter_aarm_airm_ams_on_stereo_and_xy() {
        let dir = std::env::temp_dir().join(format!(
            "ams-drag-123-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let aarm = dir.join("ER001_AARM_use.jr6");
        let airm = dir.join("ER001_AIRM_use.jr6");
        write_jr6(&aarm, "C_AARM");
        write_jr6(&airm, "C_AIRM");
        let mut proj = AnisoProject::load(
            dir.join("ER_anisotropy_rockmag_dependancy.json"),
            vec![
                Link { core: "ER001".into(), kind: Kind::Aarm, path: aarm },
                Link { core: "ER001".into(), kind: Kind::Airm, path: airm },
            ],
        )
        .unwrap();
        // Add an AMS-only cube in the same core.
        let sp = ams_core::ams::Specimen {
            name: "C_AMS".into(),
            field_am: 200.0,
            freq_hz: 976.0,
            instrument: "MFK".into(),
            volume_cm3: 10.0,
            orient: None,
            georot: None,
            inphase: ams_core::ams::Phase {
                km: 1.0e-3,
                sd: [0.0; 3],
                tensor: [[1.2e-3, 0.0, 0.0], [0.0, 1.0e-3, 0.0], [0.0, 0.0, 0.8e-3]],
                ftest: [0.0; 3],
                conf: [0.0; 3],
            },
            outphase: ams_core::ams::Phase {
                km: 0.0,
                sd: [0.0; 3],
                tensor: [[0.0; 3]; 3],
                ftest: [0.0; 3],
                conf: [0.0; 3],
            },
        };
        proj.cubes
            .entry("ER001".into())
            .or_default()
            .entry("C_AMS".into())
            .or_default()
            .ams = Some(sp);

        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 500.0));
        let p0 = Pos2::new(70.0, 30.0);
        let p1 = Pos2::new(560.0, 450.0);

        let run_drag_keys = |keys: &[Key], mode: u8| -> BTreeSet<(String, String)> {
            // mode: 0 = stereonet, 1 = xy scatter, 2 = polar
            let ctx = egui::Context::default();
            let mut app = App::create(&ctx, None);
            app.set = None;
            app.sd = Default::default();
            app.aniso_project.activate(proj.clone());
            app.aniso_project.show = [true; 3];
            let th = app.theme();
            let mut t = 0.0;
            for step in 0..4 {
                t += 0.05;
                let mut events = Vec::new();
                for &k in keys {
                    events.push(egui::Event::Key {
                        key: k,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                match step {
                    0 => events.push(egui::Event::PointerMoved(p0)),
                    1 => {
                        events.push(egui::Event::PointerMoved(p0));
                        events.push(egui::Event::PointerButton {
                            pos: p0,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        });
                    }
                    2 => events.push(egui::Event::PointerMoved(p1)),
                    _ => {
                        events.push(egui::Event::PointerMoved(p1));
                        events.push(egui::Event::PointerButton {
                            pos: p1,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        });
                    }
                }
                let input = egui::RawInput {
                    screen_rect: Some(rect),
                    time: Some(t),
                    focused: true,
                    events,
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| match mode {
                    0 => {
                        let o = StereoOpts {
                            show: [true; 3],
                            size: 5.0,
                            data: true,
                            caption: false,
                            legend: false,
                            connect: false,
                            foliation: false,
                            planes: vec![],
                            k1_class: None,
                            swir5: None,
                        };
                        let _ = app.paint_project_stereo(ui, rect, &[], o, &th, "SPEC");
                    }
                    1 => {
                        let mut cfg = PaneCfg::default_for(1, false);
                        cfg.x = crate::plots::AxisCfg::new(5); // T
                        cfg.y = crate::plots::AxisCfg::new(4); // Pj
                        let _ = app.paint_project_xy(ui, 0, rect, &cfg, &th);
                    }
                    _ => {
                        let mut cfg = PaneCfg::default_for(3, false);
                        cfg.polar = true;
                        let _ = app.paint_project_xy(ui, 2, rect, &cfg, &th);
                    }
                });
                out.textures_delta.clear();
            }
            app.aniso_project.selected_cubes
        };

        for mode in [0u8, 1, 2] {
            let label = match mode {
                0 => "stereonet",
                1 => "xy scatter",
                _ => "polar",
            };
            assert_eq!(
                run_drag_keys(&[Key::Num1], mode),
                [("ER001".to_string(), "C_AARM".to_string())].into_iter().collect(),
                "{label} key 1"
            );
            assert_eq!(
                run_drag_keys(&[Key::Num2], mode),
                [("ER001".to_string(), "C_AIRM".to_string())].into_iter().collect(),
                "{label} key 2"
            );
            assert_eq!(
                run_drag_keys(&[Key::Num3], mode),
                [("ER001".to_string(), "C_AMS".to_string())].into_iter().collect(),
                "{label} key 3"
            );
            assert_eq!(
                run_drag_keys(&[Key::Num1, Key::Num2], mode),
                [
                    ("ER001".to_string(), "C_AARM".to_string()),
                    ("ER001".to_string(), "C_AIRM".to_string()),
                ]
                .into_iter()
                .collect(),
                "{label} keys 1+2"
            );
            assert_eq!(
                run_drag_keys(&[Key::Num1, Key::Num3], mode),
                [
                    ("ER001".to_string(), "C_AARM".to_string()),
                    ("ER001".to_string(), "C_AMS".to_string()),
                ]
                .into_iter()
                .collect(),
                "{label} keys 1+3"
            );
            assert_eq!(
                run_drag_keys(&[Key::Num2, Key::Num3], mode),
                [
                    ("ER001".to_string(), "C_AIRM".to_string()),
                    ("ER001".to_string(), "C_AMS".to_string()),
                ]
                .into_iter()
                .collect(),
                "{label} keys 2+3"
            );
            assert_eq!(
                run_drag_keys(&[], mode).len(),
                3,
                "{label} unfiltered drag should select all 3 cubes"
            );
        }
    }

    #[test]
    fn ctrl_scroll_zooms_middle_drag_pans_and_only_left_right_drag_select() {
        let dir = std::env::temp_dir().join(format!(
            "ams-zoom-pan-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let aarm = dir.join("ER001_AARM_use.jr6");
        let airm = dir.join("ER001_AIRM_use.jr6");
        write_jr6(&aarm, "C_AARM");
        write_jr6(&airm, "C_AIRM");
        let mut proj = AnisoProject::load(
            dir.join("ER_anisotropy_rockmag_dependancy.json"),
            vec![
                Link { core: "ER001".into(), kind: Kind::Aarm, path: aarm },
                Link { core: "ER001".into(), kind: Kind::Airm, path: airm },
            ],
        )
        .unwrap();
        proj.cubes
            .entry("ER001".into())
            .or_default()
            .entry("C_AMS".into())
            .or_default()
            .ams = Some(ams_core::ams::Specimen {
                name: "C_AMS".into(),
                field_am: 200.0,
                freq_hz: 976.0,
                instrument: "MFK".into(),
                volume_cm3: 10.0,
                orient: None,
                georot: None,
                inphase: ams_core::ams::Phase {
                    km: 1.0e-3,
                    sd: [0.0; 3],
                    tensor: [[1.2e-3, 0.0, 0.0], [0.0, 1.0e-3, 0.0], [0.0, 0.0, 0.8e-3]],
                    ftest: [0.0; 3],
                    conf: [0.0; 3],
                },
                outphase: ams_core::ams::Phase {
                    km: 0.0,
                    sd: [0.0; 3],
                    tensor: [[0.0; 3]; 3],
                    ftest: [0.0; 3],
                    conf: [0.0; 3],
                },
            });

        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 500.0));
        let center = rect.center();
        let p0 = Pos2::new(70.0, 30.0);
        let p1 = Pos2::new(560.0, 450.0);

        for is_stereo in [true, false] {
            let label = if is_stereo { "stereonet" } else { "xy scatter" };
            let ctx = egui::Context::default();
            let mut app = App::create(&ctx, None);
            app.set = None;
            app.sd = Default::default();
            app.aniso_project.activate(proj.clone());
            app.aniso_project.show = [true; 3];
            let th = app.theme();
            let mut t = 0.0;

            let mut step = |app: &mut App, events: Vec<egui::Event>| {
                t += 0.05;
                let input = egui::RawInput {
                    screen_rect: Some(rect),
                    time: Some(t),
                    focused: true,
                    events,
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    if is_stereo {
                        let o = StereoOpts {
                            show: [true; 3],
                            size: 5.0,
                            data: true,
                            caption: false,
                            legend: false,
                            connect: false,
                            foliation: false,
                            planes: vec![],
                            k1_class: None,
                            swir5: None,
                        };
                        let _ = app.paint_project_stereo(ui, rect, &[], o, &th, "SPEC");
                    } else {
                        let mut cfg = PaneCfg::default_for(1, false);
                        cfg.x = crate::plots::AxisCfg::new(5);
                        cfg.y = crate::plots::AxisCfg::new(4);
                        let _ = app.paint_project_xy(ui, 0, rect, &cfg, &th);
                    }
                });
                out.textures_delta.clear();
            };

            // 1. Plain scroll wheel (without Ctrl) must NOT zoom.
            step(&mut app, vec![egui::Event::PointerMoved(center)]);
            step(&mut app, vec![
                egui::Event::PointerMoved(center),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: Vec2::new(0.0, 2.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            if is_stereo {
                assert!(!app.st_view.is_zoomed(), "{label}: plain scroll must not zoom");
            } else {
                assert!(!app.views[0].is_zoomed(), "{label}: plain scroll must not zoom");
            }

            // 2. Ctrl + scroll wheel MUST zoom.
            step(&mut app, vec![
                egui::Event::PointerMoved(center),
                egui::Event::ModifiersChanged(egui::Modifiers::CTRL),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: Vec2::new(0.0, 2.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: egui::Modifiers::CTRL,
                },
            ]);
            step(&mut app, vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)]);
            if is_stereo {
                assert!(app.st_view.is_zoomed(), "{label}: Ctrl+scroll must zoom");
            } else {
                assert!(app.views[0].is_zoomed(), "{label}: Ctrl+scroll must zoom");
            }

            // 3. Reset views, pre-select one cube, then middle-mouse drag: must pan AND preserve selection.
            app.st_view.reset();
            app.views[0].reset();
            let sentinel: BTreeSet<(String, String)> =
                [("ER001".to_string(), "C_AARM".to_string())].into_iter().collect();
            app.aniso_project.selected_cubes = sentinel.clone();

            step(&mut app, vec![egui::Event::PointerMoved(p0)]);
            step(&mut app, vec![
                egui::Event::PointerMoved(p0),
                egui::Event::PointerButton {
                    pos: p0,
                    button: egui::PointerButton::Middle,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            step(&mut app, vec![egui::Event::PointerMoved(Pos2::new(p0.x + 80.0, p0.y + 60.0))]);
            step(&mut app, vec![egui::Event::PointerMoved(p1)]);
            step(&mut app, vec![
                egui::Event::PointerMoved(p1),
                egui::Event::PointerButton {
                    pos: p1,
                    button: egui::PointerButton::Middle,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            if is_stereo {
                assert_ne!(app.st_view.off, Vec2::ZERO, "{label}: middle-drag must pan at 1x");
            } else {
                assert!(
                    app.views[0].x != (0.0, 1.0) || app.views[0].y != (0.0, 1.0),
                    "{label}: middle-drag must pan at 1x"
                );
            }
            assert_eq!(
                app.aniso_project.selected_cubes, sentinel,
                "{label}: middle-drag must never alter selection"
            );

            // 4. Right-click drag selects markers (and respects held key 2 for AIRM).
            app.st_view.reset();
            app.views[0].reset();
            app.aniso_project.selected_cubes.clear();
            let ev_k2 = |pressed: bool| egui::Event::Key {
                key: Key::Num2,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            step(&mut app, vec![ev_k2(true), egui::Event::PointerMoved(p0)]);
            step(&mut app, vec![
                ev_k2(true),
                egui::Event::PointerMoved(p0),
                egui::Event::PointerButton {
                    pos: p0,
                    button: egui::PointerButton::Secondary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            step(&mut app, vec![ev_k2(true), egui::Event::PointerMoved(p1)]);
            step(&mut app, vec![
                ev_k2(true),
                egui::Event::PointerMoved(p1),
                egui::Event::PointerButton {
                    pos: p1,
                    button: egui::PointerButton::Secondary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            step(&mut app, vec![ev_k2(false)]);
            assert_eq!(
                app.aniso_project.selected_cubes,
                [("ER001".to_string(), "C_AIRM".to_string())].into_iter().collect(),
                "{label}: right-click drag with key 2 must select AIRM only"
            );
        }
    }

    #[test]
    fn spec_geo_switch_rotates_all_fabric_types_via_depjson_and_z_order_is_planes_ams_airm_aarm() {
        let dir = std::env::temp_dir().join(format!(
            "ams-geo-zorder-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let ph = ams_core::ams::Phase {
            km: 1.0e-3,
            sd: [0.0; 3],
            tensor: ams_core::tensor::sym(1.4e-3, 1.0e-3, 0.7e-3, 0.0, 0.0, 0.0),
            ftest: [10.0, 5.0, 5.0],
            conf: [0.0; 3],
        };
        let ams_path = dir.join("ER001_AMS.ams");
        let bytes = ams_core::ams::build_record("ER001_B12", &ph, &ph, 200.0, 976.0);
        std::fs::write(&ams_path, bytes).unwrap();
        let setup = ams_core::core::CoreSetup {
            dip_dir: 120.0,
            plunge: 45.0,
            offset: 30.0,
            ..Default::default()
        };
        ams_core::depjson::write(&ams_path, &[("ER001_B12".to_string(), Some(setup))]).unwrap();

        let aarm_path = dir.join("ER001_AARM_use.jr6");
        let airm_path = dir.join("ER001_AIRM_use.jr6");
        // Write B12 (has AMS match) and B13 (AARM-only cube inheriting core's GeoRot::Core).
        let mut aarm_txt = String::new();
        let mut airm_txt = String::new();
        let k_aarm = [[3.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 1.0]];
        let k_airm = [[2.5, 0.0, 0.0], [0.0, 1.8, 0.0], [0.0, 0.0, 1.0]];
        for pos in 1..=18u32 {
            let h = airm::position_dir(pos).unwrap();
            let m1 = mat_vec(&k_aarm, h);
            aarm_txt.push_str(&format!("B12 U{pos} {:.4} {:.4} {:.4} -2 0 0\n", m1[0], m1[1], m1[2]));
            aarm_txt.push_str(&format!("B13 U{pos} {:.4} {:.4} {:.4} -2 0 0\n", m1[0], m1[1], m1[2]));
            let m2 = mat_vec(&k_airm, h);
            airm_txt.push_str(&format!("B12 U{pos} {:.4} {:.4} {:.4} -2 0 0\n", m2[0], m2[1], m2[2]));
        }
        std::fs::write(&aarm_path, aarm_txt).unwrap();
        std::fs::write(&airm_path, airm_txt).unwrap();

        let proj = AnisoProject::load(
            dir.join("ER_anisotropy_rockmag_dependancy.json"),
            vec![
                Link { core: "ER001".into(), kind: Kind::Ams, path: ams_path.clone() },
                Link { core: "ER001".into(), kind: Kind::Aarm, path: aarm_path },
                Link { core: "ER001".into(), kind: Kind::Airm, path: airm_path },
            ],
        )
        .unwrap();

        // 1. Dependency-JSON drill-core GeoRot MUST be populated on loaded project AMS specimens.
        let b12 = proj.cubes.get("ER001").unwrap().get("B12").unwrap();
        assert!(
            matches!(b12.ams.as_ref().and_then(|s| s.georot), Some(ams_core::georot::GeoRot::Core(_))),
            "AnisoProject::load must attach GeoRot::Core from dependency JSON"
        );

        let ctx = egui::Context::default();
        let mut app = App::create(&ctx, None);
        app.set = None;
        app.sd = Default::default();
        app.show_k = [true; 3];
        app.aniso_project.activate(proj);
        app.aniso_project.hidden = [[false; 3]; 3];
        app.aniso_project.show = [true; 3];
        app.aniso_project.planes[0][2] = true; // mean AARM K1-K2 plane
        app.sync_aniso_project_doc(&ctx);
        assert_eq!(app.coord, CoordSys::Geographic, "oriented project must default to Geographic coordinates");
        let th = app.theme();
        let ds_cols = dataset_colors(th.dark);
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 500.0));

        // Helper: collect marker centers for a stereonet frame.
        let run_stereo = |app: &mut App, cs: CoordSys| -> (Vec<egui::epaint::ClippedShape>, Vec<Pos2>, Vec<Pos2>, Vec<Pos2>) {
            app.set_coord(cs);
            app.refresh();
            let pts = app.points();
            let cs_lbl = if cs == CoordSys::Geographic { "GEO" } else { "SPEC" };
            let mut out = ctx.run_ui(
                egui::RawInput { screen_rect: Some(rect), ..Default::default() },
                |ui| {
                    let o = StereoOpts {
                        show: [true; 3],
                        size: 5.0,
                        data: true,
                        caption: false,
                        legend: false,
                        connect: false,
                        foliation: false,
                        planes: vec![plots::PlaneDraw {
                            dip_dir: 45.0,
                            dip: 35.0,
                            color: Color32::from_rgb(20, 200, 120),
                            name: "Vein 1".into(),
                            show_label: false,
                        }],
                        k1_class: None,
                        swir5: None,
                    };
                    let _ = app.paint_project_stereo(ui, rect, &pts, o, &th, cs_lbl);
                },
            );
            out.textures_delta.clear();
            let mut ams_c = Vec::new();
            let mut airm_c = Vec::new();
            let mut aarm_c = Vec::new();
            for s in &out.shapes {
                match &s.shape {
                    Shape::Circle(c)
                        if c.radius >= 3.0
                            && c.radius <= 12.0
                            && c.fill == STEREO_SHADES[1][2]
                            && (c.center.x < rect.max.x - 25.0 || c.center.y < rect.max.y - 25.0) =>
                    {
                        airm_c.push(c.center);
                    }
                    Shape::Rect(r) if r.rect.width() >= 5.0 && r.rect.width() <= 24.0 && r.fill == STEREO_SHADES[0][0] => {
                        aarm_c.push(r.rect.center());
                    }
                    Shape::Rect(r) if r.rect.width() >= 5.0 && r.rect.width() <= 24.0 && r.fill == STEREO_SHADES[2][0] => {
                        ams_c.push(r.rect.center());
                    }
                    _ => {}
                }
            }
            (out.shapes, ams_c, airm_c, aarm_c)
        };

        let (shapes_spec, _, airm_spec, _) = run_stereo(&mut app, CoordSys::Specimen);
        let (shapes_geo, _, airm_geo, _) = run_stereo(&mut app, CoordSys::Geographic);

        // 2. Switching SPEC -> GEO MUST rotate ALL three fabric types (AMS, AIRM, and AARM including AARM-only B13).
        let cube_b12 = app.aniso_project.project.as_ref().unwrap().cubes["ER001"]["B12"].clone();
        let cube_b13 = app.aniso_project.project.as_ref().unwrap().cubes["ER001"]["B13"].clone();
        let shared_geo = app.core_shared_georot("ER001");
        assert!(shared_geo.is_some());
        for (name, t_raw, jo, ams_sp) in [
            ("B12 AARM", cube_b12.aarm.as_ref().unwrap(), cube_b12.aarm_orient.as_ref(), cube_b12.ams.as_ref()),
            ("B12 AIRM", cube_b12.airm.as_ref().unwrap(), cube_b12.airm_orient.as_ref(), cube_b12.ams.as_ref()),
            ("B13 AARM-only", cube_b13.aarm.as_ref().unwrap(), cube_b13.aarm_orient.as_ref(), None),
        ] {
            let r_spec = rot_for_rem(jo, ams_sp, shared_geo, CoordSys::Specimen, &app.orient);
            let r_geo = rot_for_rem(jo, ams_sp, shared_geo, CoordSys::Geographic, &app.orient);
            let di_s = airm::tensor_di(t_raw, &r_spec);
            let di_g = airm::tensor_di(t_raw, &r_geo);
            assert!(
                axis_angle_deg(di_s[0], di_g[0]) > 5.0,
                "{name} K1 must rotate between SPEC ({:?}) and GEO ({:?})",
                di_s[0],
                di_g[0]
            );
        }
        assert!(!airm_spec.is_empty() && !airm_geo.is_empty());
        assert!(
            airm_spec[0].distance(airm_geo[0]) > 10.0,
            "AIRM stereonet markers must move between SPEC ({:?}) and GEO ({:?})",
            airm_spec[0],
            airm_geo[0]
        );

        // 3. Stereonet Z-order: Vein/mean planes < AMS (brightest RGB + black) < AIRM (darker RGB + thicker black) < AARM (darkest RGB + white).
        let mut last_plane_idx: Option<usize> = None;
        let mut first_ams_idx: Option<usize> = None;
        let mut first_airm_idx: Option<usize> = None;
        let mut last_airm_idx: Option<usize> = None;
        let mut last_aarm_idx: Option<usize> = None;
        let vein_col = Color32::from_rgb(20, 200, 120).gamma_multiply(0.9);
        let mean_col = STEREO_SHADES[0][2].gamma_multiply(0.85);
        let black = Color32::from_rgb(10, 10, 12);
        let mut airm_thick_black_outline = false;
        let mut aarm_white_outline = false;
        for (idx, s) in shapes_spec.iter().enumerate() {
            match &s.shape {
                Shape::Path(p)
                    if p.stroke.color == egui::epaint::ColorMode::Solid(vein_col)
                        || p.stroke.color == egui::epaint::ColorMode::Solid(mean_col) =>
                {
                    last_plane_idx = Some(idx);
                }
                Shape::Circle(c)
                    if c.radius >= 3.0
                        && c.radius <= 12.0
                        && (c.center.x > 135.0 || c.center.y > 85.0)
                        && (c.center.x < rect.max.x - 25.0 || c.center.y < rect.max.y - 25.0) =>
                {
                    if c.fill == STEREO_SHADES[2][2] {
                        first_ams_idx.get_or_insert(idx);
                    } else if c.fill == STEREO_SHADES[1][2] {
                        first_airm_idx.get_or_insert(idx);
                        last_airm_idx = Some(idx);
                    } else if c.fill == STEREO_SHADES[0][2] {
                        last_aarm_idx = Some(idx);
                    } else if c.fill == Color32::TRANSPARENT && c.stroke.color == Color32::BLACK && c.stroke.width >= 1.7 {
                        airm_thick_black_outline = true;
                    } else if c.fill == Color32::TRANSPARENT && c.stroke.color == Color32::WHITE {
                        aarm_white_outline = true;
                    }
                }
                _ => {}
            }
        }
        assert!(airm_thick_black_outline, "AIRM stereonet markers must have thicker black outline");
        assert!(aarm_white_outline, "AARM stereonet markers must have white outline");
        let lp = last_plane_idx.expect("vein/mean plane path must be drawn");
        let fa_ams = first_ams_idx.expect("AMS K3 brightest blue circle must be drawn before AIRM");
        let fa_airm = first_airm_idx.expect("AIRM K3 darker blue circle must be drawn");
        let la_airm = last_airm_idx.expect("AIRM K3 darker blue circle must be drawn");
        let la_aarm = last_aarm_idx.expect("AARM K3 darkest blue circle must be drawn after AIRM");
        assert!(lp < fa_ams, "planes ({lp}) must be behind AMS ({fa_ams})");
        assert!(fa_ams < fa_airm, "AMS ({fa_ams}) must be behind AIRM ({fa_airm})");
        assert!(la_airm < la_aarm, "AIRM ({la_airm}) must be behind AARM ({la_aarm})");
        let _ = shapes_geo;

        // 4. XY Scatter AND Polar Z-order: AMS (violet circle) < AIRM (infilled sky triangle) < AARM (infilled orange square), all black-outlined.
        for (k, polar) in [(0usize, false), (2usize, true)] {
            let mut cfg = PaneCfg::default_for(k + 1, false);
            cfg.polar = polar;
            cfg.x = crate::plots::AxisCfg::new(5);
            cfg.y = crate::plots::AxisCfg::new(4);
            let mut out = ctx.run_ui(
                egui::RawInput { screen_rect: Some(rect), ..Default::default() },
                |ui| {
                    let _ = app.paint_project_xy(ui, k, rect, &cfg, &th);
                },
            );
            out.textures_delta.clear();
            let mut i_ams = None;
            let mut i_airm = None;
            let mut i_aarm = None;
            let mut rect_black_outline = false;
            for (idx, s) in out.shapes.iter().enumerate() {
                match &s.shape {
                    Shape::Circle(c) if c.fill == ds_cols[2] && c.radius >= 4.0 => i_ams = Some(idx),
                    Shape::Path(p)
                        if p.fill == ds_cols[1]
                            && p.stroke.color == egui::epaint::ColorMode::Solid(black) =>
                    {
                        i_airm = Some(idx);
                    }
                    Shape::Rect(r) if r.fill == ds_cols[0] => i_aarm = Some(idx),
                    Shape::Rect(r)
                        if r.fill == Color32::TRANSPARENT && r.stroke.color == black =>
                    {
                        rect_black_outline = true;
                    }
                    _ => {}
                }
            }
            let (ia, ii, ir) = (
                i_ams.expect("AMS circle drawn"),
                i_airm.expect("AIRM infilled black-outlined triangle drawn"),
                i_aarm.expect("AARM infilled square drawn"),
            );
            let mode = if polar { "polar" } else { "xy scatter" };
            assert!(rect_black_outline, "{mode}: AARM square must have a black outline");
            assert!(ia < ii && ii < ir, "{mode}: expected AMS ({ia}) < AIRM ({ii}) < AARM ({ir})");
        }

        // 5. Kmean vs Phase_Angle* must plot AMS-only markers and NOT show "No finite values for selected axes".
        let mut cfg_pa = PaneCfg::default_for(1, false);
        cfg_pa.x = crate::plots::AxisCfg::new(0); // Kmean
        cfg_pa.y = crate::plots::AxisCfg::new(ams_core::params::PHASE_ANGLE);
        let mut out_pa = ctx.run_ui(
            egui::RawInput { screen_rect: Some(rect), ..Default::default() },
            |ui| {
                let _ = app.paint_project_xy(ui, 0, rect, &cfg_pa, &th);
            },
        );
        out_pa.textures_delta.clear();
        let pa_texts: Vec<String> = out_pa
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some(t.galley.job.text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            !pa_texts.iter().any(|t| t.contains("No finite values")),
            "Kmean vs Phase_Angle* must plot AMS markers, got texts={pa_texts:?}"
        );
        assert!(
            pa_texts.iter().any(|t| t.starts_with("AMS")),
            "Kmean vs Phase_Angle* legend must include AMS"
        );
        assert!(
            !pa_texts.iter().any(|t| t.starts_with("AARM") || t.starts_with("AIRM")),
            "Kmean vs Phase_Angle* legend must exclude remanence-only AARM/AIRM"
        );
        assert!(
            pa_texts.iter().any(|t| t == "1° (Hrouda 2022)"),
            "Kmean vs Phase_Angle* must draw 1° (Hrouda 2022) threshold label, got {pa_texts:?}"
        );
        let h_dashed = out_pa
            .shapes
            .iter()
            .filter(|s| matches!(&s.shape, Shape::LineSegment { points, stroke } if stroke.color == th.line() && (points[0].y - points[1].y).abs() < 0.1 && (points[0].x - points[1].x).abs() > 1.0))
            .count();
        assert!(h_dashed >= 5, "Kmean vs Phase_Angle* must draw horizontal dashed 1° threshold line, got {h_dashed}");

        // Also verify vertical 1° (Hrouda 2022) line when Phase_Angle* is on the X axis.
        let mut cfg_pax = PaneCfg::default_for(1, false);
        cfg_pax.x = crate::plots::AxisCfg::new(ams_core::params::PHASE_ANGLE);
        cfg_pax.y = crate::plots::AxisCfg::new(0); // Kmean
        let mut out_pax = ctx.run_ui(
            egui::RawInput { screen_rect: Some(rect), ..Default::default() },
            |ui| {
                let _ = app.paint_project_xy(ui, 0, rect, &cfg_pax, &th);
            },
        );
        out_pax.textures_delta.clear();
        let pax_texts: Vec<String> = out_pax
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some(t.galley.job.text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            pax_texts.iter().any(|t| t == "1° (Hrouda 2022)"),
            "Phase_Angle* vs Kmean must draw 1° (Hrouda 2022) threshold label, got {pax_texts:?}"
        );
        let v_dashed = out_pax
            .shapes
            .iter()
            .filter(|s| matches!(&s.shape, Shape::LineSegment { points, stroke } if stroke.color == th.line() && (points[0].x - points[1].x).abs() < 0.1 && (points[0].y - points[1].y).abs() > 1.0))
            .count();
        assert!(v_dashed >= 5, "Phase_Angle* vs Kmean must draw vertical dashed 1° threshold line, got {v_dashed}");

        // 5. An unoriented project without georot/orient/JR6 angles must default to Specimen coordinates.
        let un_dir = dir.join("unoriented");
        std::fs::create_dir_all(&un_dir).unwrap();
        let un_jr6 = un_dir.join("UN01_AARM_use.jr6");
        write_jr6(&un_jr6, "B1");
        let un_proj = AnisoProject::load(
            un_dir.join("UN_anisotropy_rockmag_dependancy.json"),
            vec![Link { core: "UN01".into(), kind: Kind::Aarm, path: un_jr6 }],
        )
        .unwrap();
        assert!(!app.aniso_project.has_geo_for_core("UN01"));
        app.coord = CoordSys::Geographic;
        app.aniso_project.activate(un_proj);
        app.sync_aniso_project_doc(&ctx);
        assert_eq!(app.coord, CoordSys::Specimen, "unoriented core must default to Specimen coordinates");
    }

    fn rot_z(deg: f64) -> Mat3 {
        let (s, c) = deg.to_radians().sin_cos();
        [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]]
    }

    fn make_rotated_tensor(k: [f64; 3], yaw_deg: f64, pitch_deg: f64) -> Mat3 {
        let diag: Mat3 = [[k[0], 0.0, 0.0], [0.0, k[1], 0.0], [0.0, 0.0, k[2]]];
        let rz = rot_z(yaw_deg);
        let (sp, cp) = pitch_deg.to_radians().sin_cos();
        let rx: Mat3 = [[1.0, 0.0, 0.0], [0.0, cp, -sp], [0.0, sp, cp]];
        let t1 = rotate_tensor(&diag, &rx);
        rotate_tensor(&t1, &rz)
    }

    fn make_rem_tensor(name: &str, k: [f64; 3], yaw_deg: f64, pitch_deg: f64, scale: f64) -> RemTensor {
        let t_raw = make_rotated_tensor([k[0] * scale, k[1] * scale, k[2] * scale], yaw_deg, pitch_deg);
        let (eig, vecs) = ams_core::tensor::eig_sym(&t_raw);
        let mean = (eig[0] + eig[1] + eig[2]) / 3.0;
        RemTensor {
            name: name.into(),
            tensor: t_raw,
            mean,
            k: eig,
            vecs,
            measurements: Vec::new(),
            misfit: 0.0,
            n_positions: 18,
        }
    }

    fn make_synthetic_three_type_project() -> super::super::aniso_project::AnisoProject {
        use super::super::aniso_project::AnisoProject;
        let mut proj = AnisoProject::default();
        let mut cubes = std::collections::BTreeMap::new();
        let samples = [
            ("C1", 10.0, 8.0, 1.0),
            ("C2", 18.0, 13.0, 1.0),
            ("C3", 5.0, 11.0, 1.0),
            ("C4", 22.0, 6.0, 1.0),
            ("C5", 14.0, 15.0, 1.0),
        ];
        for (name, yaw, pitch, scale) in samples {
            let aarm = make_rem_tensor(name, [1.20, 1.02, 0.78], yaw, pitch, scale);
            let airm = make_rem_tensor(name, [1.18, 1.00, 0.82], yaw + 40.0, pitch + 5.0, scale);
            let ams_t = make_rotated_tensor([1.15e-3, 1.01e-3, 0.84e-3], yaw + 90.0, pitch + 10.0);
            let km = (ams_t[0][0] + ams_t[1][1] + ams_t[2][2]) / 3.0;
            let sp = ams_core::ams::Specimen {
                name: name.into(),
                volume_cm3: REF_VOLUME,
                field_am: 200.0,
                freq_hz: 976.0,
                instrument: "MFK1".into(),
                orient: Some(ams_core::orient::RecOrient {
                    alpha: 55.0,
                    phi: 25.0,
                    ..Default::default()
                }),
                georot: None,
                inphase: ams_core::ams::Phase {
                    km,
                    sd: [0.0; 3],
                    tensor: ams_t,
                    ftest: [0.0; 3],
                    conf: [0.0; 3],
                },
                outphase: ams_core::ams::Phase {
                    km: 0.0,
                    sd: [0.0; 3],
                    tensor: [[0.0; 3]; 3],
                    ftest: [0.0; 3],
                    conf: [0.0; 3],
                },
            };
            cubes.insert(
                name.to_string(),
                Cube {
                    name: name.to_string(),
                    aarm: Some(aarm),
                    airm: Some(airm),
                    ams: Some(sp),
                    aarm_orient: None,
                    airm_orient: None,
                },
            );
        }
        proj.cubes.insert("CORE01".into(), cubes);
        proj
    }

    #[test]
    fn project_group_stats_computes_jelinek_and_bootstrap_for_all_three_types() {
        let proj = make_synthetic_three_type_project();
        let ctx = egui::Context::default();
        let mut app = App::create(&ctx, None);
        app.set = None;
        app.sd = Default::default();
        app.aniso_project.activate(proj);
        app.coord = CoordSys::Specimen;

        let mut spec_k1 = [(0.0, 0.0); 3];
        for kind in 0..3 {
            let (gs, pts) = app.project_group_stats_and_pts(kind);
            assert_eq!(pts.len(), 5, "kind={kind}: expected 5 cubes");
            let gs = gs.unwrap_or_else(|| panic!("kind={kind}: expected Some(GroupStats)"));
            assert_eq!(gs.n, 5);
            for a in 0..3 {
                assert!(gs.jelinek[a].is_some(), "kind={kind} axis={a}: Jelinek ellipse missing");
            }
            let boot = gs.bootstrap.as_ref().expect("bootstrap missing");
            for a in 0..3 {
                assert_eq!(boot.points[a].len(), 500, "kind={kind} axis={a}: expected 500 bootstrap points");
                assert!(boot.ellipse[a].is_some(), "kind={kind} axis={a}: bootstrap ellipse missing");
            }
            spec_k1[kind] = gs.dec_inc[0];
        }

        // Switching to Geographic must rotate mean axes for all 3 types.
        app.coord = CoordSys::Geographic;
        for kind in 0..3 {
            let (gs, _) = app.project_group_stats_and_pts(kind);
            let geo_k1 = gs.unwrap().dec_inc[0];
            assert!(
                axis_angle_deg(spec_k1[kind], geo_k1) > 10.0,
                "kind={kind}: expected SPEC -> GEO rotation on mean K1 ({:?} vs {:?})",
                spec_k1[kind],
                geo_k1
            );
        }

        // Jelinek normalization on AARM/AIRM: scaling one cube by 1000x must not shift the mean K1.
        app.coord = CoordSys::Specimen;
        let base_aarm_k1 = app.project_group_stats_and_pts(0).0.unwrap().dec_inc[0];
        let base_airm_k1 = app.project_group_stats_and_pts(1).0.unwrap().dec_inc[0];
        if let Some(c) = app
            .aniso_project
            .project
            .as_mut()
            .and_then(|p| p.cubes.get_mut("CORE01"))
            .and_then(|m| m.get_mut("C1"))
        {
            c.aarm = Some(make_rem_tensor("C1", [1.20, 1.02, 0.78], 10.0, 8.0, 1000.0));
            c.airm = Some(make_rem_tensor("C1", [1.18, 1.00, 0.82], 50.0, 13.0, 1000.0));
        }
        let scaled_aarm_k1 = app.project_group_stats_and_pts(0).0.unwrap().dec_inc[0];
        let scaled_airm_k1 = app.project_group_stats_and_pts(1).0.unwrap().dec_inc[0];
        assert!(
            axis_angle_deg(base_aarm_k1, scaled_aarm_k1) < 0.01,
            "AARM mean K1 drifted after 1000x scaling: {:?} vs {:?}",
            base_aarm_k1,
            scaled_aarm_k1
        );
        assert!(
            axis_angle_deg(base_airm_k1, scaled_airm_k1) < 0.01,
            "AIRM mean K1 drifted after 1000x scaling: {:?} vs {:?}",
            base_airm_k1,
            scaled_airm_k1
        );
    }

    #[test]
    fn project_stereonet_renders_bootstrap_and_conf_ellipses_for_all_three_types() {
        let proj = make_synthetic_three_type_project();
        let ctx = egui::Context::default();
        let mut app = App::create(&ctx, None);
        app.set = None;
        app.sd = Default::default();
        app.aniso_project.activate(proj);
        app.aniso_project.show = [true; 3];
        app.aniso_project.overlay_types = [true; 3];
        app.st_data = false; // isolate statistical overlay shapes
        app.st_overlay = super::super::analysis_ui::StereoOverlay {
            mean: true,
            conf: true,
            planes: [false; 3],
            boot: true,
            boot_conf: true,
        };
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 520.0));
        let th = app.theme();

        let render = |app: &mut App| {
            let mut out = ctx.run_ui(
                egui::RawInput { screen_rect: Some(rect), ..Default::default() },
                |ui| {
                    let o = StereoOpts {
                        show: [true; 3],
                        size: 5.0,
                        data: false,
                        caption: false,
                        legend: false,
                        connect: false,
                        foliation: false,
                        planes: vec![],
                        k1_class: None,
                        swir5: None,
                    };
                    let _ = app.paint_project_stereo(ui, rect, &[], o, &th, "SPEC");
                },
            );
            out.textures_delta.clear();
            let mut boot_dots = [0usize; 3];
            let mut ellipse_paths = [0usize; 3];
            for s in &out.shapes {
                match &s.shape {
                    Shape::Circle(c) if (c.radius - 1.2).abs() < 0.05 => {
                        for kind in 0..3 {
                            if STEREO_SHADES[kind].contains(&c.fill) {
                                boot_dots[kind] += 1;
                            }
                        }
                    }
                    Shape::Path(p) => {
                        if let egui::epaint::ColorMode::Solid(col) = p.stroke.color {
                            for kind in 0..3 {
                                if STEREO_SHADES[kind].contains(&col) {
                                    ellipse_paths[kind] += 1;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            (boot_dots, ellipse_paths)
        };

        let (dots_all, paths_all) = render(&mut app);
        for kind in 0..3 {
            assert!(dots_all[kind] >= 1000, "kind={kind}: expected bootstrap dots, got {}", dots_all[kind]);
            assert!(paths_all[kind] >= 6, "kind={kind}: expected 3 Jelinek + 3 bootstrap ellipses, got {}", paths_all[kind]);
        }

        // Disabling one type in `overlay_types` removes only that type's overlays.
        app.aniso_project.overlay_types[1] = false; // hide AIRM overlays
        let (dots_no_airm, paths_no_airm) = render(&mut app);
        assert!(dots_no_airm[0] >= 1000 && paths_no_airm[0] >= 6, "AARM overlays must stay");
        assert_eq!(dots_no_airm[1], 0, "AIRM bootstrap dots must disappear");
        assert_eq!(paths_no_airm[1], 0, "AIRM ellipses must disappear");
        assert!(dots_no_airm[2] >= 1000 && paths_no_airm[2] >= 6, "AMS overlays must stay");
    }
}
