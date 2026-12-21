use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use egui::{Align, Layout, RichText, Vec2};

use crate::app::ArmCurveApp;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeNode {
    pub path: PathBuf,
    pub name: String,
    pub dirs: Vec<TreeNode>,
    pub files: Vec<PathBuf>,
}

/// File extensions listed in the ARM Curve left filetree bar (.jr6 only; companion .txt is loaded automatically).
pub fn is_curve_file(p: &Path) -> bool {
    p.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("jr6"))
}

pub fn is_openable_file(p: &Path) -> bool {
    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    ext == "jr6" || ext == "txt"
}

fn is_skipped_dir(name: &str) -> bool {
    name.starts_with('.') || name == "target" || name == "node_modules"
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| p.display().to_string())
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn scan_rec(
    dir: &Path,
    depth: usize,
    expanded: &mut HashSet<PathBuf>,
    auto_expand: bool,
) -> TreeNode {
    let mut dirs = Vec::new();
    let mut files = Vec::new();

    if depth <= 8 {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let nm = file_name(&path);
                if nm.starts_with('.') {
                    continue;
                }
                if path.is_dir() {
                    if is_skipped_dir(&nm) {
                        continue;
                    }
                    let child = scan_rec(&path, depth + 1, expanded, auto_expand);
                    if !child.dirs.is_empty() || !child.files.is_empty() {
                        dirs.push(child);
                    }
                } else if is_curve_file(&path) {
                    files.push(path);
                }
            }
        }
    }

    dirs.sort_by_key(|d| d.name.to_lowercase());
    files.sort_by(|a, b| {
        let pri = |p: &Path| match p.extension().and_then(|s| s.to_str()).map(|s| s.to_lowercase()).as_deref() {
            Some("jr6") => 0u8,
            Some("txt") => 1u8,
            _ => 2u8,
        };
        pri(a).cmp(&pri(b)).then_with(|| file_name(a).to_lowercase().cmp(&file_name(b).to_lowercase()))
    });

    if auto_expand && (!dirs.is_empty() || !files.is_empty() || depth == 0) {
        expanded.insert(dir.to_path_buf());
    }

    TreeNode {
        path: dir.to_path_buf(),
        name: file_name(dir),
        dirs,
        files,
    }
}

/// Recursively scan `root` up to depth 8 for `.jr6` and `.txt` files, auto-expanding folders with data.
pub fn scan_tree(root: &Path, expanded: &mut HashSet<PathBuf>, auto_expand: bool) -> TreeNode {
    scan_rec(root, 0, expanded, auto_expand)
}

/// Prefer `.jr6` first anywhere in the tree, falling back to `.txt`.
pub fn collect_first_jr6(node: &TreeNode) -> Option<PathBuf> {
    if let Some(j) = node.files.iter().find(|p| {
        p.extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("jr6"))
    }) {
        return Some(j.clone());
    }
    for d in &node.dirs {
        if let Some(j) = collect_first_jr6(d) {
            return Some(j);
        }
    }
    node.files.first().cloned()
}

