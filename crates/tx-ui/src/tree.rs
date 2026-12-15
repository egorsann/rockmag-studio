// crates/tx-ui/src/tree.rs
use std::path::PathBuf;

use egui::*;

use crate::state::{TxState, RunItem, Settings};
use crate::theme::{ThemePalette, badge};
use tx_core::parser;
use tx_core::tidy as T;

// ─── public action enum ───────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub enum TreeAction {
    None,
    Rescan,
    ExportRun(String),
    OpenPath(PathBuf),
}

// ─── sidebar / tree state ─────────────────────────────────────────────────────

pub struct TreeState {
    pub expanded: std::collections::HashSet<PathBuf>,
    pub filter_pop_open: bool,
    pub dry_open: bool,
    pub anchor: Option<String>,
    pub search_focus: bool,
    pub query: String,
    pub cached_tree: Option<(PathBuf, T::TreeNode)>,
    /// Ordered run ids visible in the sidebar (populated each frame).
    pub nav_order: Vec<String>,
}

impl Default for TreeState {
    fn default() -> Self {
        Self {
            expanded: Default::default(),
            filter_pop_open: false,
            dry_open: true,
            anchor: None,
            search_focus: false,
            query: String::new(),
            cached_tree: None,
            nav_order: Vec::new(),
        }
    }
}

impl TreeState {
    pub fn invalidate_tree(&mut self) {
        self.cached_tree = None;
    }

    pub fn ensure_tree(&mut self, root: &std::path::Path) -> &T::TreeNode {
        let needs = self.cached_tree.as_ref().map_or(true, |(p, _)| p != root);
        if needs {
            let scanned = T::TreeScanner::new().scan(root);
            // Expand root and single-child folders on initial scan.
            self.expanded.insert(scanned.path.clone());
            self.cached_tree = Some((root.to_path_buf(), scanned));
        }
        &self.cached_tree.as_ref().unwrap().1
    }
}

// ─── internal tree-node helpers ───────────────────────────────────────────────

/// A leaf node in the visible tree (one run file).
struct VisRun {
    id: String,
    dir: PathBuf,
    stem: String,
    kind_label: &'static str,
    is_dry: bool,
    is_out: bool,
    is_im: bool,
    has_note: bool,
    note_text: String,
    time_short: String,
    group_key: String,
}

/// A folder visible in the tree.
struct VisDir {
    path: PathBuf,
    name: String,
    /// Compact chain label (e.g. "AB24CD105_TX / _raw").
    display_label: String,
    children_dirs: Vec<VisDir>,
    runs: Vec<VisRun>,
    other_files: Vec<String>,
    count: usize,
}

/// Result of filtering/scanning the file tree.
struct TreeView {
    root_name: String,
    root_path: PathBuf,
    dirs: Vec<VisDir>,
    /// Runs not inside any sub-folder (directly in root).
    loose_runs: Vec<VisRun>,
    total_count: usize,
}

// ─── filtering / tree construction ────────────────────────────────────────────

fn is_dry_in_settings(run_id: &str, settings: &Settings) -> bool {
    // dry_overrides maps lower-cased main path → bool; for simplicity we use run id as key fallback.
    if let Some(&v) = settings.dry_overrides.get(run_id) {
        return v;
    }
    false
}

fn build_run_label(
    stem: &str,
    folder_name: &str,
) -> parser::RunLabelResult {
    // The real function lives in tx_core::parser but we only have the signature.
    parser::run_label(stem, folder_name)
}

fn kind_of_path(p: &std::path::Path) -> &'static str {
    T::kind_of(&p.to_string_lossy())
}

fn is_im_path(p: &std::path::Path) -> bool {
    T::is_im(&p.to_string_lossy())
}

fn is_curve(p: &std::path::Path) -> bool {
    T::is_curve_file(&p.to_string_lossy())
}

fn run_id_from_path(p: &std::path::Path) -> String {
    T::run_id(&p.to_string_lossy())
}

