//! Group statistics: specimen files (or `.rsf` files of saved means) pooled into one list, a choice of states and
//! component names, Fisher mean, orientation matrix (great-circle intersection) and VGP of what is displayed.
//! Disregarding records works on the list in memory only; no specimen file is changed.

use crate::app::{info_icon, item};
use crate::plots::{self, Marker, Pal};
use crate::prefs::Prefs;
use arm_core::dir::*;
use arm_core::io_extra::{self, GroupItem, RsfRow};
use arm_core::model::*;
use arm_core::orient::Coord;
use arm_core::stats::{self, Fisher, OrientMatrix, Vgp};
use egui::{Align2, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Entry {
    pub specimen: String,
    pub state: String,
    pub gc: bool,
    /// direction in Spec, Geo, Tilt, Full (a great circle: its pole)
    pub dirs: [Option<V3>; 4],
    pub prec: f64,
    pub m: f64,
    /// read from a .rsf file (the line itself, to save it again)
    pub rsf: Option<RsfRow>,
    /// the specimen this came from, to save it as JR6
    pub source: Option<usize>,
}

#[derive(Default)]
pub struct Group {
    pub files: Vec<PathBuf>,
    pub specs: Vec<Specimen>,
    pub items: Vec<Entry>,
    pub states: Vec<(String, bool)>,
    pub coord: Option<Coord>,
    pub disregarded: Vec<bool>,
    /// selection over `items`
    pub sel: Vec<bool>,
    pub sel_anchor: Option<usize>,
    /// restrict the statistics to the cubes selected in the sub-specimen tree
    pub sel_only: bool,
    /// names of those cubes, refreshed by the app each frame
    pub sel_names: Vec<String>,
    pub show: Show,
    pub transposed: bool,
    pub name_mean: (String, String),
    pub name_om: (String, String),
    pub name_vgp: String,
    pub drag: Option<(Pos2, egui::PointerButton)>,
    pub msg: Option<String>,
}

#[derive(Clone, Copy)]
pub struct Show {
    pub data: bool,
    pub mean: bool,
    pub a95: bool,
    pub om: bool,
}

impl Default for Show {
    fn default() -> Self {
        Show { data: true, mean: true, a95: false, om: false }
    }
}

pub struct Results {
    pub shown: Vec<usize>,
    /// the direction used for each shown item (transposed when asked)
    pub dirs: Vec<V3>,
    pub fisher: Option<Fisher>,
    pub om: Option<OrientMatrix>,
    pub gc_mad: Option<f64>,
    pub vgp: Option<Vgp>,
    pub asd: Option<f64>,
}

impl Group {
    pub fn open_dialog(&mut self, prefs: &mut Prefs) {
        let mut dlg = crate::fdialog::FileDialog::new()
            .set_title("Open files for group statistics")
            .add_filter("Individual specimen file(s) (*.rs3)", &["rs3", "RS3"])
            .add_filter("Fisher statistics output file(s) (*.rsf)", &["rsf", "RSF"]);
        if let Some(d) = prefs.group_dir.clone().or_else(|| prefs.browser_dir.clone()) {
            dlg = dlg.set_directory(d);
        }
        if let Some(f) = dlg.pick_files() {
            if let Some(d) = f.first().and_then(|x| x.parent()) {
                prefs.group_dir = Some(d.to_path_buf());
                prefs.browser_dir = Some(d.to_path_buf());
            }
            if let Some(first) = f.first() {
                prefs.file = Some(first.clone());
            }
            prefs.save();
            self.load(f);
        }
    }

    pub fn reload(&mut self) {
        let f = self.files.clone();
        if !f.is_empty() {
            self.load(f);
        }
    }

    pub fn load(&mut self, files: Vec<PathBuf>) {
        let old_states: Vec<String> = self.states.iter().filter(|s| s.1).map(|s| s.0.clone()).collect();
        let mut specs = vec![];
        let mut items = vec![];
        let mut errs = vec![];
        for f in &files {
            let is_rsf = f.extension().map_or(false, |e| e.eq_ignore_ascii_case("rsf"));
            if is_rsf {
                match std::fs::read(f) {
                    Ok(b) => {
                        for r in io_extra::rsf_parse(&arm_core::rs3::decode_text(&b)) {
                            let mut dirs = [None; 4];
                            let c = Coord::ALL.iter().position(|c| c.label().eq_ignore_ascii_case(&r.coord)).unwrap_or(1);
                            dirs[c] = Some(from_di(r.dec, r.inc));
                            items.push(Entry { specimen: r.site.clone(), state: r.state.clone(), gc: false, dirs, prec: r.a95, m: 1.0, rsf: Some(r), source: None });
                        }
                    }
                    Err(e) => errs.push(format!("{}: {e}", f.display())),
                }
                continue;
            }
            match arm_core::rs3::read_file(f) {
                Ok(sp) => {
                    let si = specs.len();
                    for (i, r) in sp.records.iter().enumerate() {
                        let mut dirs = [None; 4];
                        for c in Coord::ALL {
                            dirs[c.index()] = sp.dir_in(i, c);
                        }
                        let state = match r.kind {
                            Kind::Nrm => "NRM".to_string(),
                            _ => r.state.clone(),
                        };
                        items.push(Entry { specimen: sp.header.name.clone(), state, gc: r.kind == Kind::GreatCircle, dirs, prec: r.prec, m: r.m, rsf: None, source: Some(si) });
                    }
                    specs.push(sp);
                }
                Err(e) => errs.push(format!("{}: {e}", f.display())),
            }
        }
        // states: demagnetization steps in order of appearance, then component names
        let mut states: Vec<(String, bool)> = vec![];
        for it in &items {
            if !states.iter().any(|s| s.0 == it.state) {
                states.push((it.state.clone(), old_states.contains(&it.state)));
            }
        }
        self.disregarded = vec![false; items.len()];
        self.sel = vec![false; items.len()];
        self.items = items;
        self.specs = specs;
        self.states = states;
        self.files = files;
        // the highest coordinate system available in the files
        self.coord = Coord::ALL.iter().rev().copied().find(|c| self.items.iter().any(|it| it.dirs[c.index()].is_some()));
        self.msg = if errs.is_empty() { None } else { Some(errs.join("\n")) };
    }

    pub fn coord(&self) -> Coord {
        self.coord.unwrap_or(Coord::Geo)
    }

    pub fn results(&self, prefs: &Prefs) -> Results {
        let c = self.coord().index();
        let on: Vec<&str> = self.states.iter().filter(|s| s.1).map(|s| s.0.as_str()).collect();
        let shown: Vec<usize> = (0..self.items.len())
            .filter(|&i| {
                !self.disregarded[i]
                    && on.contains(&self.items[i].state.as_str())
                    && self.items[i].dirs[c].is_some()
                    && (!self.sel_only || self.sel_names.iter().any(|n| n == &self.items[i].specimen))
            })
            .collect();
        let raw: Vec<V3> = shown.iter().map(|&i| self.items[i].dirs[c].unwrap()).collect();
        let lines: Vec<V3> = shown.iter().zip(&raw).filter(|(i, _)| !self.items[**i].gc).map(|(_, d)| *d).collect();
        let om = stats::orientation_matrix(&if lines.is_empty() { raw.clone() } else { lines.clone() });
        // transposed: reversed directions (more than 90° from E1) are shown and averaged as their antipodes
        let dirs: Vec<V3> = shown
            .iter()
            .zip(&raw)
            .map(|(&i, d)| match (&om, self.transposed && !self.items[i].gc) {
                (Some(o), true) if !stats::is_normal(*d, o.v[0]) => scale(*d, -1.0),
                _ => *d,
            })
            .collect();
        let line_dirs: Vec<V3> = shown.iter().zip(&dirs).filter(|(i, _)| !self.items[**i].gc).map(|(_, d)| *d).collect();
        let poles: Vec<V3> = shown.iter().zip(&dirs).filter(|(i, _)| self.items[**i].gc).map(|(_, d)| *d).collect();
        let fisher = stats::fisher(&line_dirs);
        let (om, gc_mad) = if poles.len() >= 2 && line_dirs.is_empty() {
            (stats::orientation_matrix(&poles), stats::gc_intersection(&poles).map(|x| x.1))
        } else {
            (om, None)
        };
        let vgp = fisher.map(|f| {
            let (d, i) = to_di(f.dir);
            stats::vgp(d, i, f.a95, prefs.site_lat, prefs.site_lon)
        });
        let poles_v: Vec<(f64, f64)> = line_dirs
            .iter()
            .map(|d| {
                let (dd, ii) = to_di(*d);
                let v = stats::vgp(dd, ii, 0.0, prefs.site_lat, prefs.site_lon);
                (v.pole_lat, v.pole_lon)
            })
            .collect();
        let asd = stats::asd(&poles_v);
        Results { shown, dirs, fisher, om, gc_mad, vgp, asd }
    }

    fn click(&mut self, i: usize, m: egui::Modifiers) {
        let n = self.items.len();
        if m.shift {
            let a = self.sel_anchor.unwrap_or(i);
            if !m.command {
                self.sel = vec![false; n];
            }
            for k in a.min(i)..=a.max(i) {
                self.sel[k] = true;
            }
        } else if m.command {
            self.sel[i] = !self.sel[i];
            self.sel_anchor = Some(i);
        } else {
            self.sel = vec![false; n];
            self.sel[i] = true;
            self.sel_anchor = Some(i);
        }
    }

    fn save_target(&self, prefs: &Prefs, title: &str, filter: (&str, &[&str]), name: &str) -> Option<PathBuf> {
        let mut dlg = crate::fdialog::FileDialog::new().set_title(title).add_filter(filter.0, filter.1).set_file_name(name);
        if let Some(d) = prefs.out_dir.clone().or_else(|| prefs.group_dir.clone()) {
            dlg = dlg.set_directory(d);
        }
        dlg.save_file()
    }

    /// The files of the group must stay as they are: never write into one of them.
    fn guard(&self, p: &PathBuf) -> Result<(), String> {
        if self.files.iter().any(|f| f == p) {
            return Err("This file is one of the files opened for the group statistics; please choose another name.".into());
        }
        Ok(())
    }

    /// File > Save as: the displayed records as .rsf, MPS (.txt), SpheriStat (.dat), ASCII (.txt) or JR6.
    pub fn save_as(&mut self, prefs: &Prefs) {
        let r = self.results(prefs);
        if r.shown.is_empty() {
            return;
        }
        let mut dlg = crate::fdialog::FileDialog::new()
            .set_title("Save displayed records as")
            .add_filter("Group statistics file (*.rsf)", &["rsf"])
            .add_filter("Magnetostratigraphy MPS file (*.txt)", &["txt"])
            .add_filter("SpheriStat file (*.dat)", &["dat"])
            .add_filter("ASCII text file (*.asc)", &["asc"])
            .add_filter("Agico JR6 file (*.jr6)", &["jr6"]);
        if let Some(d) = prefs.out_dir.clone().or_else(|| prefs.group_dir.clone()) {
            dlg = dlg.set_directory(d);
        }
        let Some(p) = dlg.save_file() else { return };
        if let Err(e) = self.guard(&p) {
            self.msg = Some(e);
            return;
        }
        let coord = self.coord();
        let gi: Vec<GroupItem> = r
            .shown
            .iter()
            .zip(&r.dirs)
            .map(|(&i, d)| {
                let (dec, inc) = to_di(*d);
                let it = &self.items[i];
                GroupItem { specimen: it.specimen.clone(), state: it.state.clone(), dec, inc, mad: it.prec, m: it.m }
            })
            .collect();
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let text = match ext.as_str() {
            "rsf" => {
                let mut t = format!("{}\r\n", io_extra::RSF_HEADER);
                for (&i, g) in r.shown.iter().zip(&gi) {
                    let it = &self.items[i];
                    let row = it.rsf.clone().unwrap_or(RsfRow { site: it.specimen.clone(), state: it.state.clone(), coord: coord.label().into(), dec: g.dec, inc: g.inc, n: 1, r: 1.0, k: f64::INFINITY, a95: it.prec, kind: if it.gc { "GC".into() } else { "Mean".into() } });
                    t += &io_extra::rsf_line(&row);
                    t += "\r\n";
                }
                t
            }
            "dat" => io_extra::spheristat_text(&gi),
            "asc" => io_extra::ascii_text(&gi, coord.label()),
            "jr6" => {
                // the demagnetization records of the shown items, as JR6 lines with the specimen's orientation
                let mut t = String::new();
                for &i in &r.shown {
                    let it = &self.items[i];
                    let Some(sp) = it.source.and_then(|s| self.specs.get(s)) else { continue };
                    if let Some(rec) = sp.records.iter().find(|x| x.kind.is_demag() && (x.state == it.state || (x.kind == Kind::Nrm && it.state == "NRM"))) {
                        let o = &sp.header.orient;
                        let row = arm_core::jr6::Jr6Row {
                            name: sp.header.name.clone(),
                            step: if rec.kind == Kind::Nrm { "NRM".into() } else { format!("{}{}", if sp.demag == DemagType::Thermal { &prefs.sym.th_prefix } else { &prefs.sym.af_prefix }, rec.state) },
                            vector: rec.vector(),
                            az: o.spec.map_or(0.0, |s| s.0),
                            dip: o.spec.map_or(0.0, |s| s.1),
                            bed: o.bedding.unwrap_or((0.0, 0.0)),
                            fold: o.fold.unwrap_or((0.0, 0.0)),
                            params: Some(o.params.p),
                            prec: rec.prec,
                        };
                        t += &arm_core::jr6::write_row(&row);
                        t += "\r\n";
                    }
                }
                t
            }
            _ => io_extra::mps_text(&gi),
        };
        if let Err(e) = std::fs::write(&p, arm_core::rs3::encode_text(&text)) {
            self.msg = Some(format!("{}: {e}", p.display()));
        }
    }
}

/// The Group statistics page; returns the rectangle of the plot for export.
pub fn page(g: &mut Group, ui: &mut Ui, prefs: &mut Prefs, pal: &Pal) -> Option<Rect> {
    if let Some(m) = g.msg.clone() {
        let mut close = false;
        egui::Window::new("Group statistics").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ui.ctx(), |ui| {
            ui.label(m);
            if ui.button("OK").clicked() {
                close = true;
            }
        });
        if close {
            g.msg = None;
        }
    }
    let res = g.results(prefs);
    // Put results at the bottom BEFORE grp_states and grp_right so the 3 cards span the full Group Statistics width.
    egui::Panel::bottom("grp_results").resizable(false).show(ui, |ui| results_frames(g, ui, prefs, &res));
    egui::Panel::left("grp_states").resizable(true).default_size(170.0).min_size(130.0).show(ui, |ui| {
        ui.label(RichText::new("States").strong());
        if g.items.is_empty() {
            ui.label(RichText::new("File > Open (Ctrl+O) pools specimen files (.rs3) or saved means (.rsf).").weak());
            if ui.button("Open ...").clicked() {
                g.open_dialog(prefs);
            }
            return;
        }
        ui.label(RichText::new(format!("{} files (n={})", g.files.len(), g.items.len())).small().weak());
        ui.checkbox(&mut g.sel_only, RichText::new(format!("Selection only (n={})", g.sel_names.len())))
            .on_hover_text("Use only the cubes selected in the sub-specimen tree (ctrl-click there to add or remove one)");
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for s in g.states.iter_mut() {
                ui.checkbox(&mut s.1, RichText::new(&s.0).monospace());
            }
        });
    });
    egui::Panel::right("grp_right").resizable(true).default_size(390.0).min_size(300.0).show(ui, |ui| {
        ui.label(RichText::new("Coordinates").strong());
        ui.horizontal(|ui| {
            for c in Coord::ALL {
                let avail = g.items.iter().any(|it| it.dirs[c.index()].is_some());
                if ui.add_enabled(avail, egui::Button::selectable(g.coord() == c, c.label())).on_hover_text(c.long()).clicked() {
                    g.coord = Some(c);
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Display").strong());
            ui.checkbox(&mut g.show.data, "Data");
            ui.checkbox(&mut g.show.mean, "Mean");
            ui.checkbox(&mut g.show.a95, "a95");
            ui.checkbox(&mut g.show.om, "Orient. matrix");
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Statistics").strong());
            ui.radio_value(&mut g.transposed, false, "Normal");
            ui.radio_value(&mut g.transposed, true, "Transposed");
            info_icon(ui, "Transposed: directions more than 90° from the first eigenvector of the orientation matrix (reversed polarity) are shown and averaged as their antipodes.");
        });
        ui.separator();
        let hdr = ui.add(egui::Label::new(RichText::new(format!("{:<11} {:<8} {:>6} {:>6} {:>5}", "Specimen", "State", "Dec", "Inc", "Prec")).monospace().strong()).sense(Sense::click())).on_hover_text("Click here to deselect all records");
        if hdr.clicked() {
            g.sel = vec![false; g.items.len()];
        }
        egui::Panel::bottom("grp_right_actions").frame(egui::Frame::NONE).show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let e1 = res.om.as_ref().map(|o| o.v[0]);
                let pol = |want_normal: bool, g: &mut Group| {
                    if let Some(e1) = e1 {
                        let c = g.coord().index();
                        g.sel = vec![false; g.items.len()];
                        for &i in &res.shown {
                            if let Some(d) = g.items[i].dirs[c] {
                                if !g.items[i].gc && stats::is_normal(d, e1) == want_normal {
                                    g.sel[i] = true;
                                }
                            }
                        }
                    }
                };
                if ui.add_enabled(e1.is_some(), egui::Button::new("Normal")).on_hover_text("Select the directions less than 90° from the first eigenvector").clicked() {
                    pol(true, g);
                }
                if ui.add_enabled(e1.is_some(), egui::Button::new("Reversed")).on_hover_text("Select the directions more than 90° from the first eigenvector").clicked() {
                    pol(false, g);
                }
                if ui.button("Invert").clicked() {
                    for &i in &res.shown {
                        g.sel[i] = !g.sel[i];
                    }
                }
                let n_sel = res.shown.iter().filter(|&&i| g.sel[i]).count();
                if ui.add_enabled(n_sel > 0, egui::Button::new(format!("Disregard record(s) (n={n_sel})"))).on_hover_text("Leaves the selected records out of the statistics; the files are not changed").clicked() {
                    for i in 0..g.items.len() {
                        if g.sel[i] {
                            g.disregarded[i] = true;
                            g.sel[i] = false;
                        }
                    }
                }
                let n_dis = g.disregarded.iter().filter(|x| **x).count();
                if ui.add_enabled(n_dis > 0, egui::Button::new(format!("Restore (n={n_dis})"))).clicked() {
                    g.disregarded = vec![false; g.items.len()];
                }
            });
        });
        let mut clicked = None;
        egui::ScrollArea::vertical().id_salt("grp_recs").auto_shrink([false, false]).show(ui, |ui| {
            for (k, &i) in res.shown.iter().enumerate() {
                let it = &g.items[i];
                let (d, inc) = to_di(res.dirs[k]);
                let mut t = RichText::new(format!("{:<11} {:<8} {:6.1} {:6.1} {:5.1}", trunc(&it.specimen, 11), trunc(&it.state, 8), d, inc, it.prec)).monospace();
                if it.gc {
                    t = t.color(pal.saved);
                }
                if ui.add(egui::Button::selectable(g.sel[i], t).wrap_mode(egui::TextWrapMode::Truncate).min_size(Vec2::new(ui.available_width(), 0.0))).clicked() {
                    clicked = Some((i, ui.input(|x| x.modifiers)));
                }
            }
        });
        if let Some((i, m)) = clicked {
            g.click(i, m);
        }
    });
    let mut out = None;
    egui::CentralPanel::default().frame(egui::Frame::NONE.inner_margin(4.0).fill(ui.visuals().panel_fill)).show(ui, |ui| {
        let rect = ui.available_rect_before_wrap();
        out = Some(rect);
        group_net(g, ui, rect, prefs, pal, &res);
    });
    out
}

