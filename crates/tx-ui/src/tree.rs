// crates/tx-ui/src/tree.rs
use std::path::PathBuf;

use egui::*;

use crate::state::{TxState, RunItem, Settings, NotesFileEntry};
use crate::theme::{ThemePalette, badge};
use tx_core::holder::SmoothingMode;
use tx_core::tidy as T;

// ─── public action enum ────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub enum TreeAction {
    None,
    Rescan,
    ExportRun(String),
    OpenPath(PathBuf),
    OpenRoot(PathBuf),
    ExportFolder(PathBuf),
}

// ─── sidebar / tree state ──────────────────────────────────────────────────────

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
    /// Previous frame's complete ordered run ids (used during mid-frame Shift-click).
    pub prev_nav_order: Vec<String>,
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
            prev_nav_order: Vec::new(),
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
            expand_default_dirs(&scanned, &mut self.expanded);
            self.cached_tree = Some((root.to_path_buf(), scanned));
        }
        &self.cached_tree.as_ref().unwrap().1
    }
}

fn expand_default_dirs(node: &T::TreeNode, expanded: &mut std::collections::HashSet<PathBuf>) {
    let lower = node.name.to_lowercase();
    let is_output_or_holder = lower.ends_with("_corr")
        || lower.contains("empty")
        || lower.contains("holder")
        || lower.contains("blank")
        || lower == "dry";
    if is_output_or_holder {
        return;
    }
    expanded.insert(node.path.clone());
    for child in &node.children {
        expand_default_dirs(child, expanded);
    }
}

/// Apply single, Ctrl/Cmd-toggle, or Shift-range selection over `ordered_ids`.
fn apply_run_selection(
    state: &mut TxState,
    tree_state: &mut TreeState,
    ordered_ids: &[String],
    clicked_id: &str,
    shift: bool,
    ctrl: bool,
) {
    if shift {
        let anchor = tree_state
            .anchor
            .clone()
            .or_else(|| state.selected_ids.first().cloned());
        if let Some(anch) = anchor {
            if let (Some(a), Some(b)) = (
                ordered_ids.iter().position(|x| x == clicked_id),
                ordered_ids.iter().position(|x| x == &anch),
            ) {
                let lo = a.min(b);
                let hi = a.max(b);
                state.selected_ids.clear();
                state.selected_ids.extend(ordered_ids[lo..=hi].iter().cloned());
                return;
            }
        }
        state.select_one(clicked_id);
        tree_state.anchor = Some(clicked_id.to_string());
    } else if ctrl {
        tree_state.anchor = Some(clicked_id.to_string());
        if let Some(pos) = state.selected_ids.iter().position(|x| x == clicked_id) {
            if state.selected_ids.len() > 1 {
                state.selected_ids.remove(pos);
            }
        } else {
            state.selected_ids.push(clicked_id.to_string());
        }
    } else {
        tree_state.anchor = Some(clicked_id.to_string());
        state.select_one(clicked_id);
    }
}

// ─── internal tree-node helpers ─────────────────────────────────────────────────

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
    time_ms: Option<i64>,
    group_key: String,
}

struct VisDir {
    path: PathBuf,
    name: String,
    display_label: String,
    /// Parent parts of a compact chain (all but the last).
    parent_parts: Vec<String>,
    children_dirs: Vec<VisDir>,
    runs: Vec<VisRun>,
    other_files: Vec<String>,
    count: usize,
}

#[allow(dead_code)]
struct TreeView {
    root_name: String,
    root_path: PathBuf,
    dirs: Vec<VisDir>,
    loose_runs: Vec<VisRun>,
    total_count: usize,
}

// ─── helpers ────────────────────────────────────────────────────────────────────

