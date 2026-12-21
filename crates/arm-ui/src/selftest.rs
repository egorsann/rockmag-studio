//! `arm-studio --selftest <report>`: the headless walk through every page, tab and window of the program, with a
//! monkey that clicks, drags, scrolls and types at random over the whole run (the AMS Studio pattern). It opens no
//! window: frames are driven with `App::frame_guarded`, so a panic in any step is caught, reported and carried on.

use crate::app::{App, Mode, Tab};
use arm_core::orient::Coord;
use crate::prefs::Prefs;
use egui::{pos2, Pos2, Rect, Vec2};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;

struct Harness {
    ctx: egui::Context,
    app: App,
    t: f64,
    report: String,
    fails: usize,
    steps: usize,
    /// Panics the guarded frames caught, in order.
    panics: Vec<String>,
    seen: usize,
    /// Events for the next frames (the monkey).
    queue: VecDeque<Vec<egui::Event>>,
    seed: u64,
}

fn lcg(seed: &mut u64) -> f64 {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    ((*seed >> 33) as f64) / ((1u64 << 31) as f64)
}

/// The headless walk; the number of failed steps.
pub fn run(out: &Path) -> usize {
    crate::fdialog::block_dialogs(true);
    let h = Harness::new();
    std::fs::write(out, h.report()).unwrap_or(());
    h.fails
}

