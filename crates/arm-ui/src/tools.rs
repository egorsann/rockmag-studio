//! Windows of the main window: Settings, the Tools calculators, the Geological file editor, About; and the Edit data
//! tab of the specimen view.

use crate::app::{info_icon, App, Mode};
use crate::plots::{Pal, Proj};
use crate::prefs::Prefs;
use arm_core::dir::*;
use arm_core::ged::{GedFile, GedRow};
use arm_core::model::*;
use arm_core::orient::{self, Coord, OrientParams, Orientation};
use arm_core::stats;
use egui::{RichText, Ui, Vec2};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Win {
    Rotation,
    Plane,
    Angle,
    Inclination,
    Vgp,
    Records,
    About,
}

#[derive(Default)]
pub struct Calc {
    pub a: [f64; 8],
    pub p: [i32; 4],
    pub out: String,
}

pub struct GedEdit {
    pub path: Option<PathBuf>,
    pub ged: GedFile,
    pub dirty: bool,
    pub msg: Option<String>,
}

#[derive(Clone, Default)]
pub struct EditBuf {
    pub fields: [String; 8],
    pub spec: (String, String),
    pub bed: (String, String),
    pub fold: (String, String),
    pub p: [i32; 4],
    pub note: String,
}

#[derive(Default)]
pub struct Tools {
    pub settings: Option<Prefs>,
    pub open: Vec<Win>,
    pub calc: std::collections::HashMap<u8, Calc>,
    pub ged: Option<GedEdit>,
    pub edit_cache: Option<EditBuf>,
    pub edit_sel: Option<usize>,
}

impl Tools {
    pub fn open(&mut self, w: Win) {
        if !self.open.contains(&w) {
            self.open.push(w);
        }
    }

    pub fn open_ged(&mut self, path: Option<PathBuf>, ged: GedFile) {
        self.ged = Some(GedEdit { path, ged, dirty: false, msg: None });
    }
}

fn num_in(ui: &mut Ui, v: &mut f64, lo: f64, hi: f64) -> bool {
    ui.add(egui::DragValue::new(v).range(lo..=hi).speed(0.5).max_decimals(1)).changed()
}

fn params_in(ui: &mut Ui, p: &mut [i32; 4], id: &str) {
    ui.horizontal(|ui| {
        for (k, help) in [orient::P1_HELP, orient::P2_HELP, orient::P3_HELP, orient::P4_HELP].iter().enumerate() {
            ui.label(format!("P{}", k + 1));
            let opts: &[i32] = if k == 0 || k == 2 { &[12, 3, 6, 9] } else { &[0, 90] };
            egui::ComboBox::from_id_salt((id, k)).width(46.0).selected_text(p[k].to_string()).show_ui(ui, |ui| {
                for o in opts {
                    ui.selectable_value(&mut p[k], *o, o.to_string());
                }
            });
            info_icon(ui, help);
        }
    });
}

pub fn windows(app: &mut App, ctx: &egui::Context, _pal: &Pal) {
    settings_window(app, ctx);
    let open = app.tools.open.clone();
    for w in open {
        // the records table has its own window below (it needs the whole app, not a calculator)
        if matches!(w, Win::Records) {
            continue;
        }
        let mut keep = true;
        let title = match w {
            Win::Rotation => "Coordinate system rotation",
            Win::Plane => "Plane from 2 lineations",
            Win::Angle => "Angle between vectors",
            Win::Inclination => "Magnetic inclination",
            Win::Vgp => "VGP calculator",
            Win::About => "About ARM Studio",
            Win::Records => "Specimen records", // unreachable: skipped in the loop above
        };
        let default_p = app.prefs.sym.default_params;
        let (lat, lon) = (app.prefs.site_lat, app.prefs.site_lon);
        let c = app.tools.calc.entry(w as u8).or_insert_with(|| Calc { p: default_p, a: [0.0; 8], out: String::new() });
        if w == Win::Vgp && c.a[3] == 0.0 && c.a[4] == 0.0 {
            c.a[3] = lat;
            c.a[4] = lon;
        }
        let k = w as usize as f32;
        egui::Window::new(title).open(&mut keep).resizable(false).collapsible(false).default_pos([260.0 + 40.0 * k, 90.0 + 36.0 * k]).show(ctx, |ui| match w {
            Win::Rotation => rotation(ui, c),
            Win::Plane => plane(ui, c),
            Win::Angle => angle_win(ui, c),
            Win::Inclination => inclination(ui, c),
            Win::Vgp => vgp_win(ui, c),
            Win::About => about(ui),
            Win::Records => {}, // unreachable: skipped in the loop above
        });
        if !keep {
            app.tools.open.retain(|x| *x != w);
        }
    }
    records_window(app, ctx);
    ged_window(app, ctx);
}