fn draw_row_left(
    ui: &mut egui::Ui,
    indent: f32,
    selected: bool,
    label: RichText,
    tooltip: &str,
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
    if selected {
        let bar = egui::Rect::from_min_max(rect.min, egui::pos2(rect.min.x + 3.0, rect.max.y));
        ui.painter().rect_filled(bar, 1.5, ui.visuals().selection.stroke.color);
    }
    let inner = rect.shrink2(Vec2::new(4.0, 2.0));
    if inner.width() > indent + 8.0 {
        let row_rect = egui::Rect::from_min_max(
            egui::pos2(inner.min.x + indent, inner.min.y),
            inner.max,
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        child.add(egui::Label::new(label).truncate().selectable(false));
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

fn draw_node(
    node: &TreeNode,
    depth: usize,
    active_file: Option<&PathBuf>,
    expanded: &mut HashSet<PathBuf>,
    ui: &mut egui::Ui,
    open_file: &mut Option<PathBuf>,
    enter_dir: &mut Option<PathBuf>,
) {
    let indent = depth as f32 * 14.0;
    for d in &node.dirs {
        let is_open = expanded.contains(&d.path);
        let arrow = if is_open { "▾" } else { "▸" };
        let lbl = RichText::new(format!("{arrow} \u{1f4c1} {}", d.name)).weak();
        let tip = d.path.display().to_string();
        let resp = draw_row_left(ui, indent, false, lbl, &tip);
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
            draw_node(d, depth + 1, active_file, expanded, ui, open_file, enter_dir);
        }
    }
    for f in &node.files {
        let sel = active_file.map_or(false, |af| af == f);
        let lbl = RichText::new(format!("\u{1f9f2} {}", file_name(f))).monospace();
        let lbl = if sel { lbl.strong() } else { lbl };
        let tip = f.display().to_string();
        if draw_row_left(ui, indent, sel, lbl, &tip).clicked() {
            *open_file = Some(f.clone());
        }
    }
}

/// Render the leftmost filetree bar (AMS-style navigation + TX-style expandable JR6 tree).
pub fn draw_file_tree(app: &mut ArmCurveApp, ui: &mut egui::Ui) {
    if !app.prefs.file_tree_open {
        let mut open = app.prefs.file_tree_open;
        crate::app::collapsed_strip(
            ui,
            "curve_file_tree_strip",
            "Show file browser",
            "F\ni\nl\ne\ns",
            &mut open,
        );
        if open != app.prefs.file_tree_open {
            app.prefs.file_tree_open = open;
            app.prefs.save();
        }
        return;
    }

    let r = egui::Panel::left("curve_file_tree")
        .resizable(true)
        .default_size(app.prefs.file_tree_w.clamp(160.0, 400.0))
        .min_size(160.0)
        .max_size(400.0)
        .show(ui, |ui| {
            let parent = app.last_dir.parent().map(|p| p.to_path_buf());
            let mut go_dir: Option<PathBuf> = None;
            let mut go_back = false;

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                if ui
                    .add_enabled(!app.dir_history.is_empty(), egui::Button::new("←").small())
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
                    let cur = app.last_dir.clone();
                    app.sync_tree_dir(cur, false);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("«").on_hover_text("Hide file browser").clicked() {
                        app.prefs.file_tree_open = false;
                        app.prefs.save();
                    }
                });
            });

            ui.strong("Files");
            // The open buttons duplicate File > Open ... at the top (and Ctrl+O / drag-and-drop), so they only
            // stay in the tree while no file is loaded - there they fill the empty space of the sidebar
            // (user decision 2026-12-17).
            if app.dataset.is_none() {
                ui.horizontal(|ui| {
                    if ui
                        .button("Open Folder...")
                        .on_hover_text("Open a folder and list all .jr6 / .txt files inside")
                        .clicked()
                    {
                        app.choose_and_open_folder();
                    }
                    if ui
                        .button("Open File...")
                        .on_hover_text("Open a .jr6 or .txt file")
                        .clicked()
                    {
                        app.choose_and_open_file();
                    }
                });
            }

            ui.add(
                egui::Label::new(
                    RichText::new(app.last_dir.display().to_string())
                        .weak()
                        .small()
                        .monospace(),
                )
                .truncate(),
            )
            .on_hover_text(app.last_dir.display().to_string());
            ui.separator();

            let active_file = app.dataset.as_ref().map(|d| d.source_path.clone());
            let tree_opt = app.file_tree.clone();
            let mut expanded = std::mem::take(&mut app.file_expanded);
            let mut picked_file: Option<PathBuf> = None;
            let mut enter_dir: Option<PathBuf> = None;

            egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                if let Some(ref tree) = tree_opt {
                    if tree.dirs.is_empty() && tree.files.is_empty() {
                        ui.label(RichText::new("No folders or .jr6 files here").weak().small());
                    } else {
                        draw_node(
                            tree,
                            0,
                            active_file.as_ref(),
                            &mut expanded,
                            ui,
                            &mut picked_file,
                            &mut enter_dir,
                        );
                    }
                } else {
                    ui.label(RichText::new("Open a folder or file to browse").weak().small());
                }
            });
            app.file_expanded = expanded;

            if go_back {
                app.tree_back();
            } else if let Some(d) = go_dir.or(enter_dir) {
                app.open_folder(d);
            } else if let Some(f) = picked_file {
                app.open_file(&f);
            }
        });
    let w = r.response.rect.width().round();
    if (w - app.prefs.file_tree_w).abs() > 1.0 {
        app.prefs.file_tree_w = w;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static DIR_SEQ: AtomicUsize = AtomicUsize::new(0);

    fn temp_root(tag: &str) -> PathBuf {
        let id = DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("arm_curve_tree_{tag}_{}_{id}", std::process::id()));
        let _ = fs::create_dir_all(&root);
        root
    }

    #[test]
    fn scan_tree_finds_nested_jr6_and_auto_expands() {
        let root = temp_root("nested");
        let sub = root.join("sample_a");
        fs::create_dir_all(&sub).unwrap();
        let jr6 = sub.join("run1.jr6");
        fs::write(&jr6, "stub").unwrap();
        let hidden = root.join(".hidden");
        fs::create_dir_all(&hidden).unwrap();
        fs::write(hidden.join("skip.jr6"), "stub").unwrap();
        fs::create_dir_all(root.join("empty")).unwrap();

        let mut expanded = HashSet::new();
        let tree = scan_tree(&root, &mut expanded, true);
        assert_eq!(tree.dirs.len(), 1);
        assert_eq!(tree.dirs[0].name, "sample_a");
        assert_eq!(tree.dirs[0].files, vec![jr6.clone()]);
        assert!(expanded.contains(&root));
        assert!(expanded.contains(&sub));
        assert_eq!(collect_first_jr6(&tree), Some(jr6));
    }

    #[test]
    fn scan_tree_skips_txt_and_lists_only_jr6() {
        let root = temp_root("only_jr6");
        let f_txt = root.join("alpha.txt");
        let f_jr6_b = root.join("beta.jr6");
        let f_jr6_a = root.join("alpha.jr6");
        fs::write(&f_txt, "txt").unwrap();
        fs::write(&f_jr6_b, "jr6").unwrap();
        fs::write(&f_jr6_a, "jr6").unwrap();

        let mut expanded = HashSet::new();
        let tree = scan_tree(&root, &mut expanded, true);
        assert_eq!(tree.files, vec![f_jr6_a, f_jr6_b]);
    }
}