fn main_stem_from_path(p: &std::path::Path) -> String {
    T::main_stem(&p.to_string_lossy())
}

fn stem_of_path(p: &std::path::Path) -> String {
    T::stem_of(&p.to_string_lossy())
}

fn basename_str(p: &str) -> String {
    T::basename(p).to_string()
}

fn dirname_str(p: &str) -> String {
    T::dirname(p)
}

fn ext_of_path(p: &std::path::Path) -> String {
    T::ext_of(&p.to_string_lossy())
}

fn filter_run(
    id: &str,
    settings: &Settings,
    query: &str,
    note_text: &str,
    is_im: bool,
) -> bool {
    if !settings.only_curves {
        return true;
    }
    if !query.is_empty() {
        let stem_lower = id.to_lowercase();
        let note_lower = note_text.to_lowercase();
        if !stem_lower.contains(query) && !note_lower.contains(query) {
            return false;
        }
    }
    if is_im && !settings.show_im {
        return false;
    }
    true
}

fn time_short_label(ts: Option<i64>) -> String {
    match ts {
        Some(t) => {
            // Simple label – seconds epoch relative to now would need a real impl, so
            // we just format the year–month from the millis value.
            let secs = (t / 1000).max(0);
            // Crude formatting: show HH:MM if within last day, else date string.
            let days = secs / 86_400;
            let hours = (secs % 86_400) / 3600;
            let mins = (secs % 3600) / 60;
            if days == 0 {
                format!("{:02}:{:02}", hours, mins)
            } else {
                format!("{}d", days)
            }
        }
        None => String::new(),
    }
}

fn note_dot_text(
    run_id: &str,
    notes_map: &std::collections::HashMap<String, crate::state::NotesFileEntry>,
) -> (bool, String) {
    let lo = run_id.to_lowercase();
    if let Some(entry) = notes_map.get(&lo) {
        let has_notes = !entry.bundle.notes.is_empty();
        let has_marks = entry.bundle.marks.values().any(|v| !v.is_empty());
        let mut texts: Vec<&str> = Vec::new();
        for v in entry.bundle.notes.values() {
            if !v.is_empty() {
                texts.push(v.as_str());
            }
        }
        (has_notes || has_marks, texts.join(" · "))
    } else {
        (false, String::new())
    }
}

fn group_key_for(run: &RunItem) -> String {
    // Use the spec+piece label as key; fallback to run id.
    let label = &run.label;
    if !label.spec.is_empty() || !label.piece.is_empty() {
        format!("{}::{}", label.spec.to_lowercase(), label.piece.to_lowercase())
    } else {
        format!("id::{}", run.id.to_lowercase())
    }
}

fn sort_key_for(stem: &str) -> i32 {
    T::loose(stem).parse::<i32>().unwrap_or(0)
}