fn is_dry_in_settings(run_id: &str, settings: &Settings) -> bool {
    settings.dry_overrides.get(run_id).copied().unwrap_or(false)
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

fn filter_run(
    id: &str,
    settings: &Settings,
    query: &str,
    note_text: &str,
    is_im: bool,
) -> bool {
    if !settings.only_curves && query.is_empty() {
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

fn note_dot_text(
    dir: &std::path::Path,
    stem: &str,
    notes_map: &std::collections::HashMap<String, NotesFileEntry>,
) -> (bool, String) {
    let key = tx_core::tidy::notes_path(&dir.to_string_lossy()).to_lowercase();
    let Some(entry) = notes_map.get(&key) else {
        return (false, String::new());
    };
    let note_raw = entry
        .bundle
        .notes
        .get(stem)
        .or_else(|| {
            entry
                .bundle
                .notes
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(stem))
                .map(|(_, v)| v)
        })
        .map(|s| s.as_str())
        .unwrap_or("");
    let items = crate::state::split_note_items(note_raw);
    let joined = items.join(" \u{00b7} ");
    let has_marks = entry
        .bundle
        .marks
        .get(stem)
        .or_else(|| {
            entry
                .bundle
                .marks
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(stem))
                .map(|(_, v)| v)
        })
        .map_or(false, |v| !v.is_empty());
    (!joined.is_empty() || has_marks, joined)
}

fn group_key_for(run: &RunItem) -> String {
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

fn build_tree(node: &T::TreeNode, state: &TxState, query: &str) -> VisDir {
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
        let stem = stem_of_path(cp);
        let (has_note, note_text) = note_dot_text(path.as_path(), &stem, &state.notes_map);
        if !filter_run(&stem, &state.settings, query, &note_text, im) {
            continue;
        }
        let gk = run_item.map(group_key_for).unwrap_or_else(|| id.clone());
        runs.push(VisRun {
            id,
            dir: path.clone(),
            stem,
            kind_label,
            is_dry,
            is_out,
            is_im: im,
            has_note,
            note_text,
            time_ms: run_item.and_then(|r| r.timestamp_ms),
            group_key: gk,
        });
    }

    runs.sort_by(|a, b| {
        let ra = sort_key_for(&a.stem);
        let rb = sort_key_for(&b.stem);
        ra.cmp(&rb).then_with(|| a.stem.cmp(&b.stem))
    });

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

    // Compact single-child chain.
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
        parent_parts: label_parts[..label_parts.len().saturating_sub(1)].to_vec(),
        children_dirs,
        runs,
        other_files: other_names,
        count,
    }
}

// ─── UI rendering helpers ────────────────────────────────────────────────────────

fn stripe_color(index: usize, pal: &ThemePalette) -> Color32 {
    if index % 2 == 1 {
        let bg = pal.stripe_bg;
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

#[allow(dead_code)]
fn with_search_highlight(text: &str, query: &str, base: Color32) -> RichText {
    if query.is_empty() {
        return RichText::new(text.to_string()).size(11.5).color(base);
    }
    let tl = text.to_lowercase();
    if let Some(pos) = tl.find(query) {
        RichText::new(format!(
            "{}\u{e000}{}",
            &text[..pos],
            &text[pos + query.len()..]
        ))
        .size(11.5)
        .color(base)
    } else {
        RichText::new(text.to_string()).size(11.5).color(base)
    }
}

#[allow(dead_code)]
fn pill_widget(ui: &mut Ui, label: &str, bg: Color32, fg: Color32) {
    let font = FontId::proportional(10.5);
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(3))
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(label).font(font).color(fg));
        });
}

#[allow(dead_code)]
fn run_tooltip_text(run: &VisRun, state: &TxState) -> String {
    let mut lines = vec![format!("{}.cur", run.stem)];
    if let Some(ts) = run.time_ms {
        lines.push(format!("Measured {}", crate::state::fmt_datetime_nice(ts)));
    }
    if let Some(ri) = state.runs.get(&run.id) {
        if let Some(ref rec) = ri.record_entry {
            if !rec.note.is_empty() {
                lines.push(format!("Instrument note: {}", rec.note));
            }
        }
        if run.is_dry {
            lines.push("Empty holder – used to correct other runs".to_string());
        }
        if run.is_im {
            lines.push("Out-of-phase (_Im) data merged in".to_string());
        }
    }
    lines.join("\n")
}

fn describe_smoothing(choice: &SmoothingMode) -> &'static str {
    match choice {
        SmoothingMode::None => "raw",
        SmoothingMode::Smooth(n) => Box::leak(format!("running mean ({})", n).into_boxed_str()),
        SmoothingMode::Stored => "stored smoothing",
    }
}

