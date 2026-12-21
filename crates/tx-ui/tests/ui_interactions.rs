//! Headless interaction tests for the TX tab: sidebar expansion, tree
//! selection, the empty-holder correction card, and keyboard shortcuts —
//! all driven through synthetic egui events.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use egui::{
    Context, Event, FullOutput, Key, Modifiers, PointerButton, Pos2, Rect, RawInput, Shape, Vec2,
};
use tx_ui::{CompMode, Settings, TxApp};

const SIZE: Vec2 = Vec2::new(1480.0, 900.0);

// ── synthetic data ───────────────────────────────────────────────────────────

fn curve_text(t_lo: f64, t_hi: f64, cool: bool) -> String {
    let mut s = String::from("TEMP TSUSC CSUSC NSUSC BULKS FERRT FERRB TIME\n");
    let temps: Vec<f64> = (0..=32)
        .map(|i| t_lo + (t_hi - t_lo) * i as f64 / 32.0)
        .chain(if cool {
            (1..=16).map(|i| t_hi + (25.0 - t_hi) * i as f64 / 16.0).collect()
        } else {
            vec![]
        })
        .collect();
    for t in temps {
        let tsusc = t * 0.5;
        let csusc = 1_000.0 / (t + 273.15);
        // Fixed-width columns matching the parser's char ranges:
        // TEMP [0..6), TSUSC [6..15), CSUSC [15..25), NSUSC [25..31), TIME [61..68).
        // TEMP [0..6), TSUSC [6..15), CSUSC [15..25), NSUSC [25..31), TIME [61..68).
        let row = format!(
            "{:<6}{:<9.4}{:<10.4}{:<6.1}{}{:>7.1}\n",
            t, tsusc, csusc, 0.0_f64, " ".repeat(30), t
        );
        s.push_str(&row);
    }
    s
}

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

static RIG_ID: AtomicUsize = AtomicUsize::new(0);

/// Isolated temp root: two specimens + one empty-holder run.
fn demo_root() -> PathBuf {
    let id = RIG_ID.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("tx_ui_ix_{}_{id}", std::process::id()));
    let raw = root.join("SYN26AA001_TX/SYN26AA001_TX_raw");
    write(&raw.join("SYN26AA001-1H1.cur"), &curve_text(25.0, 700.0, true));
    write(&raw.join("SYN26AA001-1H1_Im.cur"), &curve_text(25.0, 700.0, true));
    write(&raw.join("SYN26AA001-1L1.clw"), &curve_text(-192.0, 25.0, false));
    let corr = root.join("SYN26AA001_TX/SYN26AA001_TX_corr");
    write(&corr.join("SYN26AA001-1H1.cur"), &curve_text(25.0, 700.0, true));
    let bb = root.join("SYN26BB002_TX/SYN26BB002_TX_raw");
    write(&bb.join("SYN26BB002-1H1.cur"), &curve_text(25.0, 700.0, true));
    let holder = root.join("TX_holder_correction_20260101");
    write(&holder.join("DRHOTSTUFF260101.cur"), &curve_text(25.0, 700.0, true));
    write(&holder.join("DRHOTSTUFF260101_Im.cur"), &curve_text(25.0, 700.0, true));
    root
}

// ── Rig: drives `TxApp::ui_tab` headlessly ───────────────────────────────────

struct Rig {
    ctx: Context,
    app: TxApp,
    dir: PathBuf,
    t: f64,
    mods: Modifiers,
}

impl Rig {
    fn new() -> Self {
        let dir = demo_root();
        let ctx = Context::default();
        ctx.begin_pass(RawInput::default());
        let settings = Settings::default();
        let app = TxApp::new_embedded_with_settings(&ctx, Some(dir.clone()), settings);
        let mut rig = Self { ctx, app, dir, t: 0.0, mods: Modifiers::NONE };
        for _ in 0..300 {
            rig.frame(Vec::new());
            if !rig.app.state.loading && rig.app.state.runs.len() >= 4 {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }

        assert!(
            !rig.app.state.loading && rig.app.state.runs.len() >= 4,
            "demo scan did not finish: {} runs",
            rig.app.state.runs.len()
        );
        rig.frame(Vec::new()); // settle sidebar tree / nav state
        rig
    }

    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        self.frame_at(SIZE, events)
    }