fn trunc(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn group_net(g: &mut Group, ui: &mut Ui, rect: Rect, prefs: &Prefs, pal: &Pal, res: &Results) {
    ui.painter().rect(rect, 4.0, pal.bg, Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color), egui::StrokeKind::Inside);
    let p = ui.painter_at(rect);
    let net = plots::Net::in_rect(rect, prefs.proj);
    let c = g.coord();
    net.frame(&p, pal, if c != Coord::Spec { ["N", "E", "S", "W"] } else { ["+X", "+Y", "-X", "-Y"] });
    plots::text_bold(&p, rect.left_top() + Vec2::new(10.0, 10.0), Align2::LEFT_TOP, c.plot_title(), 12.5, pal.fg);
    plots::text(&p, rect.left_top() + Vec2::new(10.0, 28.0), Align2::LEFT_TOP, prefs.proj.label(), 11.5, pal.weak);
    plots::hemisphere_legend(&p, rect, pal);
    if g.show.data {
        for (k, &i) in res.shown.iter().enumerate() {
            let it = &g.items[i];
            let d = res.dirs[k];
            let col = if g.sel[i] { pal.sel } else { pal.data };
            if it.gc {
                net.great_circle(&p, d, if g.sel[i] { pal.sel } else { pal.saved }, 1.3);
            } else {
                if g.show.a95 && it.prec > 0.0 && it.prec.is_finite() {
                    net.small_circle(&p, d, it.prec, pal.weak, 1.0);
                }
                let (q, down) = net.pos(d);
                plots::marker(&p, q, 4.0, Marker::Circle, col, down, pal.bg, g.sel[i]);
            }
        }
    }
    if g.show.mean {
        if let Some(f) = res.fisher {
            if f.a95.is_finite() {
                net.small_circle(&p, f.dir, f.a95, pal.fit, 1.6);
            }
            let (q, down) = net.pos(f.dir);
            plots::marker(&p, q, 6.0, Marker::Square, pal.fit, down, pal.bg, false);
            plots::cross(&p, q, 10.0, pal.fit);
        }
    }
    if g.show.om {
        if let Some(o) = &res.om {
            for (k, v) in o.v.iter().enumerate() {
                let (q, _) = net.pos(*v);
                plots::text_bold(&p, q, Align2::CENTER_CENTER, k + 1, 15.0, pal.horiz);
            }
        }
    }
    // rectangle selection: left button all, right button lower hemisphere, middle button upper hemisphere
    let resp = ui.interact(rect, ui.scope_id().with("grp_net"), Sense::click_and_drag()).on_hover_text("Drag a rectangle to select (right button: lower hemisphere only, middle button: upper only); click to deselect all");
    if resp.drag_started() {
        let b = [egui::PointerButton::Primary, egui::PointerButton::Secondary, egui::PointerButton::Middle].into_iter().find(|b| resp.dragged_by(*b)).unwrap_or(egui::PointerButton::Primary);
        if let Some(o) = ui.input(|i| i.pointer.press_origin()) {
            g.drag = Some((o, b));
        }
    }
    if let (Some((a, _)), Some(b)) = (g.drag, resp.interact_pointer_pos()) {
        if resp.dragged() {
            p.rect_stroke(Rect::from_two_pos(a, b), 0.0, Stroke::new(1.0, pal.fg), egui::StrokeKind::Middle);
        }
    }
    if resp.drag_stopped() {
        if let (Some((a, btn)), Some(b)) = (g.drag.take(), resp.interact_pointer_pos()) {
            let r = Rect::from_two_pos(a, b);
            let add = ui.input(|i| i.modifiers.command);
            if !add {
                g.sel = vec![false; g.items.len()];
            }
            for (k, &i) in res.shown.iter().enumerate() {
                let (q, down) = net.pos(res.dirs[k]);
                let ok = match btn {
                    egui::PointerButton::Secondary => down,
                    egui::PointerButton::Middle => !down,
                    _ => true,
                };
                if ok && r.contains(q) {
                    g.sel[i] = true;
                }
            }
        }
    } else if resp.clicked() {
        g.sel = vec![false; g.items.len()];
    }
}