impl Harness {
    fn new() -> Harness {
        let ctx = egui::Context::default();
        crate::app::apply_style(&ctx, true);
        ctx.add_font_provider(Arc::new(egui_system_font_provider::SystemFontProvider::new()));
        // made-up data of its own, in a scratch folder that is never cleaned up by the program
        let dir = std::env::temp_dir().join(format!("arm-studio-selftest-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0)));
        if let Err(e) = arm_core::demo::write_all(&dir) {
            return Harness {
                ctx,
                app: App::create(Prefs::default()),
                t: 0.0,
                report: format!("FAIL  the demo data could not be written: {e}\n"),
                fails: 1,
                steps: 1,
                panics: vec![],
                seen: 0,
                queue: VecDeque::new(),
                seed: 1,
            };
        }
        let prefs = Prefs { browser_dir: Some(dir.clone()), ..Default::default() };
        let mut app = App::create(prefs);
        let demo_dir = dir.clone();
        app.set_browser_dir(dir);
        let mut h = Harness { ctx, app, t: 0.0, report: String::new(), fails: 0, steps: 0, panics: vec![], seen: 0, queue: VecDeque::new(), seed: 20261212 };
        // ---- the last session comes back: folder, opened file and the page it was left on
        {
            let mut cands: Vec<std::path::PathBuf> = std::fs::read_dir(&demo_dir)
                .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).collect())
                .unwrap_or_else(|_| Vec::new())
                .into_iter()
                .filter(|p| matches!(p.extension().and_then(|x| x.to_str()), Some("jr6") | Some("rs3")))
                .collect();
            cands.sort();
            match cands.first().cloned() {
                Some(file) => {
                    let prefs2 = Prefs { browser_dir: Some(demo_dir), file: Some(file.clone()), page: Some("preview:pca:tilt".into()), ..Default::default() };
                    h.step("the last session comes back (file and page)", move |_| {
                        let app2 = App::create(prefs2);
                        let back = app2.br_cur.and_then(|i| app2.br_files.get(i).cloned());
                        assert_eq!(back.as_ref(), Some(&file), "the file of the last session did not come back");
                        assert!(app2.mode == Mode::Browser && app2.tab == Tab::Pca && app2.coord == arm_core::orient::Coord::Tilt, "the page did not come back: {:?} {:?} {:?}", app2.mode, app2.tab, app2.coord);
                    });
                }
                None => h.step("the last session comes back (file and page)", |_| panic!("no jr6/rs3 in the demo folder")),
            }
        }
        // ---- the rubber band picks the markers inside it, narrowed by the modifier (pure check)
        {
            let hits = vec![
                (egui::pos2(10.0, 10.0), 1u8, 3usize, 0usize),
                (egui::pos2(50.0, 50.0), 1, 7, 1),
                (egui::pos2(50.0, 50.0), 8, usize::MAX, usize::MAX),
            ];
            let r = egui::Rect::from_two_pos(egui::pos2(0.0, 0.0), egui::pos2(60.0, 60.0));
            h.step("the rubber band picks what is inside it", move |_| {
                assert_eq!(crate::app::band_pick(&hits, r, [true, true]), vec![3, 7]);
                assert_eq!(crate::app::band_pick(&hits, r, [true, false]), vec![3, 7]);
                assert!(crate::app::band_pick(&hits, r, [false, true]).is_empty());
            });
        }
        {
            // the anisotropy page's net uses the same picker: its hits carry a tensor index and an axis kind,
            // bit 1 for the specimen's own markers and bit 4 for the AMS comparison axes
            let ahits = vec![(Pos2::new(10.0, 10.0), 1u8, 2usize, 0usize), (Pos2::new(500.0, 500.0), 4, 5, 1), (Pos2::new(20.0, 30.0), 1, 2, usize::MAX), (Pos2::new(30.0, 40.0), 1, 9usize, usize::MAX)];
            let ar = Rect::from_two_pos(Pos2::ZERO, Pos2::new(60.0, 60.0));
            h.step("the anisotropy net's rubber band picks the tensors inside it", move |_| {
                assert_eq!(crate::app::band_pick(&ahits, ar, [true, true]), vec![2, 9]);
                assert_eq!(crate::app::band_pick(&ahits, ar, [false, true]), Vec::<usize>::new());
                assert!(crate::app::nearest_hit(&ahits, Some(Pos2::new(15.0, 15.0))).is_some());
                // the K-axis mask: no modifier takes every axis and the measured directions, Ctrl only K1 ...
                assert_eq!(crate::app::k_axis_mask(egui::Modifiers::NONE), [true, true, true]);
                assert_eq!(crate::app::k_axis_mask(egui::Modifiers { ctrl: true, ..Default::default() }), [true, false, false]);
                assert_eq!(crate::app::k_axis_mask(egui::Modifiers { shift: true, ..Default::default() }), [false, false, true]);
                assert_eq!(crate::app::aniso_band_pick(&ahits, ar, [true, true, true]), vec![2, 9]);
                assert_eq!(crate::app::aniso_band_pick(&ahits, ar, [true, false, false]), vec![2]);
                assert_eq!(crate::app::aniso_band_pick(&ahits, ar, [false, true, false]), Vec::<usize>::new());
            });
        }
        h.step("the stereonet zoom scales the net and clamps at MAX_ZOOM", move |_| {
            let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 400.0));
            let mut v = crate::plots::NetView::default();
            assert!(!v.is_zoomed());
            let flat = crate::plots::net_in_rect(rect, crate::plots::Proj::Lambert, &v);
            v.zoom_about(rect, egui::pos2(300.0, 100.0), 2.0);
            assert!(v.is_zoomed() && (v.zoom - 2.0).abs() < 1e-4);
            let zoomed = crate::plots::net_in_rect(rect, crate::plots::Proj::Lambert, &v);
            assert!((zoomed.r / flat.r - v.zoom).abs() < 1e-3, "the radius follows the zoom");
            for _ in 0..40 {
                v.zoom_about(rect, egui::pos2(300.0, 100.0), 2.0);
            }
            assert!((v.zoom - crate::plots::NetView::MAX_ZOOM).abs() < 1e-3, "the zoom clamps");
            v.reset();
            assert_eq!(v, crate::plots::NetView::default());
        });
        h.step("esc clears what the bands picked", move |app| {
            app.sel.resize(4, false);
            app.sel[1] = true;
            app.aniso.picked = vec![0];
            app.clear_selections();
            assert!(app.sel.iter().all(|s| !s));
            assert!(app.aniso.picked.is_empty());
        });
        h.walk();
        h
    }

    fn frames(&mut self, n: usize, size: Vec2) {
        for _ in 0..n {
            let events = self.queue.pop_front().unwrap_or_default();
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(self.t), events, ..Default::default() };
            self.t += 0.02;
            let app = &mut self.app;
            let mut out = self.ctx.run_ui(input, |ui| app.frame_guarded(ui));
            out.textures_delta.clear();
            let _ = self.ctx.tessellate(out.shapes, out.pixels_per_point);
            if let Some(m) = crate::crash::take_last() {
                self.seen += 1;
                self.panics.push(m);
            }
        }
    }

    fn step(&mut self, name: &str, f: impl FnOnce(&mut App)) {
        self.steps += 1;
        let before = self.panics.len();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&mut self.app)));
        let mut problem = r.err().map(|_| crate::crash::take_last().unwrap_or_else(|| "panic".into()));
        self.frames(4, Vec2::new(1400.0, 900.0));
        if problem.is_none() && self.panics.len() > before {
            problem = Some(self.panics[before..].join(" || "));
        }
        match problem {
            None => self.report.push_str(&format!("ok    {name}\n")),
            Some(p) => {
                self.fails += 1;
                self.report.push_str(&format!("FAIL  {name}: {}\n", p.replace('\n', " | ")));
            }
        }
    }

    /// Random clicks, drags, wheel turns and keys over the whole program.
    fn monkey(&mut self, rounds: usize) {
        let sizes = [Vec2::new(1400.0, 900.0), Vec2::new(960.0, 600.0), Vec2::new(1700.0, 1000.0)];
        let keys = [egui::Key::Q, egui::Key::E, egui::Key::W, egui::Key::Escape, egui::Key::ArrowRight, egui::Key::ArrowLeft];
        for _ in 0..rounds {
            let size = sizes[(lcg(&mut self.seed) * sizes.len() as f64) as usize % sizes.len()];
            let mut events = vec![];
            let p = pos2((lcg(&mut self.seed) * size.x as f64) as f32, (lcg(&mut self.seed) * size.y as f64) as f32);
            let f32x = |v: f64| v as f32;
            match (lcg(&mut self.seed) * 10.0) as u32 {
                0 | 1 => events.push(egui::Event::PointerMoved(p)),
                2 | 3 => {
                    events.push(egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
                    let q = p + Vec2::new(f32x(lcg(&mut self.seed) * 120.0 - 60.0), f32x(lcg(&mut self.seed) * 80.0 - 40.0));
                    events.push(egui::Event::PointerButton { pos: q, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
                }
                4 => events.push(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, f32x(lcg(&mut self.seed) * 6.0 - 3.0)), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: Default::default() }),
                5 | 6 => events.push(egui::Event::Key { key: keys[(lcg(&mut self.seed) * keys.len() as f64) as usize % keys.len()], physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }),
                _ => events.push(egui::Event::PointerMoved(p)),
            }
            self.queue.push_back(events);
            self.frames(2, size);
        }
    }

    fn walk(&mut self) {
        let demo = self.app.prefs.browser_dir.clone().unwrap_or_default();
        let af = demo.join("demo_AF.jr6");
        let airm = demo.join("demo_AIRM.jr6");
        let ams = demo.join("demo_AMS.ams");

        self.step("the program starts on the Browser page", |_| {});
        self.step("a folder of specimen files is chosen", |app| {
            assert!(app.br_files.len() >= 3, "expected the demo files, got {}", app.br_files.len());
        });
        self.step("the first file opens in Set plots", |app| {
            app.select_file(0);
            app.mode = Mode::Browser;
            app.tab = Tab::Overview;
        });
        self.step("Q / E and Shift+Q / Shift+E step the specimen", |app| {
            for d in [1, 10, -1, -10, 3] {
                app.step_specimen(d);
            }
        });
        self.step("every coordinate system is drawn", |app| {
            for c in Coord::ALL {
                if app.cur_spec().map_or(true, |s| s.header.orient.available(c)) {
                    app.coord = c;
                    app.specimen_changed();
                }
            }
        });
        self.step("limits, PCA and great-circle analyses", |app| {
            let d = app.demag_idx();
            if d.len() >= 4 {
                app.set_limits(Some(d[1]), Some(d[3]));
            }
            app.calculate_pca();
            app.calculate_gc();
        });
        self.step("the four cards of the Overview page", |app| {
            app.mode = Mode::Browser;
            app.tab = Tab::Overview;
            let tags: Vec<crate::app::PlotTag> = app.plot_marks.iter().map(|(t, _)| *t).collect();
            for t in [crate::app::PlotTag::Stereo, crate::app::PlotTag::Zijd, crate::app::PlotTag::Decay, crate::app::PlotTag::Susc] {
                assert!(tags.contains(&t), "the Overview page missed a card");
            }
        });
        self.step("the decay plot on a logarithmic axis", |app| {
            app.decay_log_y = true;
        });
        self.step("every tab of the Browser page with a specimen file open", |app| {
            app.mode = Mode::Browser;
            if let Some(i) = app.br_files.iter().position(|f| f.extension().map(|e| e == "rs3").unwrap_or(false)) {
                app.select_file(i);
            }
            for t in Tab::ALL {
                app.tab = t;
            }
        });
        self.step("the module tab with its log axes and series boxes", |app| {
            app.tab = Tab::Module;
            app.module_log_x = true;
            app.module_log_y = true;
            for k in 0..5 {
                app.module_show[k] = !app.module_show[k];
            }
        });
        self.step("the susceptibility pane switches to its table and back", |app| {
            app.tab = Tab::Overview;
            app.show_table = true;
            app.show_table = false;
        });
        self.step("the group statistics page", |app| {
            app.group.load(vec![af.clone()]);
            app.mode = Mode::Group;
            for st in app.group.states.iter_mut() {
                st.1 = true;
            }
        });
        self.step("the anisotropy page with its AMS file", |app| {
            let p = Prefs::default();
            app.aniso.load(vec![airm.clone()], &p);
            if ams.exists() {
                app.aniso.load_ams(ams.clone());
            }
            app.mode = Mode::Aniso;
        });
        self.step("geographic, out-of-phase and all-specimen toggles", |app| {
            app.aniso.geo = !app.aniso.geo;
            app.aniso.out_phase = !app.aniso.out_phase;
            app.aniso.all = !app.aniso.all;
        });
        self.step("every Tools window opens and closes", |app| {
            use crate::tools::Win::*;
            for w in [Rotation, Plane, Angle, Inclination, Vgp, About] {
                app.tools.open(w);
            }
        });
        self.step("the tools windows close again", |app| {
            app.tools.open.clear();
            app.tools.settings = Some(app.prefs.clone());
            app.tools.ged = None;
        });
        self.step("the paired trees list the folder and the cubes of a file", |app| {
            let idx = app
                .br_files
                .iter()
                .position(|p| p.file_name().map(|n| n == "demo_TH.jr6").unwrap_or(false))
                .unwrap_or(0);
            app.select_file(idx);
            let rows = app.cube_rows();
            assert_eq!(rows.len(), 4, "the demo TH file has four cubes");
        });
        self.step("ctrl-click selects cubes and the group page can use only them", |app| {
            let dir = app.prefs.browser_dir.clone().unwrap_or_default();
            app.group.load(vec![dir.join("demo_AF.jr6")]);
            for st in app.group.states.iter_mut() {
                st.1 = true;
            }
            let rows = app.cube_rows();
            assert_eq!(rows.len(), 4, "the tree lists the cubes of the open file");
            app.toggle_cube(rows[0]);
            app.toggle_cube(*rows.get(1).unwrap_or(&rows[0]));
            assert_eq!(app.sel_cubes.len(), 2, "two cubes selected");
            app.group.sel_only = true;
            app.mode = Mode::Group;
        });
        self.step("the selection restricts the group statistics", |app| {
            // the group pools specimen files (.rs3), so select the cube of the pooled file itself
            let dir = app.prefs.browser_dir.clone().unwrap_or_default();
            let rs3 = dir.join("demo_specimen.rs3");
            let idx = app.br_files.iter().position(|p| p == &rs3).unwrap_or(0);
            app.select_file(idx);
            app.sel_cubes.clear();
            let rows = app.cube_rows();
            assert!(!rows.is_empty(), "the pooled file has a cube");
            app.toggle_cube(rows[0]);
            app.group.load(vec![rs3]);
            for st in app.group.states.iter_mut() {
                st.1 = true;
            }
            let names = app.selected_cube_names();
            assert_eq!(names.len(), 1, "the selected cube is named");
            // the app refreshes this each frame on the group page; do it here too so the call below sees it
            app.group.sel_names = names.clone();
            let res = app.group.results(&app.prefs);
            assert!(!res.shown.is_empty(), "the selection matched the pooled specimens");
            assert!(
                res.shown.iter().all(|&i| names.contains(&app.group.items[i].specimen)),
                "a shown specimen is not in the selection"
            );
        });
        self.step("the page tab strip switches pages and the records window opens", |app| {
            for m in [Mode::Browser, Mode::Group, Mode::Aniso] {
                app.mode = m;
            }
            app.tools.open(crate::tools::Win::Records);
        });
        self.step("the records window closes again", |app| {
            app.tools.open.retain(|w| *w != crate::tools::Win::Records);
        });
        self.step("the Save Graphics window lists the panes of the page", |app| {
            app.mode = Mode::Browser;
            app.tab = Tab::Overview;
            app.shot_dlg = true;
        });
        self.step("a high-dpi render fails politely without wgpu", |app| {
            let marks = app.plot_marks.clone();
            if let Some((tag, r)) = marks.first() {
                let e = crate::shot::render(app, *tag, r.size(), 300.0);
                assert!(e.is_err() || (app.wgpu_rs.is_some()), "render answered unexpectedly");
            }
        });
        self.step("notices of every kind appear and fade", |app| {
            app.note("a notice");
            app.warn("a warning\non two lines");
            app.err("an error");
        });
        self.monkey(500);
        self.step("the monkey left the program alive", |app| {
            assert!(app.prefs.dark, "style survived");
        });
    }

    fn report(&self) -> String {
        format!(
            "arm-studio self-test: {} steps, {} failed, {} panics caught by the frame guard\n{}steps over frames at three window sizes; data invented by arm_core::demo\n",
            self.steps,
            self.fails,
            self.seen,
            if self.fails == 0 { "all ok\n" } else { "see FAIL lines\n" }
        ) + &self.report
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn pixel_helpers_are_exported() {
        assert_eq!(crate::shot::pixel_size(egui::Vec2::new(100.0, 50.0), 96.0), (100, 50));
    }
}