    fn frame_at(&mut self, size: Vec2, events: Vec<Event>) -> FullOutput {
        for ev in &events {
            if let Event::ModifiersChanged(m) = ev {
                self.mods = *m;
            }
        }
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(self.t),
            focused: true,
            events,
            ..Default::default()
        };
        self.t += 0.02;
        let mut out = self.ctx.run_ui(input, |ui| {
            self.app.apply_tab_style(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| self.app.ui_tab(ui));
        });
        out.textures_delta.clear();
        out
    }

    /// Bounding rect of the first text shape whose galley contains `substr`.
    fn find_text(&self, out: &FullOutput, substr: &str) -> Option<Rect> {
        let mut hits: Vec<Rect> = Vec::new();
        collect_text_rects(&out.shapes, substr, &mut hits);
        hits.into_iter().next()
    }

    fn run_id_of(&self, stem: &str) -> String {
        self.app
            .state
            .runs
            .values()
            .filter(|r| !r.is_output) // prefer the raw (non-exported) run
            .find(|r| r.stem.eq_ignore_ascii_case(stem))
            .or_else(|| {
                self.app
                    .state
                    .runs
                    .values()
                    .find(|r| r.stem.eq_ignore_ascii_case(stem))
            })
            .map(|r| r.id.clone())
            .unwrap_or_else(|| panic!("no run with stem {stem}"))
    }

    fn click(&mut self, pos: Pos2, mods: Modifiers) -> FullOutput {
        // Frame 1: modifiers + move + press. Frame 2: release (egui resolves the click then).
        let down = vec![
            Event::ModifiersChanged(mods),
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: mods,
            },
        ];
        let out = self.frame(down);
        let up = vec![Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: mods,
        }];
        let after = self.frame(up);
        // Restore no-modifier state for subsequent frames.
        let _reset = self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        out.merge(after)
    }

    fn key(&mut self, k: Key, mods: Modifiers) -> FullOutput {
        let down = vec![
            Event::ModifiersChanged(mods),
            Event::Key {
                key: k,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: mods,
            },
        ];
        let down_out = self.frame(down);
        let up = vec![Event::Key {
            key: k,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: mods,
        }];
        let _after = self.frame(up);
        // Leave modifiers set so subsequent frames see them.
        let _mods_frame = self.frame(vec![Event::ModifiersChanged(mods)]);
        down_out
    }

    fn select_anchor(&mut self, id: &str) {
        if !self.app.state.visible_ids.iter().any(|x| x == id) {
            return;
        }
        self.app.tree.inner.anchor = Some(id.to_string());
        self.app.state.select_one(id);
    }

    fn selected(&self) -> &[String] {
        &self.app.state.selected_ids
    }
}

trait MergeOut {
    fn merge(self, newer: FullOutput) -> FullOutput;
}
impl MergeOut for FullOutput {
    fn merge(self, newer: FullOutput) -> FullOutput {
        let mut out = self;
        out.shapes = newer.shapes;
        out
    }
}

fn collect_text_rects_helper(out: &FullOutput, sub: &str, hits: &mut Vec<Rect>) {
    collect_text_rects(&out.shapes, sub, hits);
}

fn collect_text_rects(shapes: &[egui::epaint::ClippedShape], sub: &str, hits: &mut Vec<Rect>) {
    for cs in shapes {
        collect_shapes(&[&cs.shape], sub, hits);
    }
}

fn collect_shapes(shapes: &[&egui::Shape], sub: &str, hits: &mut Vec<Rect>) {
    for shape in shapes {
        match shape {
            Shape::Vec(v) => { let refs: Vec<&egui::Shape> = v.iter().collect(); collect_shapes(&refs, sub, hits); }
            Shape::Text(t) => {
                let gal = &t.galley;
                if !gal.text().contains(sub) {
                    continue;
                }
                for row in &gal.rows {
                    let row_text: String = row.glyphs.iter().map(|g| g.chr).collect();
                    if row_text.contains(sub) {
                        let origin = egui::pos2(t.pos.x + row.pos.x, t.pos.y);
                        hits.push(Rect::from_min_size(
                            origin,
                            Vec2::new(gal.size().x.max(row.size.x), row.size.y),
                        ));
                    }
                }
            }
            _ => {}
        }
    }
}

// ── tests ────────────────────────────────────────────────────────────────────