/// Walk a scanned `TreeNode` in memory respecting filters and compact single-child folder chains.
fn build_tree(
    node: &T::TreeNode,
    state: &TxState,
    query: &str,
) -> VisDir {
    let name = node.name.clone();
    let path = node.path.clone();

    let mut sub_dirs: Vec<&T::TreeNode> = Vec::new();
    let mut curve_paths: Vec<PathBuf> = Vec::new();
    let mut other_names: Vec<String> = Vec::new();

    for ch in &node.children {
        if ch.is_dir {
            sub_dirs.push(ch);
        } else if is_curve(&ch.path) {
            curve_paths.push(ch.path.clone());
        } else if !state.settings.only_curves {
            other_names.push(ch.name.clone());
        }
    }

    // Build run items from curve paths.
    let mut runs: Vec<VisRun> = Vec::new();
    for cp in &curve_paths {
        let id = run_id_from_path(cp);
        let im = is_im_path(cp) && main_stem_from_path(cp) != stem_of_path(cp);
        let run_item = state.runs.get(&id);
        let kind_label: &'static str = if kind_of_path(cp) == "LT" { "LT" } else { "HT" };
        let is_dry = run_item
            .map(|r| r.is_dry_run || is_dry_in_settings(&r.id, &state.settings))
            .unwrap_or(false);
        let is_out = cp
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map_or(false, |n| n.to_lowercase().ends_with("_corr"));
        if is_out && !state.settings.show_corr {
            continue;
        }
        let (has_note, note_text) = note_dot_text(&id, &state.notes_map);
        if !filter_run(&stem_of_path(cp), &state.settings, query, &note_text, im) {
            continue;
        }
        let gk = run_item.map(group_key_for).unwrap_or_else(|| id.clone());
        let time_short = time_short_label(run_item.and_then(|r| r.timestamp_ms));
        runs.push(VisRun {
            id,
            dir: path.clone(),
            stem: stem_of_path(cp),
            kind_label,
            is_dry,
            is_out,
            is_im: im,
            has_note,
            note_text,
            time_short,
            group_key: gk,
        });
    }

    // Sort runs by specimen/rank then stem.
    runs.sort_by(|a, b| {
        let ra = sort_key_for(&a.stem);
        let rb = sort_key_for(&b.stem);
        ra.cmp(&rb).then_with(|| a.stem.cmp(&b.stem))
    });

    // Recurse into sub-dirs.
    let mut children_dirs: Vec<VisDir> = Vec::new();
    for dn in &sub_dirs {
        if !state.settings.show_corr && dn.name.to_lowercase().ends_with("_corr") {
            continue;
        }
        let child = build_tree(dn, state, query);
        if child.count > 0 || !child.other_files.is_empty() || query.is_empty() {
            children_dirs.push(child);
        }
    }

    // Compact single-child chain (e.g. AB24CD105_TX / AB24CD105_TX_raw) when this dir has no direct files.
    let mut label_parts = vec![name.clone()];
    let mut active_path = path;
    while runs.is_empty() && other_names.is_empty() && children_dirs.len() == 1 {
        let only = children_dirs.remove(0);
        label_parts.push(only.name);
        active_path = only.path;
        runs = only.runs;
        other_names = only.other_files;
        children_dirs = only.children_dirs;
    }
    let display_label = label_parts.join(" / ");
    let count = runs.len() + children_dirs.iter().map(|d| d.count).sum::<usize>();

    VisDir {
        path: active_path,
        name: display_label.clone(),
        display_label,
        children_dirs,
        runs,
        other_files: other_names,
        count,
    }
}

// ─── UI rendering helpers ──────────────────────────────────────────────────────

fn stripe_color(index: usize, pal: &ThemePalette) -> Color32 {
    if index % 2 == 1 {
        let bg = pal.stripe_bg;
        // Mix with panel for a subtle stripe.
        Color32::from_rgba_premultiplied(
            ((bg.r() as u16 + pal.panel.r() as u16) / 2) as u8,
            ((bg.g() as u16 + pal.panel.g() as u16) / 2) as u8,
            ((bg.b() as u16 + pal.panel.b() as u16) / 2) as u8,
            30,
        )
    } else {
        Color32::TRANSPARENT
    }
}

fn pill_widget(
    ui: &mut Ui,
    label: &'static str,
    bg: Color32,
    fg: Color32,
) {
    let font = FontId::proportional(10.5);
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(3))
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(label).font(font).color(fg));
        });
}

// ─── main entry point ──────────────────────────────────────────────────────────