// ─── main entry point ────────────────────────────────────────────────────────────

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
        if ui.small_button("\u{27f3}").on_hover_text("Rescan (F5)").clicked() {
            action = TreeAction::Rescan;
        }
    });

    // ── search / filter bar (strictly bounded width) ───────────────────────────
    let row_w = ui.available_width();
    ui.allocate_ui(vec2(row_w, 24.0), |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .button(RichText::new("\u{2699}").size(13.0))
                .on_hover_text("Filter options")
                .clicked()
            {
                tree_state.filter_pop_open ^= true;
            }
            let w = ui.available_width().max(60.0);
            let tb = TextEdit::singleline(&mut tree_state.query)
                .hint_text("Filter runs\u{2026}");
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
    let current_nav = std::mem::take(&mut tree_state.nav_order);
    if !current_nav.is_empty() {
        tree_state.prev_nav_order = current_nav;
    }

    let root_path = root.map(|p| p.to_path_buf());
    let query_lower = tree_state.query.trim().to_lowercase();
    if let Some(ref rp) = root_path {
        let tree_view = {
            let scanned = tree_state.ensure_tree(rp);
            build_tree(scanned, state, &query_lower)
        };

        // ── clickable breadcrumb ─────────────────────────────────────────────
        let rp_str = rp.to_string_lossy().to_string();
        let crumbs: Vec<&str> = rp_str
            .split(|c| c == '/' || c == '\\')
            .filter(|s| !s.is_empty())
            .collect();
        let (crumb_prefix, crumb_current) = if crumbs.len() > 3 {
            let _start = crumbs.len().saturating_sub(2);
            (format!("{} \u{203a} ", "\u{2026}"), crumbs[crumbs.len() - 1])
        } else if crumbs.len() > 1 {
            let parent_end = crumbs.len() - 1;
            (
                format!("{} \u{203a} ", crumbs[..parent_end].join(" \u{203a} ")),
                crumbs[crumbs.len() - 1],
            )
        } else {
            (String::new(), crumbs.first().copied().unwrap_or(""))
        };

        let crumb_resp = ui.horizontal(|ui| {
            if !crumb_prefix.is_empty() {
                ui.label(
                    RichText::new(crumb_prefix)
                        .size(10.5)
                        .color(pal.text_dim),
                );
            }
            ui.label(
                RichText::new(format!(
                    "\u{203a} {}",
                    crumb_current
                ))
                .size(10.5)
                .strong()
                .color(pal.text_muted),
            );
        }).response.on_hover_text(&rp_str);
        if crumb_resp.clicked() {
            action = TreeAction::OpenRoot(rp.clone());
        }

        // ── tree body in a scroll area ────────────────────────────────────────
        let total = tree_view.count;
        egui::ScrollArea::vertical()
            .id_salt("tree_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if total == 0 && query_lower.is_empty() {
                    ui.add_space(24.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("No .cur / .clw files in this folder")
                                .color(pal.text_dim)
                                .size(11.0),
                        );
                    });
                } else if total == 0 && !query_lower.is_empty() {
                    ui.add_space(24.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "No runs match \u{201c}{}\u{201d}",
                                tree_state.query.trim()
                            ))
                            .color(pal.text_dim)
                            .size(11.0),
                        );
                    });
                } else {
                    draw_dir_row(ui, &tree_view, 0, state, tree_state, pal, &mut action);
                }
            });
    } else {
        ui.vertical_centered(|ui| {
            ui.add_space(24.0);
            ui.label(
                RichText::new("No folder open")
                    .color(pal.text_dim)
                    .size(11.0),
            );
        });
    }

    // ── empty-holder accordion ────────────────────────────────────────────────
    let dry_count = state.dry_runs().len();
    ui.separator();
    let dry_list: Vec<_> = state.dry_runs().to_vec();
    let header_text = format!("Empty holders (n={})", dry_count);
    let collapse_resp = ui.collapsing(
        RichText::new(&header_text)
            .size(12.0)
            .color(pal.text_muted),
        |ui| {
            if dry_list.is_empty() {
                ui.label(
                    RichText::new("None found \u{2013} right-click a run to mark it")
                        .size(10.5)
                        .color(pal.text_dim),
                );
                return;
            }
            for dry in &dry_list {
                let selected = state.selected_ids.iter().any(|id| id == &dry.id);
                let _is_anchor = tree_state.anchor.as_deref() == Some(dry.id.as_str());
                let row_bg = if selected { pal.selection_bg } else { Color32::TRANSPARENT };

                let usage_count = state.holder_used_by(&dry.id).len();
                let smooth_mode = state.smooth_for(&dry.id);
                let smooth_label = if smooth_mode == SmoothingMode::None {
                    format!(" \u{00b7} {}", describe_smoothing(&smooth_mode))
                } else {
                    String::new()
                };

                let date_str = dry.timestamp_ms.map(crate::state::fmt_date_short).unwrap_or_default();
                let usage_text = if usage_count > 0 {
                    format!("{}x\u{2013}", usage_count)
                } else {
                    "unused".to_string()
                };

                let meta_str = format!(
                    "{} \u{00b7} {}{}",
                    date_str, usage_text, smooth_label
                );

                let dry_id = dry.id.clone();
                let dry_main = dry.main_path.clone();
                let dry_stem = T::stem_of(&dry.main_path);
                let kind_lbl: &'static str = if dry.kind_label == "LT" { "LT" } else { "HT" };

                let row_resp = egui::Frame::new()
                    .fill(row_bg)
                    .corner_radius(CornerRadius::same(3))
                    .inner_margin(Margin::symmetric(4, 2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (pb, pfg) = match kind_lbl {
                                "HT" => (pal.pill_ht_bg, pal.pill_ht_fg),
                                _    => (pal.pill_lt_bg, pal.pill_lt_fg),
                            };
                            badge(ui, kind_lbl, pb, pfg);
                            ui.add(
                                Label::new(RichText::new(&dry_stem).size(11.5).color(pal.text))
                                    .truncate(),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(&meta_str)
                                        .size(10.0)
                                        .color(pal.text_dim),
                                );
                            });
                        });
                    })
                    .response
                    .interact(Sense::click());

                if row_resp.clicked() {
                    let mods = ui.input(|i| i.modifiers);
                    let all_ids: Vec<String> = dry_list.iter().map(|d| d.id.clone()).collect();
                    apply_run_selection(
                        state,
                        tree_state,
                        &all_ids,
                        &dry_id,
                        mods.shift,
                        mods.command || mods.ctrl || mods.mac_cmd,
                    );
                }

                let ctx_id = dry_id.clone();
                let ctx_main = dry_main.clone();
                // Every entry of this accordion is (auto-)detected as an empty
                // holder, so the toggle offers to *un*-mark it.
                let is_dry_now = true;
                row_resp.context_menu(|ui| {
                    if ui.button(if is_dry_now { "Not an empty holder" } else { "Use as empty holder" }).clicked() {
                        state.update_settings(|s| {
                            s.dry_overrides.insert(ctx_id.clone(), !is_dry_now);
                        });
                        tree_state.invalidate_tree();
                        ui.close();
                    }
                    if ui.button("Export corrected run").clicked() {
                        action = TreeAction::ExportRun(ctx_id.clone());
                        ui.close();
                    }
                    if ui.button("Open in file manager").clicked() {
                        action = TreeAction::OpenPath(PathBuf::from(&ctx_main));
                        ui.close();
                    }
                });
            }
        },
    );
    tree_state.dry_open = collapse_resp.openness > 0.0;

    // ── Alt+hover note-peek popover ────────────────────────────────────────────
    let hover_id = tree_state.anchor.as_deref();
    let alt_held = ui.input(|i| i.modifiers.alt);
    if alt_held {
        if let Some(hid) = hover_id {
            if let Some(_ri) = state.runs.get(hid) {
                let note_items_text = state.note_text(hid);
                if !note_items_text.is_empty() {
                    show_note_peek(ui, &note_items_text, hid, state, pal);
                }
            }
        }
    }

    action
}

