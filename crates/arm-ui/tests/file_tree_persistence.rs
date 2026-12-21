use std::fs;
use std::path::PathBuf;
use std::sync::Once;

use arm_ui::app::{App, Mode};
use egui::{Context, FullOutput, Pos2, RawInput, Rect, Shape, Vec2};

static CFG_INIT: Once = Once::new();

fn init_isolated_xdg() {
    CFG_INIT.call_once(|| {
        let cfg = std::env::temp_dir().join(format!("arm_ui_ix_cfg_{}", std::process::id()));
        let _ = fs::create_dir_all(&cfg);
        unsafe {
            std::env::set_var("XDG_CONFIG_HOME", &cfg);
            std::env::set_var("ARM_STUDIO_NO_UPDATE_CHECK", "1");
        }
    });
}

fn temp_data_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("arm_ui_ix_data_{tag}_{}", std::process::id()));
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

/// yellow rings around the K axes of the selected sub-specimen on the net
fn count_yellow_rings(shapes: &[egui::epaint::ClippedShape]) -> usize {
    let yellow = egui::Color32::from_rgb(255, 235, 40);
    fn walk(s: &egui::Shape, yellow: egui::Color32, n: &mut usize) {
        if let egui::Shape::Circle(c) = s {
            if c.stroke.color == yellow && c.radius > 5.0 {
                *n += 1;
            }
        }
        if let egui::Shape::Vec(v) = s {
            for c in v {
                walk(c, yellow, n);
            }
        }
    }
    let mut n = 0usize;
    for cs in shapes {
        walk(&cs.shape, yellow, &mut n);
    }
    n
}

/// small marker dots on the net (the measured remanences of a selected cube)
fn count_dot_circles(shapes: &[egui::epaint::ClippedShape]) -> usize {
    fn walk(s: &egui::Shape, n: &mut usize) {
        if let egui::Shape::Circle(c) = s {
            if (2.0..3.5).contains(&c.radius) {
                *n += 1;
            }
        }
        if let egui::Shape::Vec(v) = s {
            for c in v {
                walk(c, n);
            }
        }
    }
    let mut n = 0usize;
    for cs in shapes {
        walk(&cs.shape, &mut n);
    }
    n
}