/// The table of the current cube's records (the old right-column list), as a window of its own.
fn records_window(app: &mut App, ctx: &egui::Context) {
    if !app.tools.open.contains(&Win::Records) {
        return;
    }
    let mut keep = true;
    egui::Window::new("Specimen records (table of the current cube)").open(&mut keep).resizable(true).default_pos([420.0, 120.0]).show(ctx, |ui| {
        ui.set_width(420.0);
        app.records_list(ui);
    });
    if !keep {
        app.tools.open.retain(|x| *x != Win::Records);
    }
}

fn result(ui: &mut Ui, t: &str) {
    if !t.is_empty() {
        egui::Frame::group(ui.style()).fill(ui.visuals().extreme_bg_color).show(ui, |ui| {
            ui.label(RichText::new(t).monospace().color(egui::Color32::from_rgb(0x4c, 0xe0, 0x6a)));
        });
    }
}

fn rotation(ui: &mut Ui, c: &mut Calc) {
    ui.label("A direction in specimen coordinates and the specimen's orientation; the direction is given in every coordinate system that the entered values allow.");
    egui::Grid::new("rot").num_columns(4).show(ui, |ui| {
        ui.label("Dec (spec)");
        num_in(ui, &mut c.a[0], 0.0, 360.0);
        ui.label("Inc (spec)");
        num_in(ui, &mut c.a[1], -90.0, 90.0);
        ui.end_row();
        ui.label("Azimuth");
        num_in(ui, &mut c.a[2], 0.0, 360.0);
        ui.label("Dip / plunge");
        num_in(ui, &mut c.a[3], 0.0, 90.0);
        ui.end_row();
        ui.label("Bedding");
        num_in(ui, &mut c.a[4], 0.0, 360.0);
        ui.label("Dip");
        num_in(ui, &mut c.a[5], 0.0, 90.0);
        ui.end_row();
        ui.label("Fold axis trend");
        num_in(ui, &mut c.a[6], 0.0, 360.0);
        ui.label("Plunge");
        num_in(ui, &mut c.a[7], 0.0, 90.0);
        ui.end_row();
    });
    params_in(ui, &mut c.p, "rotp");
    if ui.button("Calculate").clicked() {
        let nz = |a: f64, b: f64| if a == 0.0 && b == 0.0 { None } else { Some((a, b)) };
        let o = Orientation { params: OrientParams { p: c.p }, spec: Some((c.a[2], c.a[3])), bedding: nz(c.a[4], c.a[5]), fold: nz(c.a[6], c.a[7]) };
        let v = from_di(c.a[0], c.a[1]);
        let mut t = String::new();
        for k in Coord::ALL {
            if let Some(m) = o.matrix(k) {
                let (d, i) = to_di(mat_vec(&m, v));
                t += &format!("{:<5} Dec {d:6.1}  Inc {i:6.1}\n", k.label());
            }
        }
        c.out = t.trim_end().into();
    }
    result(ui, &c.out);
}

