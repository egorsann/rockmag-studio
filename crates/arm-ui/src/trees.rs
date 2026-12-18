//! The two left trees of every data page (the AMS Studio pairing): tree 1 is the collection - the folder and its
//! expandable subfolder/JR6/RS3 tree (like TX Studio) with AMS-style navigation; tree 2 is the sub-specimens (cubes)
//! of the selected file, ordered and filtered like AMS's sub-specimen list, with single click selecting and
//! ctrl/shift clicking adding to the selection.

use crate::app::App;
use egui::{Align, Layout, Pos2, RichText, Vec2};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct DirNode {
    pub path: PathBuf,
    pub name: String,
    pub dirs: Vec<DirNode>,
    pub files: Vec<(PathBuf, usize)>,
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.display().to_string())
}

fn is_skipped_dir(name: &str) -> bool {
    name.starts_with('.') || name == "target" || name == "node_modules"
}

fn scan_dir_rec(
    dir: &Path,
    depth: usize,
    expanded: &mut HashSet<PathBuf>,
    auto_expand: bool,
    count_fn: &dyn Fn(&Path) -> usize,
) -> DirNode {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    if depth <= 8 {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                let nm = file_name(&p);
                if nm.starts_with('.') {
                    continue;
                }
                if p.is_dir() {
                    if is_skipped_dir(&nm) {
                        continue;
                    }
                    let child = scan_dir_rec(&p, depth + 1, expanded, auto_expand, count_fn);
                    if !child.dirs.is_empty() || !child.files.is_empty() {
                        dirs.push(child);
                    }
                } else if crate::app::is_listed(&p) {
                    files.push((p.clone(), count_fn(&p)));
                }
            }
        }
    }
    dirs.sort_by_key(|d| d.name.to_lowercase());
    files.sort_by_key(|(p, _)| file_name(p).to_lowercase());
    if auto_expand && (!dirs.is_empty() || !files.is_empty() || depth == 0) {
        expanded.insert(dir.to_path_buf());
    }
    DirNode {
        path: dir.to_path_buf(),
        name: file_name(dir),
        dirs,
        files,
    }
}

/// Recursively scans `root` up to depth 8 for `.jr6`, `.jra`, and `.rs3` files, auto-expanding folders with data.
pub fn scan_dir_tree(
    root: &Path,
    expanded: &mut HashSet<PathBuf>,
    auto_expand: bool,
    count_fn: &dyn Fn(&Path) -> usize,
) -> DirNode {
    scan_dir_rec(root, 0, expanded, auto_expand, count_fn)
}

pub fn collect_all_files(node: &DirNode, out: &mut Vec<PathBuf>) {
    for (f, _) in &node.files {
        out.push(f.clone());
    }
    for d in &node.dirs {
        collect_all_files(d, out);
    }
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn draw_row_left(
    ui: &mut egui::Ui,
    indent: f32,
    selected: bool,
    label: RichText,
    tooltip: Option<&str>,
) -> egui::Response {
    let w = ui.available_width().max(40.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 22.0), egui::Sense::click());
    let bg = if selected {
        ui.visuals().selection.bg_fill
    } else if resp.hovered() {
        ui.visuals().widgets.hovered.weak_bg_fill
    } else {
        egui::Color32::TRANSPARENT
    };
    if bg != egui::Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, 3.0, bg);
    }
    let inner = rect.shrink2(Vec2::new(4.0, 2.0));
    if inner.width() > indent + 8.0 {
        let row_rect = egui::Rect::from_min_max(Pos2::new(inner.min.x + indent, inner.min.y), inner.max);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        child.add(egui::Label::new(label).truncate().selectable(false));
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if let Some(tip) = tooltip {
        resp.on_hover_text(tip)
    } else {
        resp
    }
}

fn draw_dir_node(
    node: &DirNode,
    depth: usize,
    active_file: Option<&PathBuf>,
    expanded: &mut HashSet<PathBuf>,
    ui: &mut egui::Ui,
    pick_file: &mut Option<PathBuf>,
    enter_dir: &mut Option<PathBuf>,
) {
    let indent = depth as f32 * 14.0;
    for d in &node.dirs {
        let is_open = expanded.contains(&d.path);
        let arrow = if is_open { "▾" } else { "▸" };
        let lbl = RichText::new(format!("{arrow} \u{1f4c1} {}", d.name)).weak();
        let resp = draw_row_left(ui, indent, false, lbl, Some(&d.path.display().to_string()));
        if resp.double_clicked() {
            *enter_dir = Some(d.path.clone());
        } else if resp.clicked() {
            if is_open {
                expanded.remove(&d.path);
            } else {
                expanded.insert(d.path.clone());
            }
        }
        if is_open {
            draw_dir_node(d, depth + 1, active_file, expanded, ui, pick_file, enter_dir);
        }
    }
    for (f, count) in &node.files {
        let sel = active_file.map_or(false, |af| af == f);
        let t = RichText::new(format!("\u{1f9f2} {}  (n={})", file_name(f), count)).monospace();
        let t = if sel { t.color(ui.visuals().strong_text_color()) } else { t };
        let resp = draw_row_left(ui, indent, sel, t, Some(&f.display().to_string()));
        if resp.clicked() {
            *pick_file = Some(f.clone());
        }
    }
}