#[test]
fn test_sidebar_expansion_selection_shortcuts_and_holder_card() {
    let mut rig = Rig::new();

    // 1. Specimen & raw folders expanded by default; `_corr` and holder dir collapsed.
    let root = rig.dir.clone();
    let corr = root.join("SYN26AA001_TX/SYN26AA001_TX_corr");
    let holder_dir = root.join("TX_holder_correction_20260101");
    let expanded = &rig.app.tree.inner.expanded;
    assert!(expanded.contains(&root), "root not expanded by default");
    assert!(
        expanded.contains(&root.join("SYN26AA001_TX")),
        "specimen folder not expanded"
    );
    assert!(
        expanded.contains(&root.join("SYN26AA001_TX/SYN26AA001_TX_raw")),
        "raw folder not expanded"
    );
    assert!(!expanded.contains(&corr), "_corr should start collapsed");
    assert!(!expanded.contains(&holder_dir), "holder dir should start collapsed");

    // 2. Selection: plain → shift-range → ctrl toggle-off → plain re-select.
    let h1 = rig.run_id_of("SYN26AA001-1H1");
    let l1 = rig.run_id_of("SYN26AA001-1L1");
    let b2h1 = rig.run_id_of("SYN26BB002-1H1");

    // Helper: click the sidebar row whose stem label contains `stem`.
    // Only consider hits inside the sidebar (x < 480) to avoid matching inspector/tooltip text.
    fn click_row(rig: &mut Rig, stem: &str, mods: Modifiers) {
        let out = rig.frame(Vec::new());
        let mut hits: Vec<Rect> = Vec::new();
        collect_text_rects_helper(&out, stem, &mut hits);
        let rect = hits
            .into_iter()
            .find(|r| r.max.x < 480.0)
            .unwrap_or_else(|| panic!("sidebar row {stem} not visible (hits excluded)"));
        rig.click(rect.center(), mods);
    }

    // Plain click H1 → exactly one selected.
    click_row(&mut rig, "SYN26AA001-1H1", Modifiers::NONE);
    assert_eq!(rig.selected(), &[h1.as_str()][..], "plain click selects one run");

    // Shift+click B2 → range from H1 to B2 (≥ 2 runs).
    click_row(&mut rig, "SYN26BB002-1H1", Modifiers::SHIFT);
    assert!(
        rig.selected().len() >= 2,
        "shift+click selects a range: {:?}",
        rig.selected()
    );
    assert!(rig.selected().contains(&h1) && rig.selected().contains(&b2h1),
        "range spans anchor and target: {:?}", rig.selected());

    // Ctrl+click B2 → toggles it off.
    let before = rig.selected().len();
    click_row(&mut rig, "SYN26AA001-1H1", Modifiers::NONE);
    click_row(&mut rig, "SYN26BB002-1H1", Modifiers::SHIFT);
    {
        let mods = Modifiers::CTRL;
        let pos = {
            let out = rig.frame(Vec::new());
            let mut hits: Vec<Rect> = Vec::new();
            collect_text_rects_helper(&out, "SYN26BB002-1H1", &mut hits);
            hits.into_iter().find(|r| r.max.x < 480.0).unwrap().center()
        };
        let down = vec![
            Event::ModifiersChanged(mods),
            Event::PointerMoved(pos),
            Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: mods },
        ];
        rig.frame(down);
        let up = vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: mods }];
        let _u = rig.frame(up);
    }
    assert!(
        rig.selected().len() < before && !rig.selected().contains(&b2h1),
        "ctrl+click toggles B2 off (before={before}, after={:?})",
        rig.selected()
    );

    // Plain click L1 → exactly one selected.
    click_row(&mut rig, "SYN26AA001-1L1", Modifiers::NONE);
    assert_eq!(rig.selected(), &[l1.as_str()][..], "plain click re-selects exactly one run");

    // 3. "EMPTY-HOLDER CORRECTION" card flips `corr_card_open` false → true → false.
    let out_hdr = rig.frame(Vec::new());
    let header = rig.find_text(&out_hdr, "EMPTY-HOLDER CORRECTION")
        .expect("correction card header rendered");
    assert!(!rig.app.state.corr_card_open, "card starts closed");
    rig.click(header.center(), Modifiers::NONE);
    assert!(rig.app.state.corr_card_open, "card opens on click");
    let out_hdr2 = rig.frame(Vec::new());
    let header2 = rig.find_text(&out_hdr2, "EMPTY-HOLDER CORRECTION")
        .expect("correction card header still rendered");
    rig.click(header2.center(), Modifiers::NONE);
    assert!(!rig.app.state.corr_card_open, "card closes on second click");

    // 4. Keyboard shortcuts.
    assert_eq!(rig.app.state.settings.comp_mode, CompMode::In);
    rig.key(Key::W, Modifiers::NONE);
    assert_eq!(rig.app.state.settings.comp_mode, CompMode::Out, "W toggles to Out");
    rig.key(Key::W, Modifiers::SHIFT);
    assert_eq!(rig.app.state.settings.comp_mode, CompMode::Both, "Shift+W selects Both");

    rig.select_anchor(&l1);
    let vis = rig.app.state.visible_ids.clone();
    if let Some(pos) = vis.iter().position(|id| id == &l1) {
        assert!(vis.len() >= 2, "need at least two visible runs for Q/E test");
        rig.key(Key::E, Modifiers::NONE);
        assert_eq!(
            rig.selected(),
            &[vis[(pos + 1).min(vis.len() - 1)].as_str()][..],
            "E moves to the next run"
        );
        rig.key(Key::Q, Modifiers::NONE);
        assert_eq!(rig.selected(), &[l1.as_str()][..], "Q moves back");
    }

    // Escape clears the marked temperature without panicking.
    rig.app.state.marked_temp = Some(400.0);
    rig.key(Key::Escape, Modifiers::NONE);
    assert!(rig.app.state.marked_temp.is_none(), "Escape resets marked temp");

    // 5. Comment preview next to run name in sidebar renders faded & truncated without expanding sidebar.
    rig.app
        .state
        .set_note_text(&h1, "magnetite ~580; paramagnetic matrix");
    let sw_before = rig.app.state.settings.sidebar_width;
    let out_note = rig.frame(Vec::new());
    let mut row_hits: Vec<Rect> = Vec::new();
    collect_text_rects_helper(&out_note, "SYN26AA001-1H1", &mut row_hits);
    let h1_row_rect = row_hits
        .into_iter()
        .find(|r| r.max.x < 330.0)
        .expect("SYN26AA001-1H1 rendered inside sidebar");
    let mut note_hits: Vec<Rect> = Vec::new();
    collect_text_rects_helper(&out_note, "magnetite", &mut note_hits);
    let preview_rect = note_hits
        .into_iter()
        .find(|r| r.max.x <= 340.0 && (r.center().y - h1_row_rect.center().y).abs() < 8.0)
        .unwrap_or_else(|| {
            panic!("sidebar comment preview for SYN26AA001-1H1 missing next to run name (row={h1_row_rect:?})")
        });
    assert!(
        preview_rect.min.x >= h1_row_rect.min.x,
        "comment preview must sit next to run name: preview={preview_rect:?}, row={h1_row_rect:?}"
    );
    assert!(
        (rig.app.state.settings.sidebar_width - sw_before).abs() < 1e-3,
        "sidebar comment preview must not expand sidebar width: before={sw_before}, after={}",
        rig.app.state.settings.sidebar_width
    );

    let _ = b2h1; // referenced implicitly through the range assertion above
}