fn draw_mean_card(g: &mut Group, ui: &mut Ui, prefs: &mut Prefs, res: &Results) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new("Mean direction").strong());
        match res.fisher {
            Some(f) => {
                let (d, i) = to_di(f.dir);
                let k = if f.k.is_finite() { format!("{:.1}", f.k) } else { "Inf".into() };
                let a = if f.a95.is_finite() { format!("{:.1}°", f.a95) } else { "N/A".into() };
                ui.monospace(format!("N={}  Dec={d:.1}°  Inc={i:.1}°\nR={:.3}  k={k}  a95={a}", f.n, f.r));
            }
            None => {
                ui.monospace("N=0\n");
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Site");
            ui.add(egui::TextEdit::singleline(&mut g.name_mean.0).desired_width(64.0));
            ui.label("State");
            ui.add(egui::TextEdit::singleline(&mut g.name_mean.1).desired_width(54.0));
            if ui.add_enabled(res.fisher.is_some(), egui::Button::new("Save")).on_hover_text("Appends the mean to a Fisher statistics file (.rsf)").clicked() {
                if let Some(f) = res.fisher {
                    let (d, i) = to_di(f.dir);
                    let row = RsfRow { site: g.name_mean.0.clone(), state: g.name_mean.1.clone(), coord: g.coord().label().into(), dec: d, inc: i, n: f.n, r: f.r, k: f.k, a95: f.a95, kind: "Mean".into() };
                    save_rsf(g, prefs, &row);
                }
            }
        });
    });
}