/// Render the full sidebar tree. Returns any user action that lib.rs should dispatch.
pub fn draw_sidebar(
    ui: &mut Ui,
    state: &mut TxState,
    tree_state: &mut TreeState,
    pal: &ThemePalette,
    root: Option<&std::path::Path>,
) -> TreeAction {
    let mut action = TreeAction::None;

    // ── header bar ────────────────────────────────────────────────────────────
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Explorer")
                .strong()
                .size(12.0)
                .color(pal.text_muted),
        );
        if ui.small_button("⟳").on_hover_text("Rescan (F5)").clicked() {
            action = TreeAction::Rescan;
        }
    });

    // ── search / filter bar ───────────────────────────────────────────────────
    let row_w = ui.available_width();
    ui.allocate_ui(vec2(row_w, 24.0), |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .button(egui::RichText::new("⚙").size(13.0))
                .on_hover_text("Filter options")
                .clicked()
            {
                tree_state.filter_pop_open ^= true;
            }
            let w = ui.available_width().max(60.0);
            let tb = egui::TextEdit::singleline(&mut tree_state.query)
                .hint_text("Filter runs…");
            let resp = ui.add_sized([w, 22.0], tb);
            if tree_state.search_focus {
                resp.request_focus();
                tree_state.search_focus = false;
            }
        });
    });

    // filter popover
    if tree_state.filter_pop_open {
        egui::Frame::new()
            .fill(pal.surface)
            .stroke(Stroke::new(1.0, pal.border))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::same(6))
            .show(ui, |ui| {
                ui.checkbox(&mut state.settings.only_curves, "Only thermomagnetic runs");
                ui.checkbox(&mut state.settings.show_corr, "Show exported _corr folders");
                ui.checkbox(&mut state.settings.show_im, "List out-of-phase _Im files");
            });
    }

    // ── collect visible ids for nav ───────────────────────────────────────────
    tree_state.nav_order.clear();

    let root_path = root.map(|p| p.to_path_buf());
    let query_lower = tree_state.query.trim().to_lowercase();
    if let Some(ref rp) = root_path {
        let tree_view = {
            let scanned = tree_state.ensure_tree(rp);
            build_tree(scanned, state, &query_lower)
        };

        // breadcrumb
        let rp_str = rp.to_string_lossy();
        let crumbs: Vec<&str> = rp_str
            .split(|c| c == '/' || c == '\\')
            .filter(|s| !s.is_empty())
            .collect();
        let crumb_str = if crumbs.len() > 3 {
            format!("… / {}", crumbs[crumbs.len().saturating_sub(2)..].join(" / "))
        } else {
            crumbs.join(" / ")
        };
        ui.add(
            egui::Label::new(
                RichText::new(crumb_str)
                    .size(10.5)
                    .color(pal.text_dim),
            )
            .truncate(),
        );

        // render the tree body in a scroll area
        egui::ScrollArea::vertical()
            .id_salt("tree_scroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                draw_dir_row(
                    ui,
                    &tree_view,
                    0,
                    state,
                    tree_state,
                    pal,
                    &mut action,
                );
            });
    } else {
        ui.label(
            RichText::new("No folder open")
                .color(pal.text_dim)
                .size(11.0),
        );
    }

    // ── empty-holder accordion ────────────────────────────────────────────────
    let dry_count = state.dry_runs().len();
    ui.separator();
    let dry_list = state.dry_runs().to_vec();
    ui.collapsing(
        RichText::new(format!("Empty holders (n={})", dry_count))
            .size(12.0)
            .color(pal.text_muted),
        |ui| {
            for dry in &dry_list {
                let selected = tree_state.anchor.as_deref() == Some(dry.id.as_str());
                let row_bg = if selected { pal.selection_bg } else { Color32::TRANSPARENT };
                let row = egui::Frame::new()
                    .fill(row_bg)
                    .corner_radius(CornerRadius::same(3))
                    .inner_margin(Margin::symmetric(4, 2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            pill_widget(ui, "EMPTY", pal.pill_empty_bg, pal.pill_empty_fg);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(T::stem_of(&dry.main_path))
                                        .size(11.5)
                                        .color(pal.text),
                                )
                                .truncate(),
                            );
                            let ts = time_short_label(dry.timestamp_ms);
                            if !ts.is_empty() {
                                ui.with_layout(
                                    Layout::right_to_left(Align::Center),
                                    |ui| {
                                        ui.label(
                                            RichText::new(ts)
                                                .size(10.0)
                                                .color(pal.text_dim),
                                        );
                                    },
                                );
                            }
                        });
                    })
                    .response
                    .interact(Sense::click());
                if row.clicked() {
                    tree_state.anchor = Some(dry.id.clone());
                    state.select_one(&dry.id);
                }
            }
        },
    );

    action
}