/// Tree 1: AMS-style left filetree bar with Back/Up/Home navigation and TX-style expandable JR6/.rs3 tree.
pub fn collection_tree(app: &mut App, ui: &mut egui::Ui) {
    let parent = app.br_dir.as_ref().and_then(|d| d.parent().map(|p| p.to_path_buf()));
    let mut go_dir: Option<PathBuf> = None;
    let mut go_back = false;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        if ui
            .add_enabled(!app.br_history.is_empty(), egui::Button::new("←").small())
            .on_hover_text("Back to previous folder")
            .clicked()
        {
            go_back = true;
        }
        if ui
            .add_enabled(parent.is_some(), egui::Button::new("↑").small())
            .on_hover_text("Parent folder")
            .clicked()
        {
            go_dir = parent.clone();
        }
        if ui.small_button("⌂").on_hover_text("Home folder").clicked() {
            go_dir = Some(home_dir());
        }
        if ui.small_button("↻").on_hover_text("Refresh folder").clicked() {
            app.refresh_file_list();
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.small_button("«").on_hover_text("Hide file browser").clicked() {
                app.prefs.browser_open = false;
            }
        });
    });

    ui.strong("Files");
    // The two open buttons duplicate File > Open ... / Open Folder ... in the menu bar at the top, so they only
    // stay in the tree while no file is selected or open - there they fill the empty space of the sidebar
    // (user decision 2026-12-17). With a file open the menu carries them.
    // (browsing a folder that holds AIRM runs loads the Anisotropy page by itself without any file being
    // selected, so the page is keyed on the mode and the selection, not on loaded tensors)
    if app.mode == crate::app::Mode::Browser && app.br_cur.is_none() && app.pv_files.is_empty() {
        ui.horizontal(|ui| {
            if ui
                .button("Open Folder...")
                .on_hover_text("Open a folder and list all .jr6 / .jra / .rs3 files inside")
                .clicked()
            {
                let mut d = crate::fdialog::FileDialog::new().set_title("Open folder of specimen / JR6 files");
                if let Some(x) = app.br_dir.clone() {
                    d = d.set_directory(x);
                }
                if let Some(dir) = d.pick_folder() {
                    go_dir = Some(dir);
                }
            }
            if ui
                .button("Open File...")
                .on_hover_text("Open JR6, JRA, RS3, GED, or PMD file(s)")
                .clicked()
            {
                app.menu_open();
            }
        });
    }

    if let Some(d) = app.br_dir.clone() {
        ui.add(egui::Label::new(RichText::new(d.display().to_string()).weak().small().monospace()).truncate())
            .on_hover_text(d.display().to_string());
    } else {
        ui.label(RichText::new("No folder open").weak().small());
    }
    ui.separator();

    let tree_opt = app.br_tree.clone();
    let active_file = app.br_active_file.clone().or_else(|| app.br_cur.and_then(|i| app.br_files.get(i).cloned()));
    let mut expanded = std::mem::take(&mut app.br_expanded);
    let mut pick_file: Option<PathBuf> = None;
    let mut enter_dir: Option<PathBuf> = None;

    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        if let Some(ref tree) = tree_opt {
            if tree.dirs.is_empty() && tree.files.is_empty() {
                ui.label(RichText::new("No folders or .jr6 / .rs3 files here").weak().small());
            } else {
                draw_dir_node(tree, 0, active_file.as_ref(), &mut expanded, ui, &mut pick_file, &mut enter_dir);
            }
        } else {
            ui.label(RichText::new("Open a folder or file to browse").weak().small());
        }
    });
    app.br_expanded = expanded;

    if go_back {
        app.browser_back();
    } else if let Some(d) = go_dir.or(enter_dir) {
        app.set_browser_dir(d);
    } else if let Some(f) = pick_file {
        app.select_file_path(f);
    }
}