fn plane(ui: &mut Ui, c: &mut Calc) {
    ui.label("Two lineations lying in a plane (trend / plunge); the plane through both is given.");
    egui::Grid::new("pl").num_columns(4).show(ui, |ui| {
        ui.label("Trend 1");
        num_in(ui, &mut c.a[0], 0.0, 360.0);
        ui.label("Plunge 1");
        num_in(ui, &mut c.a[1], -90.0, 90.0);
        ui.end_row();
        ui.label("Trend 2");
        num_in(ui, &mut c.a[2], 0.0, 360.0);
        ui.label("Plunge 2");
        num_in(ui, &mut c.a[3], -90.0, 90.0);
        ui.end_row();
    });
    if ui.button("Calculate").clicked() {
        let n = cross(from_di(c.a[0], c.a[1]), from_di(c.a[2], c.a[3]));
        if norm(n) < 1e-9 {
            c.out = "The lineations are parallel: no single plane.".into();
        } else {
            let pole = lower(unit(n));
            let (pd, pi) = to_di(pole);
            let dd = wrap360(pd + 180.0);
            let dip = 90.0 - pi;
            c.out = format!("Dip direction / dip  {dd:.1} / {dip:.1}\nStrike (RHR) / dip   {:.1} / {dip:.1}\nPole                 {pd:.1} / {pi:.1}", wrap360(dd - 90.0));
        }
    }
    result(ui, &c.out);
}

fn angle_win(ui: &mut Ui, c: &mut Calc) {
    egui::Grid::new("ang").num_columns(4).show(ui, |ui| {
        ui.label("Dec1");
        num_in(ui, &mut c.a[0], 0.0, 360.0);
        ui.label("Inc1");
        num_in(ui, &mut c.a[1], -90.0, 90.0);
        ui.end_row();
        ui.label("Dec2");
        num_in(ui, &mut c.a[2], 0.0, 360.0);
        ui.label("Inc2");
        num_in(ui, &mut c.a[3], -90.0, 90.0);
        ui.end_row();
    });
    ui.horizontal(|ui| {
        if ui.button("Calculate").clicked() {
            c.out = format!("Angle  {:.1}°", angle(from_di(c.a[0], c.a[1]), from_di(c.a[2], c.a[3])));
        }
        if ui.button("Clear").clicked() {
            c.a = [0.0; 8];
            c.out.clear();
        }
    });
    result(ui, &c.out);
}

fn inclination(ui: &mut Ui, c: &mut Calc) {
    ui.label("Inclination of a geocentric axial dipole field: tan I = 2 tan (latitude).");
    ui.horizontal(|ui| {
        ui.label("Latitude");
        num_in(ui, &mut c.a[0], -90.0, 90.0);
        if ui.button("→").on_hover_text("Inclination from latitude").clicked() {
            c.a[1] = stats::inc_from_lat(c.a[0]);
        }
        if ui.button("←").on_hover_text("Latitude from inclination").clicked() {
            c.a[0] = stats::lat_from_inc(c.a[1]);
        }
        ui.label("Inclination");
        num_in(ui, &mut c.a[1], -90.0, 90.0);
    });
}

fn vgp_win(ui: &mut Ui, c: &mut Calc) {
    egui::Grid::new("vgp").num_columns(4).show(ui, |ui| {
        ui.label("Dec");
        num_in(ui, &mut c.a[0], 0.0, 360.0);
        ui.label("Inc");
        num_in(ui, &mut c.a[1], -90.0, 90.0);
        ui.end_row();
        ui.label("a95");
        num_in(ui, &mut c.a[2], 0.0, 180.0);
        ui.label("");
        ui.label("");
        ui.end_row();
        ui.label("Site Lat");
        num_in(ui, &mut c.a[3], -90.0, 90.0);
        ui.label("Site Lon");
        num_in(ui, &mut c.a[4], -180.0, 360.0);
        ui.end_row();
    });
    if ui.button("Calculate").clicked() {
        let v = stats::vgp(c.a[0], c.a[1], c.a[2], c.a[3], c.a[4]);
        let a = v.antipode();
        c.out = format!("Pole Lat {:.1}  Pole Lon {:.1}  PaleoLat {:.1}\ndp {:.1}  dm {:.1}\nAntipode {:.1} / {:.1}", v.pole_lat, v.pole_lon, v.paleolat, v.dp, v.dm, a.pole_lat, a.pole_lon);
    }
    result(ui, &c.out);
}