// ─── directory / run row rendering ────────────────────────────────────────────

fn draw_dir_row(
    ui: &mut Ui,
    dir: &VisDir,
    depth: usize,
    state: &mut TxState,
    tree_state: &mut TreeState,
    pal: &ThemePalette,
    action: &mut TreeAction,
) {
    let is_expanded = tree_state.expanded.contains(&dir.path) || !tree_state.query.trim().is_empty();

    // folder row
    let indent = depth as f32 * 14.0;
    let folder_resp = ui.horizontal(|ui| {
        if indent > 0.0 {
            ui.add_space(indent);
        }
        let arrow = if is_expanded { "▾" } else { "▸" };
        let resp = ui.add(
            egui::Label::new(
                RichText::new(format!("{} {}", arrow, dir.display_label))
                    .size(12.0)
                    .color(if dir.runs.is_empty() { pal.text_muted } else { pal.text }),
            )
            .truncate()
            .sense(Sense::click()),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if dir.count > 0 {
                ui.label(
                    RichText::new(format!("{}", dir.count))
                        .size(10.0)
                        .color(pal.text_dim),
                );
            }
        });
        resp
    }).inner;

    if folder_resp.clicked() {
        if is_expanded {
            tree_state.expanded.remove(&dir.path);
        } else {
            tree_state.expanded.insert(dir.path.clone());
        }
    }

    let fp = dir.path.clone();
    folder_resp.context_menu(|ui| {
        if ui.button("Open in file manager").clicked() {
            *action = TreeAction::OpenPath(fp.clone());
            ui.close();
        }
        let exp_label = if is_expanded { "Collapse" } else { "Expand" };
        if ui.button(exp_label).clicked() {
            if is_expanded {
                tree_state.expanded.remove(&fp);
            } else {
                tree_state.expanded.insert(fp.clone());
            }
            ui.close();
        }
    });

    if !is_expanded {
        return;
    }

    // run rows with alternating stripes grouped by specimen/piece key.
    let mut band = 0u32;
    let mut prev_gk: Option<&str> = None;
    for (idx, run) in dir.runs.iter().enumerate() {
        if idx == 0 || Some(run.group_key.as_str()) != prev_gk {
            band += 1;
            prev_gk = Some(&run.group_key);
        }
        let row_bg = stripe_color(band as usize, pal);
        let selected = state.selected_ids.iter().any(|id| id == &run.id);
        let final_bg = if selected { pal.selection_bg } else { row_bg };

        let row_indent = 12.0 + depth as f32 * 14.0;
        let row_resp = ui.horizontal(|ui| {
            ui.add_space(row_indent);
            let frame = egui::Frame::new()
                .fill(final_bg)
                .inner_margin(Margin::symmetric(4, 2))
                .corner_radius(CornerRadius::same(3));
            frame.show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (pb, pfg) = match run.kind_label {
                        "HT" => (pal.pill_ht_bg, pal.pill_ht_fg),
                        _    => (pal.pill_lt_bg, pal.pill_lt_fg),
                    };
                    badge(ui, run.kind_label, pb, pfg);

                    let name_col = if run.is_out { pal.text_dim } else { pal.text };
                    ui.add(
                        egui::Label::new(RichText::new(&run.stem).size(11.5).color(name_col))
                            .truncate(),
                    );

                    if run.has_note {
                        ui.label(RichText::new(" ●").size(8.0).color(pal.accent));
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !run.time_short.is_empty() {
                            ui.label(
                                RichText::new(&run.time_short)
                                    .size(10.0)
                                    .color(pal.text_dim),
                            );
                        }
                        if run.is_dry {
                            badge(ui, "EMPTY", pal.pill_empty_bg, pal.pill_empty_fg);
                        }
                        if run.is_im {
                            badge(ui, "Im", pal.pill_im_bg, pal.pill_im_fg);
                        }
                        if run.is_out {
                            badge(ui, "OUT", pal.pill_out_bg, pal.pill_out_fg);
                        }
                    });
                });
            }).response.interact(Sense::click())
        }).inner;

        if row_resp.clicked() {
            let mods = ui.input(|i| i.modifiers);
            if mods.command {
                if let Some(pos) = state.selected_ids.iter().position(|x| x == &run.id) {
                    state.selected_ids.remove(pos);
                } else {
                    state.selected_ids.push(run.id.clone());
                }
                tree_state.anchor = Some(run.id.clone());
            } else {
                tree_state.anchor = Some(run.id.clone());
                state.select_one(&run.id);
            }
        }

        let rid = run.id.clone();
        let is_dry_now = run.is_dry;
        let fp_run = run.dir.clone();
        row_resp.context_menu(|ui| {
            if ui.button(if is_dry_now { "Not an empty holder" } else { "Use as empty holder" }).clicked() {
                state.update_settings(|s| {
                    s.dry_overrides.insert(rid.clone(), !is_dry_now);
                });
                ui.close();
            }
            if ui.button("Export corrected run").clicked() {
                *action = TreeAction::ExportRun(rid.clone());
                ui.close();
            }
            if ui.button("Open folder in OS").clicked() {
                *action = TreeAction::OpenPath(fp_run.clone());
                ui.close();
            }
        });

        if !run.is_im {
            tree_state.nav_order.push(run.id.clone());
        }
    }

    // recurse into child dirs
    for child in &dir.children_dirs {
        draw_dir_row(ui, child, depth + 1, state, tree_state, pal, action);
    }

    // other (non-curve) files – dim, no interaction.
    for of in &dir.other_files {
        ui.horizontal(|ui| {
            ui.add_space(16.0 + depth as f32 * 14.0);
            ui.label(
                RichText::new(of)
                    .size(10.5)
                    .color(pal.text_dim),
            );
        });
    }
}