/// Tree 2: the cubes of the selected file, with AMS's sort icons, a filter box and a hide-unselected toggle.
pub fn sub_specimen_tree(app: &mut App, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        let title = app.br_cur.and_then(|i| app.br_files.get(i)).map(|p| file_name(p)).unwrap_or_else(|| "Sub-specimens".into());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.small_button("«").on_hover_text("Hide the sub-specimen tree").clicked() {
                app.prefs.tree2_open = false;
            }
            ui.add_sized(
                [ui.available_width().max(20.0), 18.0],
                egui::Label::new(RichText::new(title).strong().small()).truncate(),
            );
        });
    });
    ui.horizontal(|ui| {
        let sort = if app.cube_rev { "Z-A" } else { "A-Z" };
        if ui.small_button(sort).on_hover_text("Sort the cubes alphabetically / in reverse").clicked() {
            app.cube_rev = !app.cube_rev;
        }
        let clear_w = if app.cube_filter.is_empty() { 0.0 } else { 24.0 };
        let w = (ui.available_width() - clear_w).max(40.0);
        let mut f = app.cube_filter.clone();
        if ui.add(egui::TextEdit::singleline(&mut f).hint_text("filter").desired_width(w)).changed() {
            app.cube_filter = f;
        }
        if !app.cube_filter.is_empty() && ui.small_button("×").on_hover_text("Clear filter").clicked() {
            app.cube_filter.clear();
        }
    });
    if app.br_tree.is_some() {
        let mut all = app.all_cubes.is_some();
        if ui.checkbox(&mut all, "All specimens").on_hover_text("Browse subspecimens across this folder and its subfolders").changed() {
            if all {
                app.index_folder_cubes();
            } else {
                app.all_cubes = None;
            }
        }
    }
    if let Some(cubes) = &app.all_cubes {
        let mut pick = None;
        let mut rows: Vec<_> = cubes.iter().filter(|(p, name)| {
            crate::collection::matches(name, &app.cube_filter)
                || crate::collection::matches(&file_name(p), &app.cube_filter)
        }).collect();
        rows.sort_by_cached_key(|(p, name)| (name.to_lowercase(), p.clone()));
        if app.cube_rev {
            rows.reverse();
        }
        ui.separator();
        egui::ScrollArea::vertical().id_salt("folder_cubes").show(ui, |ui| {
            for (path, name) in rows {
                let current = app.br_active_file.as_ref() == Some(path)
                    && app.pv_specs.get(app.pv_cur).is_some_and(|s| s.header.name == *name);
                let label = format!("{}   ·   {}", name, file_name(path));
                if ui.add(egui::Button::selectable(current, label).truncate()).on_hover_text(path.display().to_string()).clicked() {
                    pick = Some((path.clone(), name.clone()));
                }
            }
        });
        if let Some((path, name)) = pick {
            if app.edit_dirty {
                app.warn("Save your edits before switching specimens.");
            } else {
                if app.br_active_file.as_ref() != Some(&path) || app.pv_files.len() != 1 {
                    app.sel_cubes.clear();
                    app.select_file_path(path);
                }
                if let Some(k) = app.pv_specs.iter().position(|sp| sp.header.name == name) {
                    app.set_cur_cube(k);
                }
            }
        }
        return;
    }
    ui.checkbox(&mut app.cube_sel_only, "Selected only").on_hover_text("Hide the cubes that are not in the selection (ctrl-click adds one)");
    ui.separator();
    let rows = app.cube_rows();
    const ROW_H: f32 = 20.0;
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let mut started: Option<usize> = None;
    let mut clicked: Option<usize> = None;
    let mut dbl: Option<usize> = None;
    let mut hot: Option<usize> = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show_rows(ui, ROW_H, rows.len(), |ui, range| {
            for pos in range {
                let k = rows[pos];
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), egui::Sense::click_and_drag());
                let cur = app.pv_cur == k;
                let selected = app.sel_cubes.contains(&k);
                let sel_fill = ui.visuals().selection.bg_fill;
                let bg = if selected {
                    sel_fill
                } else if cur {
                    sel_fill.gamma_multiply(0.55)
                } else if resp.hovered() {
                    ui.visuals().widgets.hovered.weak_bg_fill
                } else {
                    egui::Color32::TRANSPARENT
                };
                if bg != egui::Color32::TRANSPARENT {
                    ui.painter().rect_filled(rect, 2.0, bg);
                }
                if selected {
                    let bar = egui::Rect::from_min_max(rect.min + Vec2::new(1.0, 2.0), Pos2::new(rect.min.x + 4.0, rect.max.y - 2.0));
                    ui.painter().rect_filled(bar, 1.0, ui.visuals().selection.stroke.color);
                }
                let name = app.pv_specs.get(k).map(|sp| sp.header.name.clone()).unwrap_or_default();
                let col = if selected || cur {
                    ui.visuals().strong_text_color()
                } else {
                    ui.visuals().text_color()
                };
                ui.painter().text(
                    Pos2::new(rect.min.x + 8.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    &name,
                    egui::FontId::monospace(12.0),
                    col,
                );
                let tip = if k == app.cur_cube() {
                    "Shown in the cards; click again clears selection, ctrl-click toggles, shift-click extends from the last anchor"
                } else {
                    "Click to show it in the cards and select only it; ctrl-click adds or removes; drag rubber-bands over rows"
                };
                let resp = resp.on_hover_text(tip);
                if resp.drag_started() {
                    started = Some(pos);
                } else if resp.clicked() {
                    clicked = Some(k);
                }
                if resp.double_clicked() {
                    dbl = Some(k);
                }
                if pointer.map_or(false, |pt| rect.contains(pt)) {
                    hot = Some(pos);
                }
            }
        });
    let mods = ui.input(|i| i.modifiers);
    let down = ui.input(|i| i.pointer.primary_down());
    if !down {
        app.cube_drag = None;
    }
    if let Some(pos) = started {
        let additive = mods.ctrl || mods.command;
        let base: Vec<usize> = if additive { app.sel_cubes.clone() } else { vec![] };
        app.cube_drag = Some((pos, additive, base));
    }
    if down && app.cube_drag.is_some() {
        if let (Some(d), Some(cur)) = (&app.cube_drag, hot) {
            let (lo, hi) = (d.0.min(cur), d.0.max(cur));
            let mut sel = d.2.clone();
            for k in &rows[lo..=hi] {
                if !sel.contains(k) {
                    sel.push(*k);
                }
            }
            app.sel_cubes = sel;
        }
    } else if let Some(k) = clicked {
        if mods.shift {
            if let Some(a) = app.cube_anchor {
                if let (Some(pa), Some(pi)) = (rows.iter().position(|&o| o == a), rows.iter().position(|&o| o == k)) {
                    for &j in &rows[pa.min(pi)..=pa.max(pi)] {
                        if !app.sel_cubes.contains(&j) {
                            app.sel_cubes.push(j);
                        }
                    }
                }
            }
            app.cube_anchor = Some(k);
        } else if mods.ctrl || mods.command {
            match app.sel_cubes.iter().position(|&x| x == k) {
                Some(x) => {
                    app.sel_cubes.remove(x);
                }
                None => app.sel_cubes.push(k),
            }
            app.cube_anchor = Some(k);
        } else {
            let was = app.sel_cubes.len() == 1 && app.sel_cubes[0] == k;
            app.sel_cubes.clear();
            if !was {
                app.sel_cubes.push(k);
            }
            app.set_cur_cube(k);
            app.cube_anchor = Some(k);
        }
    }
    if let Some(k) = dbl {
        app.set_cur_cube(k);
        app.mode = crate::app::Mode::Preview;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn make_tree(base: &Path) {
        for d in [".hidden", "target", "node_modules", "empty_dir", "Beta", "alpha"] {
            fs::create_dir_all(base.join(d)).unwrap();
        }
        fs::write(base.join(".hidden").join("a.jr6"), "data").unwrap();
        fs::write(base.join("target").join("b.jr6"), "data").unwrap();
        fs::write(base.join("node_modules").join("c.jr6"), "data").unwrap();
        fs::write(base.join("Beta").join("z.jr6"), "data").unwrap();
        fs::write(base.join("alpha").join("a.rs3"), "data").unwrap();
        fs::write(base.join("readme.txt"), "text").unwrap();
        fs::write(base.join("top.jra"), "data").unwrap();
    }

    #[test]
    fn scan_dir_tree_filters_sorts_and_skips_ignored_dirs() {
        let base = std::env::temp_dir().join(format!("arm_trees_test_{}_filters", std::process::id()));
        make_tree(&base);

        let count_fn = |p: &Path| fs::metadata(p).map(|m| m.len() as usize).unwrap_or(0);
        let mut expanded = HashSet::new();
        let root = scan_dir_tree(&base, &mut expanded, false, &count_fn);

        let dir_names: Vec<&str> = root.dirs.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(dir_names, vec!["alpha", "Beta"]);
        assert!(expanded.is_empty(), "auto_expand=false must keep expanded empty");

        let root_file_names: Vec<String> = root
            .files
            .iter()
            .map(|(p, _)| file_name(p))
            .collect();
        assert_eq!(root_file_names, vec!["top.jra"]);
        assert_eq!(root.files[0].1, 4);

        let mut all = Vec::new();
        collect_all_files(&root, &mut all);
        let collected: Vec<String> = all.iter().map(|p| file_name(p)).collect();
        assert_eq!(collected, vec!["top.jra", "a.rs3", "z.jr6"]);
    }

    #[test]
    fn scan_dir_tree_respects_auto_expand_flag() {
        let base = std::env::temp_dir().join(format!("arm_trees_test_{}_expand", std::process::id()));
        make_tree(&base);

        let mut expanded = HashSet::new();
        let _ = scan_dir_tree(&base, &mut expanded, true, &|_| 1);
        assert!(expanded.contains(&base));
        assert!(expanded.contains(&base.join("alpha")));
        assert!(expanded.contains(&base.join("Beta")));
        assert!(!expanded.contains(&base.join("empty_dir")));
    }
}