fn draw_om_card(g: &mut Group, ui: &mut Ui, prefs: &mut Prefs, res: &Results) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new("Orientation matrix").strong());
            info_icon(ui, "Eigenvalues and eigenvectors of the orientation matrix of the displayed directions (of the great-circle poles when only great circles are displayed). The third eigenvector of the poles estimates the intersection of the great circles.");
        });
        match &res.om {
            Some(o) => {
                let mut t = String::new();
                for k in 0..3 {
                    let (d, i) = to_di(o.v[k]);
                    t += &format!("E{}={:.3}  {d:5.1}° / {i:5.1}°\n", k + 1, o.e[k]);
                }
                if let Some(m) = res.gc_mad {
                    t += &format!("GC intersection MAD={m:.1}°");
                }
                ui.monospace(t.trim_end());
            }
            None => {
                ui.monospace("\n\n");
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Site");
            ui.add(egui::TextEdit::singleline(&mut g.name_om.0).desired_width(64.0));
            ui.label("State");
            ui.add(egui::TextEdit::singleline(&mut g.name_om.1).desired_width(54.0));
            if ui.add_enabled(res.om.is_some(), egui::Button::new("Save")).on_hover_text("Appends the 3rd eigenvector to a Fisher statistics file (.rsf)").clicked() {
                if let Some(o) = &res.om {
                    let (d, i) = to_di(o.v[2]);
                    let row = RsfRow { site: g.name_om.0.clone(), state: g.name_om.1.clone(), coord: g.coord().label().into(), dec: d, inc: i, n: o.n, r: o.e[2], k: f64::INFINITY, a95: res.gc_mad.unwrap_or(f64::NAN), kind: "GC".into() };
                    save_rsf(g, prefs, &row);
                }
            }
        });
    });
}