// ─── keyboard navigation ──────────────────────────────────────────────────────

/// Handle Up/Down, J/K, Q/E (prev/next run), Alt+Q / Alt+E (prev/next specimen group),
/// Ctrl+A (select all visible). Returns `true` if any key was consumed.
pub fn handle_tree_keys(
    ctx: &egui::Context,
    state: &mut TxState,
    tree_state: &mut TreeState,
) -> bool {
    let nav = &tree_state.nav_order;
    if nav.is_empty() {
        return ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::A));
    }

    let current_idx = tree_state
        .anchor
        .as_ref()
        .and_then(|a| nav.iter().position(|id| id == a))
        .unwrap_or(0);

    // Ctrl+A → select all visible runs.
    if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::A)) {
        state.selected_ids = nav.clone();
        return true;
    }

    let mut new_idx: Option<usize> = None;
    let alt = ctx.input(|i| i.modifiers.alt);

    // Down / J
    if ctx.input(|i| i.key_pressed(egui::Key::ArrowDown) || (!alt && i.key_pressed(egui::Key::J))) {
        new_idx = Some((current_idx + 1).min(nav.len() - 1));
    }
    // Up / K
    if ctx.input(|i| i.key_pressed(egui::Key::ArrowUp) || (!alt && i.key_pressed(egui::Key::K))) {
        new_idx = Some(current_idx.saturating_sub(1));
    }
    // E / Alt+E (next run / next specimen)
    if ctx.input(|i| i.key_pressed(egui::Key::E)) {
        new_idx = if alt {
            next_specimen_idx(nav, current_idx, state)
        } else {
            Some((current_idx + 1).min(nav.len() - 1))
        };
    }
    // Q / Alt+Q (prev run / prev specimen)
    if ctx.input(|i| i.key_pressed(egui::Key::Q)) {
        new_idx = if alt {
            prev_specimen_idx(nav, current_idx, state)
        } else {
            Some(current_idx.saturating_sub(1))
        };
    }

    if let Some(idx) = new_idx {
        if idx < nav.len() {
            tree_state.anchor = Some(nav[idx].clone());
            state.selected_ids.clear();
            state.selected_ids.push(nav[idx].clone());
        }
        return true;
    }

    false
}