fn about(ui: &mut Ui) {
    ui.heading("ARM Studio");
    ui.label("A companion to AGICO's Remasoft 3.0, the program this work is built on and owes everything to. It is not a replacement for it.");
    ui.label(format!("Version {}  (updates: top right of the menu bar)", env!("CARGO_PKG_VERSION")));
    ui.label("Reads and writes .jr6, .jra, .rs3, .ged and .rsf files, plus an AIRM / AARM anisotropy page compared with .ams.");
    ui.label(RichText::new("Remasoft, Rema6 and Safyr are products of AGICO, Brno. This project is not affiliated with or endorsed by AGICO.").weak());
    ui.separator();
    ui.label(RichText::new(format!("Settings: {}", crate::prefs::config_dir().display())).small().weak());
}

fn settings_window(app: &mut App, ctx: &egui::Context) {
    let Some(mut s) = app.tools.settings.take() else { return };
    let mut open = true;
    let mut apply = false;
    let mut cancel = false;
    egui::Window::new("Settings").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
        ui.label(RichText::new("Spherical projection").strong());
        ui.horizontal(|ui| {
            ui.radio_value(&mut s.proj, Proj::Lambert, "Equal area (Schmidt / Lambert)");
            ui.radio_value(&mut s.proj, Proj::Wulff, "Equal angle (Wulff)");
        });
        ui.label(RichText::new("Orthogonal projection (Zijderveld)").strong());
        ui.horizontal(|ui| {
            ui.checkbox(&mut s.zijd.north_top, "North (X) up");
            ui.checkbox(&mut s.zijd.vertical_we, "Vertical plane W-E (else N-S)");
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Symbols in JR6 step names").strong());
            info_icon(ui, "How the steps of JR6 files are read: the name of the natural remanence, the letters before an AF field or a temperature and the units shown. Principal components and great circles saved to a specimen file get the prefix given here.");
        });
        let sym = &mut s.sym;
        egui::Grid::new("sym").num_columns(4).show(ui, |ui| {
            ui.label("NRM");
            ui.add(egui::TextEdit::singleline(&mut sym.nrm).desired_width(80.0));
            ui.label("PC prefix");
            ui.add(egui::TextEdit::singleline(&mut sym.pc_prefix).desired_width(80.0));
            ui.end_row();
            ui.label("NRM (AF)");
            ui.add(egui::TextEdit::singleline(&mut sym.nrm_af).desired_width(80.0));
            ui.label("GC prefix");
            ui.add(egui::TextEdit::singleline(&mut sym.gc_prefix).desired_width(80.0));
            ui.end_row();
            ui.label("NRM (thermal)");
            ui.add(egui::TextEdit::singleline(&mut sym.nrm_th).desired_width(80.0));
            ui.label("M unit");
            ui.add(egui::TextEdit::singleline(&mut sym.m_unit).desired_width(80.0));
            ui.end_row();
            ui.label("AF prefix");
            ui.add(egui::TextEdit::singleline(&mut sym.af_prefix).desired_width(80.0));
            ui.label("AF unit");
            ui.add(egui::TextEdit::singleline(&mut sym.af_unit).desired_width(80.0));
            ui.end_row();
            ui.label("Thermal prefix");
            ui.add(egui::TextEdit::singleline(&mut sym.th_prefix).desired_width(80.0));
            ui.label("Thermal unit");
            ui.add(egui::TextEdit::singleline(&mut sym.th_unit).desired_width(80.0));
            ui.end_row();
            ui.label("k unit");
            ui.add(egui::TextEdit::singleline(&mut sym.k_unit).desired_width(80.0));
            ui.end_row();
        });
        ui.label(RichText::new("Default orientation parameters (for .jra files)").strong());
        params_in(ui, &mut s.sym.default_params, "defp");
        ui.label(RichText::new("Default site").strong());
        ui.horizontal(|ui| {
            ui.label("Latitude");
            ui.add(egui::DragValue::new(&mut s.site_lat).range(-90.0..=90.0).speed(0.1).max_decimals(2));
            ui.label("Longitude");
            ui.add(egui::DragValue::new(&mut s.site_lon).range(-180.0..=360.0).speed(0.1).max_decimals(2));
        });
        ui.separator();
        ui.checkbox(&mut s.update_check, "Look for a new version at start").on_hover_text("When on, the program asks github.com once at start whether a newer release exists (nothing about you or your data is sent). The result is shown at the top right.");
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("OK").clicked() {
                apply = true;
            }
            if ui.button("Cancel").clicked() {
                cancel = true;
            }
            if ui.button("Defaults").clicked() {
                let keep = s.clone();
                s = Prefs { browser_dir: keep.browser_dir, open_dir: keep.open_dir, out_dir: keep.out_dir, group_dir: keep.group_dir, win: keep.win, dark: keep.dark, ..Prefs::default() };
            }
        });
    });
    if apply {
        app.prefs = s;
    } else if open && !cancel {
        app.tools.settings = Some(s);
    }
}