fn draw_vgp_card(g: &mut Group, ui: &mut Ui, prefs: &mut Prefs, res: &Results) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new("Virtual geomagnetic pole").strong());
            info_icon(ui, "Site latitude: -90 (south pole) to +90 (north pole); longitude east of Greenwich positive. The site is kept as the default.");
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Site Lat");
            ui.add(egui::DragValue::new(&mut prefs.site_lat).range(-90.0..=90.0).speed(0.1).max_decimals(2));
            ui.label("Site Lon");
            ui.add(egui::DragValue::new(&mut prefs.site_lon).range(-180.0..=360.0).speed(0.1).max_decimals(2));
        });
        match res.vgp {
            Some(v) => {
                let asd = res.asd.map(|a| format!("{a:.1}°")).unwrap_or("N/A".into());
                ui.monospace(format!("Pole Lat={:.1}°  Pole Lon={:.1}°  PaleoLat={:.1}°\ndp={:.1}°  dm={:.1}°  ASD={asd}", v.pole_lat, v.pole_lon, v.paleolat, v.dp, v.dm));
            }
            None => {
                ui.monospace("\n");
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Site");
            ui.add(egui::TextEdit::singleline(&mut g.name_vgp).desired_width(80.0));
            if ui.add_enabled(res.vgp.is_some(), egui::Button::new("Save")).on_hover_text("Appends the VGP to a text file").clicked() {
                if let (Some(v), Some(f)) = (res.vgp, res.fisher) {
                    if let Some(p) = g.save_target(prefs, "Append VGP to", ("VGP list (*.txt)", &["txt"]), "vgp.txt") {
                        match g.guard(&p).and_then(|_| io_extra::append_line(&p, io_extra::VGP_HEADER, &io_extra::vgp_line(&g.name_vgp, &v, f.a95, res.asd)).map_err(|e| e.to_string())) {
                            Ok(()) => {}
                            Err(e) => g.msg = Some(format!("{}: {e}", p.display())),
                        }
                    }
                }
            }
        });
    });
}