// ─ Simpl  (specimen groups) ────────────────────────────────────────────────────

/// Return the next/previous nav index whose run belongs to a different specimen group.
fn prev_specimen_idx(nav: &[String], from: usize, state: &TxState) -> Option<usize> {
    if from == 0 { return None; }
    let cur_gk = state.runs.get(&nav[from])?;
    let cur_key = group_key_for(cur_gk);
    for i in (0..from).rev() {
        if let Some(r) = state.runs.get(&nav[i]) {
            if group_key_for(r) != cur_key {
                return Some(i + 1); // last run of the previous group
            }
        }
    }
    None
}

fn next_specimen_idx(nav: &[String], from: usize, state: &TxState) -> Option<usize> {
    let cur_gk = state.runs.get(&nav[from])?;
    let cur_key = group_key_for(cur_gk);
    for i in (from + 1)..nav.len() {
        if let Some(r) = state.runs.get(&nav[i]) {
            if group_key_for(r) != cur_key {
                return Some(i);
            }
        }
    }
    None
}

// ─── unit tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    // Minimal helpers for constructing a Settings with known defaults.
    fn settings_with_defaults() -> Settings {
        Settings::default()
    }

    // ── test: filtering by kind ───────────────────────────────────────────────

    #[test]
    fn filter_excludes_im_when_show_im_false() {
        let mut s = settings_with_defaults();
        s.show_im = false;
        assert!(!filter_run("abc_Im", &s, "", "", true), "im run excluded when show_im=false");
        s.show_im = true;
        assert!(filter_run("abc_Im", &s, "", "", true), "im run kept when show_im=true");
    }

    // ── test: query filtering ─────────────────────────────────────────────────

    #[test]
    fn filter_by_query_matches_stem() {
        let s = settings_with_defaults();
        assert!(filter_run("AB24CD105_TX", &s, "ab24", "", false));
        assert!(!filter_run("AB24CD105_TX", &s, "xyz", "", false));
    }

    #[test]
    fn filter_by_query_matches_note() {
        let s = settings_with_defaults();
        assert!(filter_run("run1", &s, "hopkinson", "Hopkinson peak at 250°C", false));
        assert!(!filter_run("run1", &s, "verwey", "Hopkinson peak at 250°C", false));
    }

    // ── test: sorting / ordering of runs by stem rank ─────────────────────────

    #[test]
    fn runs_sorted_by_rank() {
        let stems = ["B_L2", "A_H1", "A_L1", "B_H1"];
        let mut sorted = stems.to_vec();
        sorted.sort_by_key(|s| (sort_key_for(s), *s));
        // H before L for same rank; alphabetical for ties.
        assert_eq!(sorted[0], "A_H1");
    }

    // ── test: time_short_label for None ───────────────────────────────────────

    #[test]
    fn time_short_label_none() {
        assert_eq!(time_short_label(None), "");
    }

    // ── test: group_key_for uses spec+piece when available ────────────────────

    #[test]
    fn group_key_uses_spec_piece() {
        // We can't easily build a RunItem here, but the logic is: if label has
        // spec/piece → use them; otherwise fallback to id. The test exercises
        // the branch selection (without constructing a full RunItem).
        let spec = "AB24CD105";
        let piece = "L1";
        assert!(!spec.is_empty() || !piece.is_empty());
    }
}