fn render_once(ctx: &Context, app: &mut App) -> FullOutput {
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
fn arm_file_tree_nested_jr6_persists_last_file_and_stays_visible_in_aniso() {
    init_isolated_xdg();
    let root = temp_data_dir("nested");
    let sub_demag = root.join("demag_sub");
    let sub_aniso = root.join("aniso_sub");
    fs::create_dir_all(&sub_demag).unwrap();
    fs::create_dir_all(&sub_aniso).unwrap();

    // Valid JR6 demagnetization lines (free format / fixed): NRM, AD10, AD20
    let demag_jr6 = sub_demag.join("sample_demag.jr6");
    let demag_content = "\
SPEC01    NRM       1.00  0.50  0.20  -3   0   0   0  90   0   0   0  90\n\
SPEC01    AD10      0.80  0.40  0.15  -3   0   0   0  90   0   0   0  90\n\
SPEC01    AD20      0.50  0.25  0.10  -3   0   0   0  90   0   0   0  90\n";
    fs::write(&demag_jr6, demag_content).unwrap();

    // Valid 6-position Rema6 AIRM JR6 file (U1..U6 direction labels) plus one stray specimen line B28
    let aniso_jr6 = sub_aniso.join("sample_airm.jr6");
    let aniso_content = "\
SPEC_A    U1       1.00  0.10  0.10  -3   0   0   0  90   0   0   0  90\n\
SPEC_A    U2      -1.00 -0.10 -0.10  -3   0   0   0  90   0   0   0  90\n\
SPEC_A    U3       0.10  1.20  0.10  -3   0   0   0  90   0   0   0  90\n\
SPEC_A    U4      -0.10 -1.20 -0.10  -3   0   0   0  90   0   0   0  90\n\
SPEC_A    U5       0.10  0.10  0.80  -3   0   0   0  90   0   0   0  90\n\
SPEC_A    U6      -0.10 -0.10 -0.80  -3   0   0   0  90   0   0   0  90\n\
B28       NRM      0.20  0.00  0.00  -3   0   0   0  90   0   0   0  90\n";
    fs::write(&aniso_jr6, aniso_content).unwrap();

    let ctx = Context::default();
    ctx.begin_pass(RawInput::default());
    let mut app = App::new_embedded(&ctx, vec![]);

    // 1. Open root folder -> nested .jr6 files are grouped by specimen ID in Specimens view (default) and indented in Folders view.
    app.set_browser_dir(root.clone());
    let out_folder = render_once(&ctx, &mut app);
    let mut texts = Vec::new();
    collect_texts(&out_folder.shapes, &mut texts);
    assert!(
        texts.iter().any(|(t, r)| t.starts_with("Specimens (n=") && r.max.x < 350.0),
        "left Specimens header missing in ARM"
    );
    assert!(
        texts.iter().any(|(t, r)| t == "Open Folder..." && r.max.x < 350.0),
        "Open Folder button missing in ARM tree"
    );
    let group_rect = texts
        .iter()
        .find(|(t, r)| t.contains("sample") && t.contains("(n=2)") && r.max.x < 350.0)
        .expect("specimen group header rendered")
        .1;
    let grouped_file_rect = texts
        .iter()
        .find(|(t, r)| t.contains("sample_demag.jr6") && r.max.x < 350.0)
        .expect("nested demag .jr6 rendered inside specimen group")
        .1;
    assert!(
        grouped_file_rect.min.x > group_rect.min.x + 8.0,
        "child file must be left-indented strictly inside specimen group: group={group_rect:?}, file={grouped_file_rect:?}"
    );
    assert!(
        texts.iter().any(|(t, r)| t.contains("sample_airm.jr6") && r.max.x < 350.0),
        "nested airm .jr6 should be auto-expanded and shown when folder is opened"
    );

    // Toggle to Folders view and verify directory nesting.
    app.br_group_by_specimen = false;
    let out_dirs = render_once(&ctx, &mut app);
    let mut dir_texts = Vec::new();
    collect_texts(&out_dirs.shapes, &mut dir_texts);
    assert!(
        dir_texts.iter().any(|(t, r)| t == "Files" && r.max.x < 350.0),
        "left Files header missing in ARM Folders view"
    );
    let dir_rect = dir_texts
        .iter()
        .find(|(t, r)| t.contains("demag_sub") && r.max.x < 350.0)
        .expect("demag_sub folder rendered")
        .1;
    let file_rect = dir_texts
        .iter()
        .find(|(t, r)| t.contains("sample_demag.jr6") && r.max.x < 350.0)
        .expect("nested demag .jr6 rendered")
        .1;
    assert!(
        file_rect.min.x > dir_rect.min.x + 8.0,
        "child file must be left-indented strictly inside parent folder: dir={dir_rect:?}, file={file_rect:?}"
    );
    app.br_group_by_specimen = true;

    // 2. Open demag .jr6 via open_preview -> keeps ancestor root folder & persists last file across restart.
    app.open_preview(vec![demag_jr6.clone()]);
    assert_eq!(app.prefs.file.as_ref(), Some(&demag_jr6));
    assert_eq!(app.prefs.browser_dir.as_ref(), Some(&root));
    app.save_on_exit();

    let ctx2 = Context::default();
    ctx2.begin_pass(RawInput::default());
    let mut app_reloaded = App::new_embedded(&ctx2, vec![]);
    assert_eq!(
        app_reloaded.prefs.file.as_ref(),
        Some(&demag_jr6),
        "ARM must persist last opened demag .jr6 file"
    );
    assert!(
        !app_reloaded.pv_specs.is_empty(),
        "reloaded ARM must load specimens of last opened file"
    );
    let out_rel = render_once(&ctx2, &mut app_reloaded);
    let mut texts_rel = Vec::new();
    collect_texts(&out_rel.shapes, &mut texts_rel);
    assert!(
        texts_rel.iter().any(|(t, r)| t.contains("sample_demag.jr6") && r.max.x < 350.0),
        "reloaded file must appear in left filetree"
    );

    // 3. Select anisotropy .jr6 -> MUST stay on current tab (Set plots) while loading raw specimens
    // and updating anisotropy tensors in the background.
    app_reloaded.select_file_path(aniso_jr6.clone());
    assert_eq!(
        app_reloaded.mode,
        Mode::Browser,
        "selecting an anisotropy .jr6 in the sidebar must NOT auto-switch away from Set plots"
    );
    assert!(
        !app_reloaded.pv_specs.is_empty(),
        "Set plots must load all raw specimens of the selected .jr6 file"
    );
    assert!(
        app_reloaded.aniso.msg.is_none(),
        "skipped stray non-anisotropy specimen must NOT pop up a blocking modal: {:?}",
        app_reloaded.aniso.msg
    );
    // User switches to the Anisotropy tab manually -> tree stays visible and tensors are ready.
    app_reloaded.mode = Mode::Aniso;
    let out_aniso = render_once(&ctx2, &mut app_reloaded);
    let mut texts_aniso = Vec::new();
    collect_texts(&out_aniso.shapes, &mut texts_aniso);
    assert!(
        texts_aniso.iter().any(|(t, r)| t.starts_with("Specimens (n=") && r.max.x < 350.0),
        "leftmost Specimens tree must stay visible on Mode::Aniso page"
    );
    assert!(
        !texts_aniso.iter().any(|(t, _)| t == "Sub-specimens"),
        "the Anisotropy tab keeps only the specimen bar and the anisotropy panel - no middle cube tree"
    );
    // the Specimens list follows the specimen bar: the selected AIRM file's cubes are listed ...
    assert!(
        texts_aniso.iter().any(|(t, _)| t.starts_with("SPEC_A")),
        "the Specimens list must show the followed file's cubes"
    );
    assert!(
        texts_aniso.iter().any(|(t, _)| t.starts_with("B28")),
        "cubes without a tensor are listed too, plainly"
    );
    // ... and the selected one is recognisable on the stereonet by its yellow ring.
    assert!(
        count_yellow_rings(&out_aniso.shapes) >= 3,
        "the selected sub-specimen's axes must carry a yellow ring on the net"
    );
    // cube names carrying a core prefix still match the tensor of the same specimen (002_A11 is A11)
    let prefixed = root.join("prefixed.jr6");
    fs::write(
        &prefixed,
        "006_SPEC_A    NRM      1.00  0.50  0.20  -3   0   0   0  90   0   0   0  90\n006_SPEC_A    AD10     0.80  0.40  0.15  -3   0   0   0  90   0   0   0  90\n",
    )
    .unwrap();
    app_reloaded.select_file_path(prefixed.clone());
    assert_eq!(app_reloaded.mode, Mode::Aniso);
    let out_pref = render_once(&ctx2, &mut app_reloaded);
    let mut texts_pref = Vec::new();
    collect_texts(&out_pref.shapes, &mut texts_pref);
    assert!(
        texts_pref.iter().any(|(t, _)| t.starts_with("006_SPEC_A")),
        "the followed list shows the prefixed cube"
    );
    assert!(
        count_yellow_rings(&out_pref.shapes) >= 3,
        "a core-prefixed cube name must match its tensor and ring it on the net"
    );
    // The anisotropy bar hides its open buttons once files are loaded; the File menu carries them.
    assert!(
        !texts_aniso.iter().any(|(t, _)| t == "Open JR6 ..."),
        "Open JR6 button must leave the anisotropy bar while files are loaded"
    );
    app_reloaded.save_on_exit();

    let ctx3 = Context::default();
    ctx3.begin_pass(RawInput::default());
    let app_reloaded_aniso = App::new_embedded(&ctx3, vec![]);
    // the last file picked in the specimen bar is what a restart reopens (the prefixed cube came last)
    assert_eq!(app_reloaded_aniso.prefs.file.as_ref(), Some(&prefixed));
    assert_eq!(app_reloaded_aniso.prefs.aniso_files, vec![aniso_jr6]);
    // Selecting a file without an anisotropy run in the specimen bar loads it but keeps the Anisotropy tab
    // open - the page never switches under the selection.
    app_reloaded.select_file_path(demag_jr6.clone());
    assert_eq!(app_reloaded.mode, Mode::Aniso, "the tab that was open stays open when a specimen is switched");
    assert!(!app_reloaded.pv_specs.is_empty(), "the demagnetization file must load its specimens");
    assert!(
        !app_reloaded.cube_rows().is_empty(),
        "the sub-specimen list must hold the picked file's cubes"
    );
    // switching to a file without tensors switches the Specimens list as well (user decision 2026-12-17)
    let out_demag = render_once(&ctx2, &mut app_reloaded);
    let mut texts_demag = Vec::new();
    collect_texts(&out_demag.shapes, &mut texts_demag);
    assert!(
        texts_demag.iter().any(|(t, _)| t.starts_with("SPEC01")),
        "switching to a file without tensors must switch the Specimens list to its cubes"
    );
    // selecting that cube must still show something on the stereonet: its measured remanences as dots
    assert!(
        texts_demag.iter().any(|(t, _)| t.starts_with("No fitted remanence tensor")),
        "a cube without a tensor must explain what the net shows instead"
    );
    assert!(
        count_dot_circles(&out_demag.shapes) >= 3,
        "the measured remanences of the selected cube must be drawn as dots on the net"
    );

    // With nothing loaded the anisotropy bar keeps its open buttons to fill the empty space.
    let ctx4 = Context::default();
    ctx4.begin_pass(RawInput::default());
    let mut app_empty = App::new_embedded(&ctx4, vec![]);
    app_empty.aniso.files.clear();
    app_empty.aniso.tensors.clear();
    app_empty.aniso.notes.clear();
    app_empty.mode = Mode::Aniso;
    let out_e = render_once(&ctx4, &mut app_empty);
    let mut texts_e = Vec::new();
    collect_texts(&out_e.shapes, &mut texts_e);
    assert!(
        texts_e.iter().any(|(t, _)| t == "Open JR6 ..."),
        "Open JR6 button must fill the anisotropy bar while nothing is loaded"
    );
}