fn results_frames(g: &mut Group, ui: &mut Ui, prefs: &mut Prefs, res: &Results) {
    ui.add_space(4.0);
    if ui.available_width() >= 820.0 {
        ui.columns(3, |cols| {
            draw_mean_card(g, &mut cols[0], prefs, res);
            draw_om_card(g, &mut cols[1], prefs, res);
            draw_vgp_card(g, &mut cols[2], prefs, res);
        });
    } else {
        draw_mean_card(g, ui, prefs, res);
        draw_om_card(g, ui, prefs, res);
        draw_vgp_card(g, ui, prefs, res);
    }
    ui.add_space(2.0);
}

fn save_rsf(g: &mut Group, prefs: &Prefs, row: &RsfRow) {
    if row.site.trim().is_empty() {
        g.msg = Some("No site name inserted!".into());
        return;
    }
    let Some(p) = g.save_target(prefs, "Append to Fisher statistics file", ("Fisher statistics output file (*.rsf)", &["rsf"]), "means.rsf") else { return };
    if let Err(e) = g.guard(&p).and_then(|_| io_extra::rsf_append(&p, row).map_err(|e| e.to_string())) {
        g.msg = Some(format!("{}: {e}", p.display()));
    }
}

#[allow(dead_code)]
pub fn menu(ui: &mut Ui, g: &mut Group, prefs: &mut Prefs) {
    if item(ui, "Open ...", "", true) {
        g.open_dialog(prefs);
    }
}