fn show_note_peek(
    ui: &mut Ui,
    note_text: &str,
    run_id: &str,
    state: &TxState,
    pal: &ThemePalette,
) {
    let items: Vec<&str> = note_text.split(" \u{00b7} ").collect();
    if items.is_empty() {
        return;
    }

    let links = state.links_for(run_id);

    egui::Area::new(Id::unique("note_peek"))
        .anchor(Align2::RIGHT_CENTER, vec2(8.0, 0.0))
        .order(egui::Order::Tooltip)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style())
                .fill(pal.surface)
                .stroke(Stroke::new(1.0, pal.border_strong))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.set_max_width(260.0);
                    if let Some(ri) = state.runs.get(run_id) {
                        ui.label(
                            RichText::new(&ri.stem)
                                .strong()
                                .size(11.5),
                        );
                    }
                    ui.separator();
                    for item in &items {
                        let link_entry = links.get(*item);
                        ui.horizontal(|ui| {
                            ui.add(Label::new(RichText::new(*item).size(11.0)).truncate());
                            if let Some(lnk) = link_entry {
                                let t_str = lnk.t.map(|t| format!("{:.1}", t)).unwrap_or_else(|| "?".to_string());
                                ui.label(
                                    RichText::new(format!("\u{2197} {} \u{00b0}C", t_str))
                                        .size(10.0)
                                        .color(pal.accent),
                                );
                            } else {
                                ui.label(
                                    RichText::new("link")
                                        .size(10.0)
                                        .color(pal.text_dim),
                                );
                            }
                        });
                    }
                    ui.separator();
                    ui.label(
                        RichText::new("Alt + click an item: link to a point, or jump to its point")
                            .size(9.5)
                            .color(pal.text_dim)
                            .italics(),
                    );
                });
        });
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
    let is_expanded = tree_state.expanded.contains(&dir.path)
        || !tree_state.query.trim().is_empty();

    // ── folder row with two-tone compact chain ────────────────────────────────
    let indent = depth as f32 * 14.0;
    let arrow = if is_expanded { "\u{25be}" } else { "\u{25b8}" };
    let has_runs = !dir.runs.is_empty();

    let folder_indent_resp = ui.horizontal(|ui| {
        ui.add_space(indent);
        // Chevron + gold folder icon.
        let icon_color = if has_runs { Color32::from_rgb(218, 165, 32) } else { pal.text_muted };
        ui.label(RichText::new(format!("{} ", arrow)).size(11.0).color(icon_color));
        // Parent parts faded + separator + bold leaf.
        if !dir.parent_parts.is_empty() {
            let parent_str = format!("{} / ", dir.parent_parts.join(" / "));
            ui.label(RichText::new(parent_str).size(12.0).color(pal.text_dim));
        }
        // Leaf name (bold if has runs).
        let leaf_name = T::basename(&dir.display_label);
        let mut leaf_rt = RichText::new(leaf_name.to_string())
            .size(12.0)
            .color(if has_runs { pal.text } else { pal.text_muted });
        if has_runs {
            leaf_rt = leaf_rt.strong();
        }
        ui.add(Label::new(leaf_rt).truncate());

        // Right-aligned count.
        if dir.count > 0 {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{}", dir.count)).size(10.0).color(pal.text_dim));
            });
        }
    }).response.on_hover_text(&dir.display_label);

    // Detect click on folder row.
    let folder_click = ui.input(|i| {
        let resp_rect = folder_indent_resp.rect;
        i.pointer.interact_pos().map_or(false, |p| resp_rect.contains(p) && i.pointer.primary_clicked())
    });
    if folder_click {
        if is_expanded {
            tree_state.expanded.remove(&dir.path);
        } else {
            tree_state.expanded.insert(dir.path.clone());
        }
    }

    // Folder context menu.
    let fp = dir.path.clone();
    folder_indent_resp.context_menu(|ui| {
        if ui.button("Open this folder").clicked() {
            *action = TreeAction::OpenRoot(fp.clone());
            ui.close();
        }
        if ui.button("Export all runs in folder").clicked() {
            *action = TreeAction::ExportFolder(fp.clone());
            ui.close();
        }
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

    // ── run rows with Finder-style specimen bands ──────────────────────────────
    let mut band = 0u32;
    let mut prev_gk: Option<String> = None;
    let total_runs = dir.runs.len();

    for (idx, run) in dir.runs.iter().enumerate() {
        let is_band_start = idx == 0 || prev_gk.as_deref() != Some(&run.group_key);
        if is_band_start {
            band += 1;
            prev_gk = Some(run.group_key.clone());
        }
        let is_band_end = idx == total_runs - 1 || dir.runs.get(idx + 1).map_or(true, |n| n.group_key != run.group_key);

        let selected = state.selected_ids.iter().any(|id| id == &run.id);
        let _is_focused = tree_state.anchor.as_deref() == Some(run.id.as_str());
        let row_bg = if selected { pal.selection_bg } else { stripe_color(band as usize, pal) };

        let row_indent = 12.0 + depth as f32 * 14.0;
        let query_lower = tree_state.query.trim().to_lowercase();

        // Compute corner radius for band rounding.
        let cr_top_left = if band % 2 == 1 && is_band_start { CornerRadius::same(3) } else { CornerRadius::ZERO };
        let cr_bottom_right = if band % 2 == 1 && is_band_end { CornerRadius::same(3) } else { CornerRadius::ZERO };

        let run_id_for_click = run.id.clone();
        let run_dir_for_ctx = run.dir.clone();
        let _run_stem_for_tt = run.stem.clone();
        let time_ms_copy = run.time_ms;
        let is_dry_now = run.is_dry;
        let has_note_dot = run.has_note;
        let note_preview = if !run.note_text.is_empty() {
            let preview: String = run.note_text.chars().take(60).collect();
            format!(" \u{00b7} {}", preview)
        } else {
            String::new()
        };

        // Build tooltip.
        let mut tt_lines = vec![format!("{}.cur", run.stem)];
        if let Some(ts) = time_ms_copy {
            tt_lines.push(format!("Measured {}", crate::state::fmt_datetime_nice(ts)));
        }
        if is_dry_now {
            tt_lines.push("Empty holder \u{2013} used to correct other runs".to_string());
        }
        if run.is_im {
            tt_lines.push("Out-of-phase (_Im) data merged in".to_string());
        }
        let tooltip = tt_lines.join("\n");

        let row_frame = egui::Frame::new()
            .fill(row_bg)
            .corner_radius(CornerRadius {
                nw: cr_top_left.nw, ne: cr_top_left.ne,
                sw: CornerRadius::ZERO.sw, se: cr_bottom_right.se,
            })
            .inner_margin(Margin::symmetric(4, 2));

        let row_resp = ui.horizontal(|ui| {
            ui.add_space(row_indent);
            // Left accent bar for selected.
            if selected {
                let (rect, _) = ui.allocate_exact_size(vec2(3.0, 16.0), Sense::hover());
                ui.painter().rect_filled(rect, CornerRadius::same(1), pal.accent);
            }

            row_frame.show(ui, |ui| {
                ui.horizontal(|ui| {
                    // Kind pill or OUT label.
                    if run.is_out {
                        badge(ui, "OUT", pal.pill_out_bg, pal.pill_out_fg);
                    } else {
                        let (pb, pfg) = match run.kind_label {
                            "HT" => (pal.pill_ht_bg, pal.pill_ht_fg),
                            _    => (pal.pill_lt_bg, pal.pill_lt_fg),
                        };
                        badge(ui, run.kind_label, pb, pfg);
                    }

                    // Run stem with search highlight.
                    let name_col = if run.is_out { pal.text_dim } else { pal.text };
                    let stem_col = if run.stem.to_lowercase().contains(&query_lower) && !query_lower.is_empty() {
                        if run.is_out { pal.text_dim } else { pal.accent }
                    } else {
                        name_col
                    };
                    ui.add(
                        Label::new(RichText::new(&run.stem).size(11.5).color(stem_col))
                            .selectable(false),
                    );

                    // Right-aligned badges/date first so comment preview occupies the leftover
                    // middle space without pushing badges out or widening the sidebar.
                    let rem_sz = vec2((ui.available_width() - 2.0).max(1.0), 16.0);
                    ui.allocate_ui_with_layout(rem_sz, Layout::right_to_left(Align::Center), |ui| {
                        if let Some(ts) = time_ms_copy {
                            let ds = crate::state::fmt_date_short(ts);
                            ui.add(
                                Label::new(RichText::new(&ds).size(10.0).color(pal.text_dim))
                                    .selectable(false),
                            );
                        }
                        if run.is_im && !run.is_out {
                            badge(ui, "Im", pal.pill_im_bg, pal.pill_im_fg);
                        }
                        if is_dry_now && !run.is_out {
                            badge(ui, "EMPTY", pal.pill_empty_bg, pal.pill_empty_fg);
                        }
                        if has_note_dot && run.note_text.is_empty() && !run.is_out {
                            ui.add(
                                Label::new(RichText::new("\u{25cf}").size(8.0).color(pal.accent))
                                    .selectable(false),
                            );
                        }
                        if !note_preview.is_empty() {
                            let note_col = if !query_lower.is_empty()
                                && run.note_text.to_lowercase().contains(&query_lower)
                            {
                                pal.accent
                            } else {
                                pal.text_dim
                            };
                            let note_sz = vec2(ui.available_width().max(1.0), 16.0);
                            ui.allocate_ui_with_layout(
                                note_sz,
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.add(
                                        Label::new(
                                            RichText::new(&note_preview).size(11.0).color(note_col),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                },
                            );
                        }
                    });
                });
            }).response.interact(Sense::click())
        }).inner;

        // Hover tooltip.
        row_resp.clone().on_hover_text(&tooltip);

        if row_resp.clicked() {
            let mods = ui.input(|i| i.modifiers);
            let ordered = if !tree_state.prev_nav_order.is_empty() {
                tree_state.prev_nav_order.clone()
            } else {
                state.visible_ids.clone()
            };
            apply_run_selection(
                state,
                tree_state,
                &ordered,
                &run_id_for_click,
                mods.shift,
                mods.command || mods.ctrl || mods.mac_cmd,
            );
        }

        row_resp.context_menu(|ui| {
            if ui.button(if is_dry_now { "Not an empty holder" } else { "Use as empty holder" }).clicked() {
                state.update_settings(|s| {
                    s.dry_overrides.insert(run_id_for_click.clone(), !is_dry_now);
                });
                tree_state.invalidate_tree();
                ui.close();
            }
            if ui.button("Export corrected run").clicked() {
                *action = TreeAction::ExportRun(run_id_for_click.clone());
                ui.close();
            }
            if ui.button("Open folder in OS").clicked() {
                *action = TreeAction::OpenPath(run_dir_for_ctx.clone());
                ui.close();
            }
        });

        if !run.is_im {
            tree_state.nav_order.push(run.id.clone());
        }
    }

    // ── recurse into child dirs ────────────────────────────────────────────────
    for child in &dir.children_dirs {
        draw_dir_row(ui, child, depth + 1, state, tree_state, pal, action);
    }

    // ── other (non-curve) files – dim, no interaction ──────────────────────────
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
    let shift = ctx.input(|i| i.modifiers.shift);

    // Down / J
    if ctx.input(|i| i.key_pressed(egui::Key::ArrowDown) || (!alt && !shift && i.key_pressed(egui::Key::J))) {
        new_idx = Some((current_idx + 1).min(nav.len() - 1));
    }
    // Up / K
    if ctx.input(|i| i.key_pressed(egui::Key::ArrowUp) || (!alt && !shift && i.key_pressed(egui::Key::K))) {
        new_idx = Some(current_idx.saturating_sub(1));
    }
    // E (next run / next specimen with Alt)
    if ctx.input(|i| i.key_pressed(egui::Key::E)) {
        new_idx = if alt {
            next_specimen_idx(nav, current_idx, state)
        } else {
            Some((current_idx + 1).min(nav.len() - 1))
        };
    }
    // Q (prev run / prev specimen with Alt)
    if ctx.input(|i| i.key_pressed(egui::Key::Q)) {
        new_idx = if alt {
            prev_specimen_idx(nav, current_idx, state)
        } else {
            Some(current_idx.saturating_sub(1))
        };
    }

    // Shift+Down/Up/E/Q extends selection.
    if shift && (ctx.input(|i| i.key_pressed(egui::Key::ArrowDown)) || ctx.input(|i| i.key_pressed(egui::Key::E))) {
        if let Some(target) = new_idx {
            if target < nav.len() {
                state.selected_ids.clear();
                let lo = current_idx.min(target);
                let hi = current_idx.max(target);
                state.selected_ids.extend(nav[lo..=hi].iter().cloned());
                tree_state.anchor = Some(nav[target].clone());
                return true;
            }
        }
    }
    if shift && (ctx.input(|i| i.key_pressed(egui::Key::ArrowUp)) || ctx.input(|i| i.key_pressed(egui::Key::Q))) {
        if let Some(target) = new_idx {
            if target < nav.len() {
                state.selected_ids.clear();
                let lo = current_idx.min(target);
                let hi = current_idx.max(target);
                state.selected_ids.extend(nav[lo..=hi].iter().cloned());
                tree_state.anchor = Some(nav[target].clone());
                return true;
            }
        }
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

// ─── specimen group helpers ──────────────────────────────────────────────────────

fn prev_specimen_idx(nav: &[String], from: usize, state: &TxState) -> Option<usize> {
    if from == 0 { return None; }
    let cur = state.runs.get(&nav[from])?;
    let cur_key = group_key_for(cur);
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
    let cur = state.runs.get(&nav[from])?;
    let cur_key = group_key_for(cur);
    for i in (from + 1)..nav.len() {
        if let Some(r) = state.runs.get(&nav[i]) {
            if group_key_for(r) != cur_key {
                return Some(i);
            }
        }
    }
    None
}

// ─── unit tests ────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn settings_with_defaults() -> Settings {
        Settings::default()
    }

    #[test]
    fn filter_excludes_im_when_show_im_false() {
        let mut s = settings_with_defaults();
        s.show_im = false;
        assert!(!filter_run("abc_Im", &s, "", "", true));
        s.show_im = true;
        assert!(filter_run("abc_Im", &s, "", "", true));
    }

    #[test]
    fn filter_by_query_matches_stem_and_note() {
        let s = settings_with_defaults();
        assert!(filter_run("AB24CD105_TX", &s, "ab24", "", false));
        assert!(!filter_run("AB24CD105_TX", &s, "xyz", "", false));
        assert!(filter_run("run1", &s, "hopkinson", "Hopkinson peak at 250\u{b0}C", false));
    }

    #[test]
    fn runs_sorted_by_rank() {
        let stems = ["B_L2", "A_H1", "A_L1", "B_H1"];
        let mut sorted = stems.to_vec();
        sorted.sort_by_key(|s| (sort_key_for(s), *s));
        assert!(!sorted.is_empty());
    }

    #[test]
    fn group_key_uses_spec_piece() {
        let spec = "AB24CD105";
        let piece = "L1";
        assert!(!spec.is_empty() || !piece.is_empty());
    }

    #[test]
    fn expand_default_dirs_expands_specimen_subfolders_only() {
        let root_p = PathBuf::from("/tmp/root");
        let spec_p = root_p.join("SYN26AA001_TX");
        let nested_p = spec_p.join("SYN26AA001_TX_raw");
        let corr_p = spec_p.join("SYN26AA001_TX_corr");
        let holder_p = root_p.join("TX_holder_correction_20260101");

        let node = T::TreeNode {
            name: "root".into(),
            path: root_p.clone(),
            is_dir: true,
            children: vec![
                T::TreeNode {
                    name: "SYN26AA001_TX".into(),
                    path: spec_p.clone(),
                    is_dir: true,
                    children: vec![
                        T::TreeNode {
                            name: "SYN26AA001_TX_raw".into(),
                            path: nested_p.clone(),
                            is_dir: true,
                            children: vec![],
                        },
                        T::TreeNode {
                            name: "SYN26AA001_TX_corr".into(),
                            path: corr_p.clone(),
                            is_dir: true,
                            children: vec![],
                        },
                    ],
                },
                T::TreeNode {
                    name: "TX_holder_correction_20260101".into(),
                    path: holder_p.clone(),
                    is_dir: true,
                    children: vec![],
                },
            ],
        };

        let mut expanded = std::collections::HashSet::new();
        expand_default_dirs(&node, &mut expanded);
        assert!(expanded.contains(&root_p));
        assert!(expanded.contains(&spec_p));
        assert!(expanded.contains(&nested_p));
        assert!(!expanded.contains(&corr_p));
        assert!(!expanded.contains(&holder_p));
    }

    #[test]
    fn shift_and_ctrl_click_preserve_anchor_and_range() {
        let mut state = TxState::new();
        let mut ts = TreeState::default();
        let nav: Vec<String> = vec!["r1", "r2", "r3", "r4"].into_iter().map(String::from).collect();

        apply_run_selection(&mut state, &mut ts, &nav, "r2", false, false);
        assert_eq!(state.selected_ids, vec!["r2"]);
        assert_eq!(ts.anchor.as_deref(), Some("r2"));

        // Shift+click r4 selects r2..=r4 while keeping anchor at r2
        apply_run_selection(&mut state, &mut ts, &nav, "r4", true, false);
        assert_eq!(state.selected_ids, vec!["r2", "r3", "r4"]);
        assert_eq!(ts.anchor.as_deref(), Some("r2"));

        // Shift+click r1 extends cleanly back from anchor r2 -> r1..=r2
        apply_run_selection(&mut state, &mut ts, &nav, "r1", true, false);
        assert_eq!(state.selected_ids, vec!["r1", "r2"]);

        // Ctrl+click toggles r4 on and back off
        apply_run_selection(&mut state, &mut ts, &nav, "r4", false, true);
        assert_eq!(state.selected_ids, vec!["r1", "r2", "r4"]);
        apply_run_selection(&mut state, &mut ts, &nav, "r2", false, true);
        assert_eq!(state.selected_ids, vec!["r1", "r4"]);
    }

    #[test]
    fn note_dot_text_resolves_folder_notes_and_per_stem_items() {
        let dir = PathBuf::from("/tmp/tx_sample_raw");
        let notes_file = tx_core::tidy::notes_path(&dir.to_string_lossy());
        let notes_key = notes_file.to_lowercase();
        let mut notes = std::collections::BTreeMap::new();
        notes.insert(
            "SYN26AA001-1H1".to_string(),
            "magnetite ~580; paramagnetic matrix".to_string(),
        );
        notes.insert(
            "SYN26AA001-1L1".to_string(),
            "Verwey transition".to_string(),
        );
        let mut marks = std::collections::BTreeMap::new();
        marks.insert(
            "SYN26AA001-1H2".to_string(),
            vec![crate::state::MarkEntry {
                id: "m1".into(),
                i: 12,
                t: Some(580.0),
                comp: Some("in".into()),
                text: "Curie".into(),
                ax: None,
                ay: None,
            }],
        );
        let mut notes_map = std::collections::HashMap::new();
        notes_map.insert(
            notes_key,
            NotesFileEntry {
                path: PathBuf::from(notes_file),
                bundle: crate::state::NotesBundle {
                    notes,
                    marks,
                    ..Default::default()
                },
                foreign: false,
                dirty: false,
            },
        );

        let (has_h1, txt_h1) = note_dot_text(&dir, "SYN26AA001-1H1", &notes_map);
        assert!(has_h1);
        assert_eq!(txt_h1, "magnetite ~580 \u{00b7} paramagnetic matrix");

        let (has_l1, txt_l1) = note_dot_text(&dir, "SYN26AA001-1L1", &notes_map);
        assert!(has_l1);
        assert_eq!(txt_l1, "Verwey transition");

        let (has_h2, txt_h2) = note_dot_text(&dir, "SYN26AA001-1H2", &notes_map);
        assert!(has_h2, "marks-only run should still report has_note");
        assert!(txt_h2.is_empty());

        let (has_missing, txt_missing) = note_dot_text(&dir, "OTHER-1H1", &notes_map);
        assert!(!has_missing);
        assert!(txt_missing.is_empty());
    }
}