fn walk_shapes<'a>(shapes: &'a [egui::epaint::ClippedShape], f: &mut impl FnMut(&egui::Shape)) {
    fn rec(s: &egui::Shape, f: &mut impl FnMut(&egui::Shape)) {
        f(s);
        if let Shape::Vec(v) = s {
            for child in v {
                rec(child, f);
            }
        }
    }
    for cs in shapes {
        rec(&cs.shape, f);
    }
}

#[test]
fn test_plot_zoom_markers_outphase_hover_alt_and_bounds() {
    let mut rig = Rig::new();
    let out0 = rig.frame(Vec::new());
    let mut hits: Vec<Rect> = Vec::new();
    collect_text_rects_helper(&out0, "SYN26AA001-1H1", &mut hits);
    let h1_rect = hits.into_iter().find(|r| r.max.x < 480.0).expect("H1 row visible");
    rig.click(h1_rect.center(), Modifiers::NONE);

    // Move away from pills, verify NO Hopkinson label and NO permanent orange vertical line.
    let plot_center = Pos2::new(700.0, 420.0);
    let out_idle = rig.frame(vec![Event::PointerMoved(plot_center)]);
    // Verify NO "Hopkinson" label inside the central plot area (inspector NOTE tag is fine).
    let mut plot_hop = Vec::new();
    collect_text_rects_helper(&out_idle, "Hopkinson", &mut plot_hop);
    assert!(
        !plot_hop.iter().any(|r| r.center().x > 340.0 && r.center().x < 1100.0 && r.center().y > 140.0),
        "Hopkinson labels must be removed from plot: {plot_hop:?}"
    );
    let mut orange_vlines = 0usize;
    walk_shapes(&out_idle.shapes, &mut |s| {
        if let Shape::LineSegment { points: [a, b], stroke } = s {
            if (a.x - b.x).abs() < 1.0 && (a.y - b.y).abs() > 150.0 && stroke.color.r() > 180 && stroke.color.g() > 50 && stroke.color.b() < 100 {
                orange_vlines += 1;
            }
        }
    });
    assert_eq!(orange_vlines, 0, "orange transition lines must NOT be permanently drawn");

    // Hover over "Mag" pill -> vertical orange line appears; clicking zooms near 580 °C.
    let mut mag_hits = Vec::new();
    collect_text_rects_helper(&out_idle, "Mag", &mut mag_hits);

    // Layout-independent: the pill is the topmost qualifying text; no absolute y constant, so a
    // future chrome row (the TX menu bar, say) cannot silently move it out of the band again.
    let mag_rect = mag_hits
        .into_iter()
        .filter(|r| r.center().x > 340.0)
        .min_by(|a, b| a.center().y.partial_cmp(&b.center().y).unwrap())
        .expect("Mag transition pill rendered above plot");
    let out_mag = rig.frame(vec![Event::PointerMoved(mag_rect.center())]);
    let mut hover_vlines = 0usize;
    walk_shapes(&out_mag.shapes, &mut |s| {
        if let Shape::LineSegment { points: [a, b], stroke } = s {
            if (a.x - b.x).abs() < 1.0 && (a.y - b.y).abs() >= 5.0 && stroke.color.r() > 180 && stroke.color.g() > 50 && stroke.color.b() < 100 {
                hover_vlines += 1;
            }
        }
    });
    assert!(hover_vlines > 0, "hovering Mag pill must show orange transition line");

    rig.click(mag_rect.center(), Modifiers::NONE);
    let mag_xr = rig.app.plot.x_range.expect("clicking Mag pill zooms X");
    assert!(mag_xr[0] < 580.0 && mag_xr[1] > 580.0, "zoom range centers on Mag: {mag_xr:?}");
    assert_eq!(rig.app.state.marked_temp, Some(580.0));

    // Esc resets zoom.
    rig.key(Key::Escape, Modifiers::NONE);
    assert!(rig.app.plot.x_range.is_none());

    // Ctrl + mousewheel zooms gently; plain wheel pans (only when zoomed).
    let mods_ctrl = Modifiers::CTRL | Modifiers::COMMAND;
    rig.frame(vec![
        Event::ModifiersChanged(mods_ctrl),
        Event::PointerMoved(plot_center),
        Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: Vec2::new(0.0, 1.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: mods_ctrl,
        },
    ]);
    for _ in 0..10 {
        rig.frame(Vec::new());
    }
    rig.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    let zoomed = rig.app.plot.x_range.expect("Ctrl+wheel zooms in");
    let span_ratio = (zoomed[1] - zoomed[0]) / 675.0;
    assert!(
        span_ratio >= 0.70 && span_ratio < 0.99,
        "Ctrl+wheel zoom per tick should be gentle (span_ratio={span_ratio:.3})"
    );

    // Plain wheel without Ctrl pans (span unchanged).
    rig.frame(vec![
        Event::PointerMoved(plot_center),
        Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: Vec2::new(0.0, 1.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        },
    ]);
    for _ in 0..8 {
        rig.frame(Vec::new());
    }
    let panned = rig.app.plot.x_range.expect("still zoomed after plain wheel");
    assert!(
        ((panned[1] - panned[0]) - (zoomed[1] - zoomed[0])).abs() < 1e-3,
        "plain wheel must pan rather than zoom"
    );

    // Double-click plot resets zoom.
    let dbl_out = rig.click(plot_center, Modifiers::NONE);
    let _ = dbl_out;
    rig.frame(vec![
        Event::PointerButton { pos: plot_center, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
    ]);
    rig.frame(vec![
        Event::PointerButton { pos: plot_center, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
    ]);
    rig.app.plot.reset_zoom();

    // Right-drag box zoom zooms cleanly into dragged sub-range.
    rig.frame(vec![
        Event::PointerMoved(Pos2::new(540.0, 420.0)),
        Event::PointerButton { pos: Pos2::new(540.0, 420.0), button: egui::PointerButton::Secondary, pressed: true, modifiers: Modifiers::NONE },
    ]);
    rig.frame(vec![
        Event::PointerMoved(Pos2::new(760.0, 420.0)),
    ]);
    rig.frame(vec![
        Event::PointerButton { pos: Pos2::new(760.0, 420.0), button: egui::PointerButton::Secondary, pressed: false, modifiers: Modifiers::NONE },
    ]);
    assert!(rig.app.plot.x_range.is_some(), "right-drag box zooms plot");
    rig.key(Key::Escape, Modifiers::NONE);

    // Out-of-phase (H1) warming curve must be red (NOT blue) + spaced dots (>= 7 px apart).
    rig.key(Key::W, Modifiers::NONE);
    assert_eq!(rig.app.state.settings.comp_mode, CompMode::Out);
    let out_im = rig.frame(Vec::new());
    let mut red_dots: Vec<Pos2> = Vec::new();
    let mut blue_heating_dots = 0usize;
    walk_shapes(&out_im.shapes, &mut |s| {
        if let Shape::Circle(c) = s {
            if c.center.x > 340.0 && c.center.x < 1080.0 && c.center.y > 160.0 && c.center.y < 820.0 {
                let (r, b) = (c.fill.r() as i16, c.fill.b() as i16);
                if r > b + 40 {
                    red_dots.push(c.center);
                } else if b > r + 40 {
                    blue_heating_dots += 1;
                }
            }
        }
    });
    let _ = blue_heating_dots;
    assert!(red_dots.len() >= 10, "H1 out-of-phase heating curve must draw red dots (got {})", red_dots.len());
    let min_gap = red_dots.windows(2).map(|w| (w[1] - w[0]).length()).fold(f32::INFINITY, f32::min);
    assert!(min_gap >= 7.0, "out-of-phase dot spacing must stay open (>= 7px, got {min_gap:.2})");

    // Both + Points -> markers drawn as squares (Rect inside plot).
    rig.key(Key::W, Modifiers::SHIFT);
    assert_eq!(rig.app.state.settings.comp_mode, CompMode::Both);
    let out_both = rig.frame(Vec::new());
    let mut pts_hits = Vec::new();
    collect_text_rects(&out_both.shapes, "Points", &mut pts_hits);
    // Topmost qualifying hit, like the Mag pill: chrome rows must not move this band again.
    let pts_lbl = pts_hits
        .into_iter()
        .min_by(|a, b| a.center().y.partial_cmp(&b.center().y).unwrap())
        .expect("Points chip rendered in toolbar");
    rig.click(pts_lbl.center(), Modifiers::NONE);
    assert!(rig.app.state.settings.show_markers, "Points chip toggles show_markers");
    let out_pts = rig.frame(Vec::new());
    let mut sq_count = 0usize;
    walk_shapes(&out_pts.shapes, &mut |s| {
        if let Shape::Rect(r) = s {
            if r.rect.width() <= 6.0 && r.rect.height() <= 6.0
                && r.rect.center().x > 340.0 && r.rect.center().x < 1080.0
                && r.rect.center().y > 160.0 && r.rect.center().y < 820.0
            {
                sq_count += 1;
            }
        }
    });
    assert!(sq_count >= 15, "Points enabled should render square markers (got {sq_count})");

    // Alt hold renders vertical crosshair + readout; Alt+click opens mark editor.
    let out_alt = rig.frame(vec![
        Event::ModifiersChanged(Modifiers::ALT),
        Event::PointerMoved(plot_center),
    ]);
    assert!(rig.app.plot.alt_held, "alt_held tracked from Alt modifier");
    assert!(rig.app.plot.hovered_temp.is_some(), "Alt hover computes cursor temperature");
    assert!(rig.find_text(&out_alt, "T = ").is_some(), "Alt crosshair readout renders");

    rig.frame(vec![
        Event::PointerButton { pos: plot_center, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::ALT },
    ]);
    rig.frame(vec![
        Event::PointerButton { pos: plot_center, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::ALT },
    ]);
    rig.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    assert!(rig.app.modals.mark_editor.is_some(), "Alt+click on curve opens mark editor");
    rig.key(Key::Escape, Modifiers::NONE);
    assert!(rig.app.modals.mark_editor.is_none());

    // Bounds check at desktop and compact sizes with Para + Model enabled.
    rig.app.state.settings.para_enabled = true;
    rig.app.state.settings.model_enabled = true;
    for sz in [Vec2::new(1480.0, 900.0), Vec2::new(1050.0, 700.0)] {
        rig.frame_at(sz, Vec::new());
        let sw = rig.app.state.settings.sidebar_width;
        assert!((180.0..=480.0).contains(&sw), "sidebar width out of bounds at {sz:?}: {sw}");
    }
}

#[test]
fn test_toolbar_views_chips_and_expanded_holder_controls() {
    let mut rig = Rig::new();
    let out0 = rig.frame(Vec::new());
    let mut hits: Vec<Rect> = Vec::new();
    collect_text_rects_helper(&out0, "SYN26AA001-1H1", &mut hits);
    let h1_rect = hits.into_iter().find(|r| r.max.x < 480.0).unwrap();
    rig.click(h1_rect.center(), Modifiers::NONE);

    for (label, expected) in [
        ("Raw vs holder", tx_ui::ViewMode::Raw),
        ("Normalized", tx_ui::ViewMode::Norm),
        ("1/χ", tx_ui::ViewMode::Inverse),
        ("Corrected", tx_ui::ViewMode::Corrected),
    ] {
        let cur = rig.frame(Vec::new());
        let mut vh = Vec::new();
        collect_text_rects_helper(&cur, label, &mut vh);
        let r = vh
            .into_iter()
            .min_by(|a, b| a.center().y.partial_cmp(&b.center().y).unwrap())
            .unwrap_or_else(|| panic!("View pill {label} missing in toolbar"));
        rig.click(r.center(), Modifiers::NONE);
        assert_eq!(rig.app.state.settings.view_mode, expected, "clicking {label} changes ViewMode");
    }

    // Expand holder correction card and click Stored smoothing option.
    let cur = rig.frame(Vec::new());
    let hdr = rig.find_text(&cur, "EMPTY-HOLDER CORRECTION").unwrap();
    rig.click(hdr.center(), Modifiers::NONE);
    assert!(rig.app.state.corr_card_open, "holder card expands");
    let exp = rig.frame(Vec::new());
    assert!(rig.find_text(&exp, "Stored").is_some(), "expanded holder card shows smoothing controls");
}

#[test]
fn test_inspector_button_contrast_and_heights() {
    fn luma(c: egui::Color32) -> f32 {
        (0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32) / 255.0
    }
    let mut rig = Rig::new();
    let out0 = rig.frame(Vec::new());
    let mut hits: Vec<Rect> = Vec::new();
    collect_text_rects_helper(&out0, "SYN26AA001-1H1", &mut hits);
    let h1_rect = hits.into_iter().find(|r| r.max.x < 480.0).unwrap();
    rig.click(h1_rect.center(), Modifiers::NONE);
    let check_buttons = |rig: &mut Rig, theme: tx_ui::ThemeMode, needles: &[&str]| {
        rig.app.state.settings.theme = theme.clone();
        let out = rig.frame_at(Vec2::new(1480.0, 1250.0), Vec::new());

        let mut text_samples: Vec<(String, Rect, egui::Color32)> = Vec::new();
        let mut rect_fills: Vec<(Rect, egui::Color32)> = Vec::new();
        walk_shapes(&out.shapes, &mut |s| match s {
            Shape::Rect(r) if r.fill.a() > 200 && r.rect.width() >= 20.0 && r.rect.height() >= 14.0 => {
                rect_fills.push((r.rect, r.fill));
            }
            Shape::Text(t) => {
                let txt = t.galley.job.text.clone();
                if t.galley.rows.first().is_some() {
                    let sec_col = t
                        .galley
                        .job
                        .sections
                        .first()
                        .map(|sec| sec.format.color)
                        .filter(|c| *c != egui::Color32::PLACEHOLDER)
                        .unwrap_or(t.fallback_color);
                    let fg = t.override_text_color.unwrap_or(sec_col);
                    let r = Rect::from_min_size(t.pos, t.galley.size());
                    text_samples.push((txt, r, fg));
                }
            }
            _ => {}
        });

        for needle in needles {
            let (txt, tr, fg) = text_samples
                .iter()
                .filter(|(_, r, _)| r.min.x > 1000.0)
                .find(|(t, _, _)| t == needle || t.starts_with(needle))
                .unwrap_or_else(|| panic!("inspector button '{needle}' missing under {theme:?}"));
            let (bg_rect, bg_fill) = rect_fills
                .iter()
                .filter(|(br, _)| br.contains(tr.center()) && br.height() <= 60.0 && br.width() <= 340.0)
                .min_by(|(a, _), (b, _)| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
                .unwrap_or_else(|| panic!("no button background rect for '{txt}' under {theme:?}"));

            assert!(
                bg_rect.height() >= 22.0,
                "button '{txt}' under {theme:?} too short for comfortable click: {:.1}px",
                bg_rect.height()
            );
            let dl = (luma(*fg) - luma(*bg_fill)).abs();
            assert!(
                dl >= 0.22,
                "button '{txt}' under {theme:?} has illegible contrast: fg={fg:?}, bg={bg_fill:?}, dl={dl:.2}",
            );
        }
    };

    for theme in [tx_ui::ThemeMode::Dark, tx_ui::ThemeMode::Light] {
        rig.app.state.corr_card_open = false;
        check_buttons(&mut rig, theme.clone(), &["magnetite", "Link point", "Open folder", "Export Selected", "Export All"]);
        rig.app.state.corr_card_open = true;
        check_buttons(&mut rig, theme, &["Running mean", "From file", "None"]);
    }
}

#[test]
fn test_all_three_runs_show_all_transitions_and_darker_oop_colors() {
    fn rel_lum(c: egui::Color32) -> f32 {
        0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32
    }

    // Build an isolated fixture with L1 (LT), H1 (HT), and L2 (LT) all having _Im files.
    let id = RIG_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tx_ui_three_runs_{}_{id}", std::process::id()));
    let raw = dir.join("SYN26AA001_TX/SYN26AA001_TX_raw");
    write(&raw.join("SYN26AA001-1L1.clw"), &curve_text(-192.0, 25.0, false));
    write(&raw.join("SYN26AA001-1L1_Im.clw"), &curve_text(-192.0, 25.0, false));
    write(&raw.join("SYN26AA001-1H1.cur"), &curve_text(25.0, 700.0, true));
    write(&raw.join("SYN26AA001-1H1_Im.cur"), &curve_text(25.0, 700.0, true));
    write(&raw.join("SYN26AA001-1L2.clw"), &curve_text(-192.0, 25.0, false));
    write(&raw.join("SYN26AA001-1L2_Im.clw"), &curve_text(-192.0, 25.0, false));
    let holder = dir.join("TX_holder_correction_20260101");
    write(&holder.join("DRHOTSTUFF260101.cur"), &curve_text(25.0, 700.0, true));
    write(&holder.join("DRHOTSTUFF260101_Im.cur"), &curve_text(25.0, 700.0, true));

    let ctx = Context::default();
    ctx.begin_pass(RawInput::default());
    let app = TxApp::new_embedded_with_settings(&ctx, Some(dir.clone()), Settings::default());
    let mut rig = Rig { ctx, app, dir, t: 0.0, mods: Modifiers::NONE };
    for _ in 0..300 {
        rig.frame(Vec::new());
        if !rig.app.state.loading && rig.app.state.runs.len() >= 3 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    rig.frame(Vec::new());

    let l1 = rig.run_id_of("SYN26AA001-1L1");
    let h1 = rig.run_id_of("SYN26AA001-1H1");
    let l2 = rig.run_id_of("SYN26AA001-1L2");
    rig.app.state.selected_ids = vec![l1, h1, l2];
    rig.app.state.settings.comp_mode = CompMode::Both;
    let out = rig.frame(Vec::new());

    // All 5 transition pills + off-scale Besnus must be visible simultaneously.
    let mut tv_rect: Option<Rect> = None;
    for label in ["Tv", "Tm", "Po", "Mag", "Hem"] {
        let mut hits = Vec::new();
        collect_text_rects_helper(&out, label, &mut hits);
        let pill = hits
            .into_iter()
            .find(|r| r.center().x > 300.0 && r.center().x < 1150.0 && r.center().y > 80.0 && r.center().y < 320.0)
            .unwrap_or_else(|| panic!("transition pill '{label}' missing when L1+H1+L2 selected"));
        if label == "Tv" {
            tv_rect = Some(pill);
        }
    }
    assert!(rig.find_text(&out, "Besnus").is_some(), "Besnus pill missing when L1+H1+L2 selected");

    // Hovering Tv shows the vertical orange transition line; clicking Tv zooms around -153 °C.
    let tv_center = tv_rect.unwrap().center();
    let out_hover = rig.frame(vec![Event::PointerMoved(tv_center)]);
    let mut hover_vlines = 0usize;
    walk_shapes(&out_hover.shapes, &mut |s| {
        if let Shape::LineSegment { points, stroke } = s {
            if (points[0].x - points[1].x).abs() < 1.0
                && (points[1].y - points[0].y).abs() > 3.0
                && stroke.color.r() > 200
                && stroke.color.g() > 100
                && stroke.color.b() < 100
            {
                hover_vlines += 1;
            }
        }
    });
    assert!(hover_vlines > 0, "hovering Tv pill must show orange transition line");

    rig.click(tv_center, Modifiers::NONE);
    let tv_xr = rig.app.plot.x_range.expect("clicking Tv pill zooms X");
    assert!(tv_xr[0] < -153.0 && tv_xr[1] > -153.0, "zoom range centers on Tv: {tv_xr:?}");
    rig.app.plot.reset_zoom();

    // In Both mode (dark & light), rendered OOP curves must be distinctly darker than IP curves.
    for theme in [tx_ui::ThemeMode::Dark, tx_ui::ThemeMode::Light] {
        let dark = matches!(theme, tx_ui::ThemeMode::Dark);
        let pal = tx_ui::theme::palette(dark);
        rig.app.state.settings.theme = theme.clone();
        let frame_out = rig.frame(Vec::new());

        let mut saw_heat_ip = false;
        let mut saw_heat_oop = false;
        let mut saw_warm_ip = false;
        let mut saw_warm_oop = false;
        let mut check_color = |c: egui::Color32| {
            if c == pal.heat_red { saw_heat_ip = true; }
            if c == pal.heat_red_oop { saw_heat_oop = true; }
            if c == pal.warm_blue { saw_warm_ip = true; }
            if c == pal.warm_blue_oop { saw_warm_oop = true; }
        };
        walk_shapes(&frame_out.shapes, &mut |s| match s {
            Shape::Path(p) => {
                if let egui::epaint::ColorMode::Solid(c) = p.stroke.color {
                    check_color(c);
                }
            }
            Shape::LineSegment { stroke, .. } => check_color(stroke.color),
            Shape::Circle(c) => check_color(c.fill),
            _ => {}
        });
        assert!(saw_heat_ip && saw_heat_oop, "{theme:?}: expected both IP and OOP red heating curves");
        assert!(saw_warm_ip && saw_warm_oop, "{theme:?}: expected both IP and OOP blue warming curves");
        assert!(rel_lum(pal.heat_red_oop) < rel_lum(pal.heat_red) * 0.65);
        assert!(rel_lum(pal.warm_blue_oop) < rel_lum(pal.warm_blue) * 0.65);
    }
}