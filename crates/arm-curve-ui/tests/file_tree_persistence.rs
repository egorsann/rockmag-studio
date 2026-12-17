use std::fs;
use std::path::PathBuf;
use std::sync::Once;

use arm_curve_ui::ArmCurveApp;
use egui::{Context, Event, FullOutput, Key, Modifiers, Pos2, RawInput, Rect, Shape, Vec2};

static CFG_INIT: Once = Once::new();

fn init_isolated_xdg() {
    CFG_INIT.call_once(|| {
        let cfg = std::env::temp_dir().join(format!("arm_curve_ix_cfg_{}", std::process::id()));
        let _ = fs::create_dir_all(&cfg);
        unsafe {
            std::env::set_var("XDG_CONFIG_HOME", &cfg);
            std::env::set_var("ARM_CURVE_STUDIO_NO_UPDATE_CHECK", "1");
        }
    });
}

fn temp_data_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("arm_curve_ix_data_{tag}_{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    dir
}

fn collect_texts(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<(String, Rect)>) {
    fn walk(s: &Shape, out: &mut Vec<(String, Rect)>) {
        match s {
            Shape::Text(t) => {
                out.push((
                    t.galley.job.text.clone(),
                    Rect::from_min_size(t.pos, t.galley.size()),
                ));
            }
            Shape::Vec(v) => {
                for c in v {
                    walk(c, out);
                }
            }
            _ => {}
        }
    }
    for cs in shapes {
        walk(&cs.shape, out);
    }
}

fn render_once(ctx: &Context, app: &mut ArmCurveApp) -> FullOutput {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1480.0, 900.0))),
        focused: true,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        app.apply_tab_style(ui.ctx());
        egui::CentralPanel::default().show(ui, |ui| app.ui_tab(ui));
    });
    out.textures_delta.clear();
    out
}

#[test]
fn arm_curve_left_file_tree_opens_folders_and_persists_last_file() {
    init_isolated_xdg();
    let root = temp_data_dir("nested");
    let sub = root.join("batch_jr6");
    fs::create_dir_all(&sub).unwrap();
    let jr6 = sub.join("curve_sample.jr6");
    let companion_txt = sub.join("curve_sample.txt");
    let jr6_content = "\
S01       NRM      0.010 0.005 0.002  -3   0   0   0  90   0   0   0  90\n\
S01       AD10     0.200 0.050 0.020  -3   0   0   0  90   0   0   0  90\n\
S01       AD50     0.600 0.120 0.040  -3   0   0   0  90   0   0   0  90\n\
S01       AD200    0.900 0.180 0.060  -3   0   0   0  90   0   0   0  90\n";
    fs::write(&jr6, jr6_content).unwrap();
    fs::write(&companion_txt, "companion txt ignored by file tree\n").unwrap();

    // Passing a folder directly to new_embedded opens the folder tree and loads the nested JR6 file.
    let ctx = Context::default();
    ctx.begin_pass(RawInput::default());
    let mut app = ArmCurveApp::new_embedded(&ctx, Some(root.clone()));

    let out = render_once(&ctx, &mut app);
    let mut texts = Vec::new();
    collect_texts(&out.shapes, &mut texts);

    assert!(
        texts.iter().any(|(t, r)| t == "Files" && r.max.x < 300.0),
        "leftmost Files tree bar missing in ARM Curve"
    );
    // The open buttons left the tree as soon as a file was open (opening the folder auto-loaded its first
    // .jr6); the File menu at the top carries them, and Ctrl+O / drag-and-drop still work.
    assert!(
        !texts.iter().any(|(t, _)| t == "Open Folder..."),
        "Open Folder button must leave the tree while a file is open (the File menu carries it)"
    );
    // With nothing loaded again the buttons come back to fill the empty sidebar.
    app.clear_dataset();
    let out_empty = render_once(&ctx, &mut app);
    let mut texts_empty = Vec::new();
    collect_texts(&out_empty.shapes, &mut texts_empty);
    assert!(
        texts_empty.iter().any(|(t, r)| t == "Open Folder..." && r.max.x < 300.0),
        "Open Folder button must return to the tree while no file is open"
    );
    let dir_rect = texts
        .iter()
        .find(|(t, r)| t.contains("batch_jr6") && r.max.x < 300.0)
        .expect("batch_jr6 folder rendered in ARM Curve")
        .1;
    let file_rect = texts
        .iter()
        .find(|(t, r)| t.contains("curve_sample.jr6") && r.max.x < 300.0)
        .expect("nested .jr6 file must appear in left filetree when folder is opened")
        .1;
    assert!(
        file_rect.min.x > dir_rect.min.x + 8.0,
        "child .jr6 must be left-indented strictly inside parent folder: dir={dir_rect:?}, file={file_rect:?}"
    );
    assert!(
        !texts.iter().any(|(t, r)| t.contains("curve_sample.txt") && r.max.x < 300.0),
        ".txt files must NOT clutter the left filetree bar"
    );
    assert!(
        texts.iter().any(|(t, _)| t == "S01"),
        "nested .jr6 specimen S01 should load automatically from opened folder"
    );
    app.save_on_exit();

    // Restart with None -> restores last opened file & its parent folder tree.
    let ctx2 = Context::default();
    ctx2.begin_pass(RawInput::default());
    let mut reloaded = ArmCurveApp::new_embedded(&ctx2, None);
    let out2 = render_once(&ctx2, &mut reloaded);
    let mut texts2 = Vec::new();
    collect_texts(&out2.shapes, &mut texts2);
    assert!(
        texts2.iter().any(|(t, r)| t.contains("curve_sample.jr6") && r.max.x < 300.0),
        "last opened .jr6 should persist and appear in left filetree after restart"
    );
    assert!(texts2.iter().any(|(t, _)| t == "S01"));

    // Scroll-wheel zoom steps gently per notch and Escape resets to full auto-bounds.
    let init_bounds = reloaded.plot_state.bounds.expect("initial plot bounds computed");
    let init_x_span = init_bounds.x_max - init_bounds.x_min;
    let plot_center = Pos2::new(720.0, 340.0);
    let mut t = 1.0;
    fn step(ctx: &Context, app: &mut ArmCurveApp, t: &mut f64, events: Vec<Event>) {
        *t += 0.02;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1480.0, 900.0))),
            time: Some(*t),
            focused: true,
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            app.apply_tab_style(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| app.ui_tab(ui));
        });
        out.textures_delta.clear();
    }
    step(&ctx2, &mut reloaded, &mut t, vec![Event::PointerMoved(plot_center)]);
    step(
        &ctx2,
        &mut reloaded,
        &mut t,
        vec![
            Event::PointerMoved(plot_center),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: Vec2::new(0.0, 1.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    for _ in 0..12 {
        step(&ctx2, &mut reloaded, &mut t, Vec::new());
    }
    let after_wheel = reloaded.plot_state.bounds.expect("bounds after scroll zoom");
    let span_ratio = (after_wheel.x_max - after_wheel.x_min) / init_x_span;
    assert!(
        (0.75..0.98).contains(&span_ratio),
        "scroll zoom per tick should be gentle (span_ratio={span_ratio:.3})"
    );

    step(
        &ctx2,
        &mut reloaded,
        &mut t,
        vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    let after_esc = reloaded.plot_state.bounds.expect("bounds after Esc reset");
    assert!(
        ((after_esc.x_max - after_esc.x_min) - init_x_span).abs() < 1e-6
            && (after_esc.y_max - init_bounds.y_max).abs() < 1e-6,
        "Esc must reset plot back to full auto-bounds (init={init_bounds:?}, esc={after_esc:?})"
    );
}