fn ged_window(app: &mut App, ctx: &egui::Context) {
    let Some(mut g) = app.tools.ged.take() else { return };
    let mut open = true;
    let title = match &g.path {
        Some(p) => format!("Geological file - {}{}", p.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default(), if g.dirty { " *" } else { "" }),
        None => format!("Geological file - new{}", if g.dirty { " *" } else { "" }),
    };
    let mut save_as = false;
    let mut save = false;
    egui::Window::new(title).id(egui::Id::unique("ged_win")).open(&mut open).default_size([760.0, 420.0]).resizable(true).show(ctx, |ui| {
        let before = g.ged.clone();
        egui::Grid::new("ged_head").num_columns(6).show(ui, |ui| {
            ui.label("Site");
            ui.add(egui::TextEdit::singleline(&mut g.ged.site).desired_width(120.0).char_limit(16));
            ui.label("Latitude");
            ui.add(egui::TextEdit::singleline(&mut g.ged.latitude).desired_width(60.0).char_limit(7));
            ui.label("Longitude");
            ui.add(egui::TextEdit::singleline(&mut g.ged.longitude).desired_width(60.0).char_limit(7));
            ui.end_row();
            for (k, l) in ["Rock type", "Stratigraphy", "Lithology", "Region"].iter().enumerate() {
                ui.label(*l);
                ui.add(egui::TextEdit::singleline(&mut g.ged.rock[k]).desired_width(60.0).char_limit(4));
                if k % 3 == 2 {
                    ui.end_row();
                }
            }
            ui.end_row();
        });
        ui.horizontal(|ui| {
            for (k, help) in [orient::P1_HELP, orient::P2_HELP, orient::P3_HELP, orient::P4_HELP].iter().enumerate() {
                ui.label(format!("OP{}", k + 1));
                let opts: &[u16] = if k == 0 || k == 2 { &[12, 3, 6, 9] } else { &[0, 90] };
                egui::ComboBox::from_id_salt(("gedop", k)).width(46.0).selected_text(g.ged.op[k].to_string()).show_ui(ui, |ui| {
                    for o in opts {
                        ui.selectable_value(&mut g.ged.op[k], *o, o.to_string());
                    }
                });
                info_icon(ui, help);
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Specimens (n={})", g.ged.rows.len())).strong());
            info_icon(ui, "Per specimen: the sampling direction (azimuth and dip / plunge of the specimen, as the orientation parameters say), then up to two planes and lineations with a one-character code each. Plane 1 is used as the bedding and lineation 1 as the fold axis when the data are imported into specimens.");
            if ui.button("Add specimen").clicked() {
                let n = g.ged.rows.len() + 1;
                g.ged.rows.push(GedRow::new(&format!("S{n}")));
            }
        });
        let mut del = None;
        egui::ScrollArea::both().auto_shrink([false, false]).max_height(ui.available_height() - 40.0).show(ui, |ui| {
            egui::Grid::new("ged_rows").striped(true).num_columns(15).show(ui, |ui| {
                for h in ["Name", "Az", "Dip", "C1", "Fol1 dir", "dip", "L1", "Lin1 tr", "pl", "C2", "Fol2 dir", "dip", "L2", "Lin2 tr", "pl"] {
                    ui.label(RichText::new(h).strong());
                }
                ui.label("");
                ui.end_row();
                for (i, r) in g.ged.rows.iter_mut().enumerate() {
                    ui.add(egui::TextEdit::singleline(&mut r.name).desired_width(90.0).char_limit(12));
                    let dv = |ui: &mut Ui, v: &mut f64| {
                        ui.add(egui::DragValue::new(v).range(-360.0..=360.0).speed(0.5).max_decimals(1));
                    };
                    let code = |ui: &mut Ui, c: &mut char| {
                        let mut s = c.to_string();
                        if ui.add(egui::TextEdit::singleline(&mut s).desired_width(16.0).char_limit(1)).changed() {
                            *c = s.chars().next().unwrap_or('0');
                        }
                    };
                    dv(ui, &mut r.sampling[0]);
                    dv(ui, &mut r.sampling[1]);
                    code(ui, &mut r.codes[0]);
                    dv(ui, &mut r.fol1[0]);
                    dv(ui, &mut r.fol1[1]);
                    code(ui, &mut r.codes[1]);
                    dv(ui, &mut r.lin1[0]);
                    dv(ui, &mut r.lin1[1]);
                    code(ui, &mut r.codes[2]);
                    dv(ui, &mut r.fol2[0]);
                    dv(ui, &mut r.fol2[1]);
                    code(ui, &mut r.codes[3]);
                    dv(ui, &mut r.lin2[0]);
                    dv(ui, &mut r.lin2[1]);
                    if ui.small_button("✕").on_hover_text("Remove this specimen from the list").clicked() {
                        del = Some(i);
                    }
                    ui.end_row();
                }
            });
        });
        if let Some(i) = del {
            g.ged.rows.remove(i);
        }
        if g.ged != before {
            g.dirty = true;
        }
        ui.horizontal(|ui| {
            if ui.add_enabled(g.path.is_some(), egui::Button::new("Save")).clicked() {
                save = true;
            }
            if ui.button("Save as ...").clicked() {
                save_as = true;
            }
            if ui.button("Open ...").clicked() {
                let mut dlg = crate::fdialog::FileDialog::new().set_title("Open geological file").add_filter("GED files (*.ged)", &["ged", "GED"]);
                if let Some(d) = app.prefs.open_dir.clone() {
                    dlg = dlg.set_directory(d);
                }
                if let Some(p) = dlg.pick_file() {
                    match std::fs::read(&p).map(|b| arm_core::rs3::decode_text(&b)).map_err(|e| e.to_string()).and_then(|t| GedFile::parse(&t)) {
                        Ok(ng) => {
                            g.ged = ng;
                            g.path = Some(p);
                            g.dirty = false;
                        }
                        Err(e) => g.msg = Some(format!("{}: {e}", p.display())),
                    }
                }
            }
        });
        if let Some(m) = &g.msg {
            ui.label(RichText::new(m).color(egui::Color32::from_rgb(0xe0, 0x50, 0x50)));
        }
    });
    if save_as {
        let mut dlg = crate::fdialog::FileDialog::new().set_title("Save geological file").add_filter("GED files (*.ged)", &["ged"]).set_file_name(format!("{}.ged", if g.ged.site.trim().is_empty() { "site" } else { g.ged.site.trim() }));
        if let Some(d) = app.prefs.out_dir.clone().or_else(|| app.prefs.open_dir.clone()) {
            dlg = dlg.set_directory(d);
        }
        if let Some(p) = dlg.save_file() {
            g.path = Some(p);
            save = true;
        }
    }
    if save {
        if let Some(p) = g.path.clone() {
            match std::fs::write(&p, arm_core::rs3::encode_text(&g.ged.to_text())) {
                Ok(()) => {
                    g.dirty = false;
                    g.msg = None;
                }
                Err(e) => g.msg = Some(format!("{}: {e}", p.display())),
            }
        }
    }
    if open {
        app.tools.ged = Some(g);
    }
}

// ------------------------------------------------------------ Edit data tab

fn pair_text(p: Option<(f64, f64)>) -> (String, String) {
    p.map(|(a, b)| (format!("{a}"), format!("{b}"))).unwrap_or_default()
}

fn pair_parse(p: &(String, String)) -> Result<Option<(f64, f64)>, String> {
    if p.0.trim().is_empty() && p.1.trim().is_empty() {
        return Ok(None);
    }
    let a = parse_number(&p.0).ok_or_else(|| format!("'{}' is not a number", p.0))?;
    let b = parse_number(&p.1).ok_or_else(|| format!("'{}' is not a number", p.1))?;
    Ok(Some((a, b)))
}

fn buf_of(sp: &Specimen) -> EditBuf {
    let h = &sp.header;
    EditBuf {
        fields: [h.name.clone(), h.site.clone(), h.latitude.clone(), h.longitude.clone(), h.height.clone(), h.rock.clone(), h.age.clone(), h.formation.clone()],
        spec: pair_text(h.orient.spec),
        bed: pair_text(h.orient.bedding),
        fold: pair_text(h.orient.fold),
        p: h.orient.params.p,
        note: h.note.clone(),
    }
}

pub fn edit_tab(app: &mut App, ui: &mut Ui) {
    let Some(sp) = app.cur_spec().cloned() else { return };
    if app.tools.edit_cache.is_none() {
        app.tools.edit_cache = Some(buf_of(&sp));
    }
    let mut b = app.tools.edit_cache.clone().unwrap();
    let mut apply = false;
    let mut err = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Specimen header").strong());
        info_icon(ui, "Changes are kept in memory until Save writes the specimen file. Changing the orientation recomputes the directions in the geographic and tectonic systems.");
    });
    egui::Grid::new("hdr").num_columns(8).show(ui, |ui| {
        for (k, l) in ["Name", "Site", "Latitude", "Longitude", "Height", "Rock", "Age", "Formation"].iter().enumerate() {
            ui.label(*l);
            if ui.add(egui::TextEdit::singleline(&mut b.fields[k]).desired_width(120.0)).changed() {
                apply = true;
            }
            if k % 4 == 3 {
                ui.end_row();
            }
        }
        ui.label("Specimen az / dip");
        apply |= ui.add(egui::TextEdit::singleline(&mut b.spec.0).desired_width(56.0)).changed();
        apply |= ui.add(egui::TextEdit::singleline(&mut b.spec.1).desired_width(56.0)).changed();
        ui.label("");
        ui.label("Bedding");
        apply |= ui.add(egui::TextEdit::singleline(&mut b.bed.0).desired_width(56.0)).changed();
        apply |= ui.add(egui::TextEdit::singleline(&mut b.bed.1).desired_width(56.0)).changed();
        ui.label("");
        ui.end_row();
        ui.label("Fold axis");
        apply |= ui.add(egui::TextEdit::singleline(&mut b.fold.0).desired_width(56.0)).changed();
        apply |= ui.add(egui::TextEdit::singleline(&mut b.fold.1).desired_width(56.0)).changed();
        ui.label("");
        ui.label("Note");
        apply |= ui.add(egui::TextEdit::singleline(&mut b.note).desired_width(260.0)).changed();
        ui.end_row();
    });
    let before = b.p;
    params_in(ui, &mut b.p, "editp");
    apply |= before != b.p;
    if apply {
        match (pair_parse(&b.spec), pair_parse(&b.bed), pair_parse(&b.fold)) {
            (Ok(s), Ok(be), Ok(f)) => {
                if let Some(x) = app.cur_spec_mut() {
                    let h = &mut x.header;
                    let o_old = h.orient;
                    let [n, si, la, lo, he, ro, ag, fo] = b.fields.clone();
                    h.name = n;
                    h.site = si;
                    h.latitude = la;
                    h.longitude = lo;
                    h.height = he;
                    h.rock = ro;
                    h.age = ag;
                    h.formation = fo;
                    h.note = b.note.clone();
                    h.orient = Orientation { params: OrientParams { p: b.p }, spec: s, bedding: be, fold: f };
                    if h.orient != o_old {
                        x.clear_stored();
                    }
                }
                app.edit_dirty = true;
            }
            (a, c, d) => err = a.err().or(c.err()).or(d.err()),
        }
    }
    app.tools.edit_cache = Some(b);
    if let Some(e) = err {
        ui.label(RichText::new(e).color(egui::Color32::from_rgb(0xe0, 0x50, 0x50)));
    }
    ui.horizontal(|ui| {
        if ui.button("Import geological data ...").clicked() {
            app.import_ged_current();
        }
        if ui.button("Import susceptibility ...").clicked() {
            app.import_susceptibility(false);
        }
        let sel = app.tools.edit_sel;
        if ui.add_enabled(sel.is_some(), egui::Button::new("Delete record")).on_hover_text("Removes the selected record (in memory until Save)").clicked() {
            if let (Some(i), Some(x)) = (sel, app.cur_spec_mut()) {
                if i < x.records.len() {
                    x.records.remove(i);
                    app.sel = vec![false; x.records.len()];
                    app.edit_dirty = true;
                }
            }
            app.tools.edit_sel = None;
        }
        let save = egui::Button::new(if app.edit_dirty { "Save *" } else { "Save" });
        if ui.add_enabled(app.edit_dirty && app.mode == Mode::Browser, save).on_hover_text("Writes the specimen file").clicked() {
            app.save_current();
            app.tools.edit_cache = None;
        }
        if ui.add_enabled(app.edit_dirty, egui::Button::new("Discard changes")).clicked() {
            if let Some(i) = app.br_cur {
                app.select_file(i);
            }
        }
    });
    ui.separator();
    let Some(sp) = app.cur_spec().cloned() else { return };
    let c = app.eff_coord(&sp);
    let mut note_edit: Option<(usize, String)> = None;
    egui::ScrollArea::both().id_salt("edit_recs").auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new("recs").striped(true).num_columns(10).show(ui, |ui| {
            for h in ["#", "Type", "State", &format!("M [{}]", sp.m_unit), &format!("Dec ({})", c.label()), "Inc", "Prec", &format!("K [{}]", sp.k_unit), "Limits", "Note"] {
                ui.label(RichText::new(h).strong());
            }
            ui.end_row();
            for (i, r) in sp.records.iter().enumerate() {
                if ui.add(egui::Button::selectable(app.tools.edit_sel == Some(i), format!("{}", i + 1))).clicked() {
                    app.tools.edit_sel = if app.tools.edit_sel == Some(i) { None } else { Some(i) };
                }
                ui.label(r.kind.id().to_string());
                ui.label(&r.state);
                ui.label(arm_core::vbfmt::vb_single(r.m));
                let (d, inc) = crate::app::fmt_di(sp.dir_in(i, c));
                ui.label(d);
                ui.label(inc);
                ui.label(format!("{:.1}", r.prec));
                ui.label(r.k.map(|k| format!("{k}")).unwrap_or_default());
                ui.label(if r.limit1.is_empty() { String::new() } else { format!("{} - {}", r.limit1, r.limit2) });
                let mut n = r.note.clone();
                if ui.add(egui::TextEdit::singleline(&mut n).desired_width(140.0)).changed() {
                    note_edit = Some((i, n));
                }
                ui.end_row();
            }
        });
    });
    if let Some((i, n)) = note_edit {
        if let Some(x) = app.cur_spec_mut() {
            x.records[i].note = n;
            app.edit_dirty = true;
        }
    }
    let _ = Vec2::ZERO;
}
