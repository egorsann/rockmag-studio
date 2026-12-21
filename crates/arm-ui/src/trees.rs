//! The two left trees of every data page (the AMS Studio pairing): tree 1 is the collection - the folder and its
//! expandable subfolder/JR6/RS3 tree (like TX Studio) with AMS-style navigation; tree 2 is the sub-specimens (cubes)
//! of the selected file, ordered and filtered like AMS's sub-specimen list, with single click selecting and
//! ctrl/shift clicking adding to the selection.

use crate::app::App;
use egui::{Align, Layout, Pos2, RichText, Vec2};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct DirNode {
    pub path: PathBuf,
    pub name: String,
    pub dirs: Vec<DirNode>,
    pub files: Vec<(PathBuf, usize)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecimenFile {
    pub path: PathBuf,
    pub cubes: usize,
    pub tag: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecimenGroup {
    pub id: String,
    pub files: Vec<SpecimenFile>,
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.display().to_string())
}

fn is_skipped_dir(name: &str) -> bool {
    name.starts_with('.') || name == "target" || name == "node_modules" || name == "__pycache__"
}

fn is_project_code(tok: &str) -> bool {
    let bytes = tok.as_bytes();
    bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[bytes.len() - 1].is_ascii_digit()
        && bytes.iter().all(|b| b.is_ascii_alphanumeric())
}

fn code_prefix(code: &str) -> &str {
    code.trim_end_matches(|c: char| c.is_ascii_digit())
}

fn parse_code_token(tok: &str, known_prefix: Option<&str>) -> Vec<String> {
    let upper = tok.trim().to_ascii_uppercase();
    if upper.is_empty() {
        return Vec::new();
    }
    let parts: Vec<&str> = upper.split('+').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Vec::new();
    }
    if is_project_code(parts[0]) {
        let prefix = code_prefix(parts[0]);
        let mut out = vec![parts[0].to_string()];
        for &rest in &parts[1..] {
            if is_project_code(rest) {
                out.push(rest.to_string());
            } else if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                out.push(format!("{prefix}{rest}"));
            }
        }
        return out;
    }
    if let Some(prefix) = known_prefix {
        if parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())) {
            return parts.into_iter().map(|p| format!("{prefix}{p}")).collect();
        }
    }
    Vec::new()
}

fn stem_codes(stem: &str, known_prefix: Option<&str>) -> Vec<String> {
    for tok in stem.split(|c: char| c == '_' || c == '-' || c == ' ' || c == '.') {
        let found = parse_code_token(tok, None);
        if !found.is_empty() {
            return found;
        }
    }
    if known_prefix.is_some() {
        for tok in stem.split(|c: char| c == '_' || c == '-' || c == ' ' || c == '.') {
            let found = parse_code_token(tok, known_prefix);
            if !found.is_empty() {
                return found;
            }
        }
    }
    Vec::new()
}

fn ancestor_codes(path: &Path, root: &Path, known_prefix: Option<&str>) -> Vec<String> {
    let mut cur = path.parent();
    for _ in 0..2 {
        let Some(dir) = cur else { break };
        if dir == root || !dir.starts_with(root) {
            break;
        }
        let name = file_name(dir);
        let found = stem_codes(&name, known_prefix);
        if !found.is_empty() {
            return found;
        }
        cur = dir.parent();
    }
    Vec::new()
}

fn collect_for_grouping(node: &DirNode, depth: usize, out: &mut Vec<(PathBuf, usize)>) {
    if depth > 0 && node.name.to_ascii_lowercase().contains("backup") {
        return;
    }
    for f in &node.files {
        out.push(f.clone());
    }
    for d in &node.dirs {
        collect_for_grouping(d, depth + 1, out);
    }
}

/// Groups all files in `root` alphabetically by specimen/project ID, skipping nested backup folders.
pub fn group_files_by_specimen(root: &DirNode) -> Vec<SpecimenGroup> {
    let mut all = Vec::new();
    collect_for_grouping(root, 0, &mut all);

    // Pass 1: discover unique project code prefix (if there is exactly one).
    let mut prefixes = HashSet::new();
    for (p, _) in &all {
        let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let mut codes = stem_codes(&stem, None);
        if codes.is_empty() {
            codes = ancestor_codes(p, &root.path, None);
        }
        for c in codes {
            let pref = code_prefix(&c).to_string();
            if !pref.is_empty() {
                prefixes.insert(pref);
            }
        }
    }
    let known_prefix = if prefixes.len() == 1 {
        prefixes.into_iter().next()
    } else {
        None
    };

    // Pass 2: assign each file to one or more specimen ID buckets.
    let mut buckets: BTreeMap<String, (String, Vec<(PathBuf, usize)>)> = BTreeMap::new();
    for (p, count) in all {
        let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let mut codes = stem_codes(&stem, known_prefix.as_deref());
        if codes.is_empty() {
            codes = ancestor_codes(&p, &root.path, known_prefix.as_deref());
        }
        if codes.is_empty() {
            let fallback = arm_core::aniso::core_of(&stem).trim();
            let id = if fallback.is_empty() { stem.clone() } else { fallback.to_string() };
            if !id.is_empty() {
                codes.push(id);
            }
        }
        for id in codes {
            let key = id.to_ascii_lowercase();
            let entry = buckets.entry(key).or_insert_with(|| (id, Vec::new()));
            if !entry.1.iter().any(|(existing, _)| existing == &p) {
                entry.1.push((p.clone(), count));
            }
        }
    }

    let mut groups: Vec<SpecimenGroup> = buckets
        .into_values()
        .map(|(id, mut files)| {
            files.sort_by(|(pa, _), (pb, _)| (file_name(pa).to_lowercase(), pa).cmp(&(file_name(pb).to_lowercase(), pb)));
            SpecimenGroup {
                id,
                files: files
                    .into_iter()
                    .map(|(path, cubes)| SpecimenFile { path, cubes, tag: None })
                    .collect(),
            }
        })
        .collect();
    groups.sort_by_key(|g| g.id.to_lowercase());
    groups
}

fn stage_rank(tag: Option<&str>) -> u8 {
    let Some(t) = tag else { return 7 };
    let u = t.to_ascii_uppercase();
    if u.contains("NRM") {
        0
    } else if u.contains("DC AQ") {
        1
    } else if u.contains("AC AQ") {
        2
    } else if u.contains("AC DEMAG") || u.contains("DEMAG") {
        3
    } else if u.contains("AIRM") {
        4
    } else if u.contains("AARM") {
        5
    } else {
        6
    }
}

fn canon_key(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// Scans an NRM folder recursively (depth <= 4) for `.jr6`/`.jra`/`.rs3` files and tags them as `"NRM"`.
pub fn scan_nrm_dir_links(dir: &Path, prefix: Option<&str>) -> Vec<(String, String, PathBuf)> {
    fn walk(cur: &Path, depth: usize, prefix: Option<&str>, out: &mut Vec<(String, String, PathBuf)>) {
        if depth > 4 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(cur) else { return };
        for entry in rd.flatten() {
            let p = entry.path();
            let nm = file_name(&p);
            if nm.starts_with('.') {
                continue;
            }
            if p.is_dir() {
                let low = nm.to_ascii_lowercase();
                if is_skipped_dir(&nm) || low.contains("backup") {
                    continue;
                }
                walk(&p, depth + 1, prefix, out);
            } else if crate::app::is_listed(&p) {
                let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let mut codes = stem_codes(&stem, prefix);
                if codes.is_empty() {
                    let fallback = arm_core::aniso::core_of(&stem).trim();
                    let id = if fallback.is_empty() { stem } else { fallback.to_string() };
                    if !id.is_empty() {
                        codes.push(id);
                    }
                }
                for id in codes {
                    out.push((id, "NRM".to_string(), p.clone()));
                }
            }
        }
    }
    let mut out = Vec::new();
    let pref = prefix.filter(|s| !s.is_empty());
    walk(dir, 0, pref, &mut out);
    out
}

/// Merges project-linked files `(specimen_id, stage_tag, path)` into existing folder-scanned groups.
/// Deduplicates by canonical path, attaching/merging stage tags instead of duplicating rows.
pub fn merge_project_links_into_groups(
    groups: &mut Vec<SpecimenGroup>,
    linked: &[(String, String, PathBuf)],
    count_fn: &dyn Fn(&Path) -> usize,
) {
    let mut index: BTreeMap<String, usize> = groups
        .iter()
        .enumerate()
        .map(|(i, g)| (g.id.to_ascii_lowercase(), i))
        .collect();
    for (id, tag, path) in linked {
        if id.trim().is_empty() {
            continue;
        }
        let key = id.to_ascii_lowercase();
        let gi = if let Some(&i) = index.get(&key) {
            i
        } else {
            let i = groups.len();
            groups.push(SpecimenGroup {
                id: id.clone(),
                files: Vec::new(),
            });
            index.insert(key, i);
            i
        };
        let target_canon = canon_key(path);
        if let Some(existing) = groups[gi].files.iter_mut().find(|f| canon_key(&f.path) == target_canon) {
            match &mut existing.tag {
                None => existing.tag = Some(tag.clone()),
                Some(t) if !t.split(", ").any(|part| part.eq_ignore_ascii_case(tag)) => {
                    t.push_str(", ");
                    t.push_str(tag);
                }
                _ => {}
            }
        } else {
            groups[gi].files.push(SpecimenFile {
                path: path.clone(),
                cubes: count_fn(path),
                tag: Some(tag.clone()),
            });
        }
    }
    for g in groups.iter_mut() {
        g.files.sort_by(|a, b| {
            (stage_rank(a.tag.as_deref()), file_name(&a.path).to_lowercase(), &a.path)
                .cmp(&(stage_rank(b.tag.as_deref()), file_name(&b.path).to_lowercase(), &b.path))
        });
    }
    groups.sort_by_key(|g| g.id.to_lowercase());
}

pub fn expand_groups_for_file(groups: &[SpecimenGroup], expanded: &mut HashSet<String>, path: &Path) {
    let target = canon_key(path);
    for g in groups {
        if g.files.iter().any(|f| f.path == path || canon_key(&f.path) == target) {
            expanded.insert(g.id.clone());
        }
    }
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
    if selected {
        let bar = egui::Rect::from_min_max(rect.min, Pos2::new(rect.min.x + 3.0, rect.max.y));
        ui.painter().rect_filled(bar, 1.5, ui.visuals().selection.stroke.color);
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
    filter: &str,
    ui: &mut egui::Ui,
    pick_file: &mut Option<PathBuf>,
    enter_dir: &mut Option<PathBuf>,
) {
    let indent = depth as f32 * 14.0;
    for d in &node.dirs {
        if !filter.is_empty() && !dir_matches_filter(d, filter) {
            continue;
        }
        let is_open = !filter.is_empty() || expanded.contains(&d.path);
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
            draw_dir_node(d, depth + 1, active_file, expanded, filter, ui, pick_file, enter_dir);
        }
    }
    for (f, count) in &node.files {
        let name = file_name(f);
        if !crate::collection::matches(&name, filter) {
            continue;
        }
        let sel = active_file.map_or(false, |af| af == f);
        let t = RichText::new(format!("\u{1f9f2} {}  (n={})", name, count)).monospace();
        let t = if sel { t.color(ui.visuals().strong_text_color()) } else { t };
        let resp = draw_row_left(ui, indent, sel, t, Some(&f.display().to_string()));
        if resp.clicked() {
            *pick_file = Some(f.clone());
        }
    }
}

fn dir_matches_filter(node: &DirNode, filter: &str) -> bool {
    node.files.iter().any(|(f, _)| crate::collection::matches(&file_name(f), filter))
        || node.dirs.iter().any(|d| dir_matches_filter(d, filter))
}

fn stage_pill_colors(tag: &str, dark: bool) -> (egui::Color32, egui::Color32) {
    let u = tag.to_ascii_uppercase();
    if u.contains("NRM") {
        if dark {
            (egui::Color32::from_rgb(0x16, 0x3b, 0x42), egui::Color32::from_rgb(0x67, 0xe8, 0xf9))
        } else {
            (egui::Color32::from_rgb(0xcf, 0xfa, 0xfe), egui::Color32::from_rgb(0x15, 0x5e, 0x75))
        }
    } else if u.contains("DC AQ") {
        if dark {
            (egui::Color32::from_rgb(0x1c, 0x35, 0x54), egui::Color32::from_rgb(0x93, 0xc5, 0xfd))
        } else {
            (egui::Color32::from_rgb(0xdb, 0xea, 0xfe), egui::Color32::from_rgb(0x1e, 0x40, 0xaf))
        }
    } else if u.contains("AC AQ") {
        if dark {
            (egui::Color32::from_rgb(0x2e, 0x24, 0x52), egui::Color32::from_rgb(0xc4, 0xb5, 0xfd))
        } else {
            (egui::Color32::from_rgb(0xed, 0xe9, 0xfe), egui::Color32::from_rgb(0x5b, 0x21, 0xb6))
        }
    } else if u.contains("DEMAG") {
        if dark {
            (egui::Color32::from_rgb(0x47, 0x30, 0x16), egui::Color32::from_rgb(0xfd, 0xba, 0x74))
        } else {
            (egui::Color32::from_rgb(0xff, 0xed, 0xd5), egui::Color32::from_rgb(0x9a, 0x34, 0x12))
        }
    } else if u.contains("AIRM") {
        if dark {
            (egui::Color32::from_rgb(0x19, 0x3d, 0x28), egui::Color32::from_rgb(0x86, 0xef, 0xac))
        } else {
            (egui::Color32::from_rgb(0xdc, 0xfc, 0xe7), egui::Color32::from_rgb(0x16, 0x65, 0x34))
        }
    } else if u.contains("AARM") {
        if dark {
            (egui::Color32::from_rgb(0x48, 0x1f, 0x26), egui::Color32::from_rgb(0xfc, 0xa5, 0xa5))
        } else {
            (egui::Color32::from_rgb(0xfe, 0xe2, 0xe2), egui::Color32::from_rgb(0x99, 0x1b, 0x1b))
        }
    } else if dark {
        (egui::Color32::from_rgb(0x28, 0x2d, 0x36), egui::Color32::from_rgb(0xc8, 0xcd, 0xd6))
    } else {
        (egui::Color32::from_rgb(0xe5, 0xe7, 0xeb), egui::Color32::from_rgb(0x37, 0x41, 0x51))
    }
}

fn draw_stage_pill(ui: &mut egui::Ui, tag: &str) {
    let (bg, fg) = stage_pill_colors(tag, ui.visuals().dark_mode);
    egui::Frame::new()
        .fill(bg)
        .corner_radius(egui::CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(4, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(tag).size(10.0).strong().color(fg));
        });
}

fn draw_specimen_file_row(
    ui: &mut egui::Ui,
    indent: f32,
    selected: bool,
    tags: Option<&str>,
    name: &str,
    cubes: usize,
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
        let bar = egui::Rect::from_min_max(rect.min, Pos2::new(rect.min.x + 3.0, rect.max.y));
        ui.painter().rect_filled(bar, 1.5, ui.visuals().selection.stroke.color);
    }
    let inner = rect.shrink2(Vec2::new(4.0, 1.0));
    if inner.width() > indent + 8.0 {
        let row_rect = egui::Rect::from_min_max(Pos2::new(inner.min.x + indent, inner.min.y), inner.max);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        child.spacing_mut().item_spacing.x = 4.0;
        if let Some(tag_str) = tags {
            for part in tag_str.split(", ").filter(|s| !s.is_empty()) {
                draw_stage_pill(&mut child, part);
            }
        }
        let mut nm_txt = RichText::new(name).monospace().size(11.5);
        if selected {
            nm_txt = nm_txt.color(ui.visuals().strong_text_color()).strong();
        }
        let cnt_txt = format!("(n={cubes})");
        let cnt_reserve = (cnt_txt.len() as f32 * 6.2 + 8.0).min(child.available_width() * 0.4);
        let name_w = (child.available_width() - cnt_reserve).max(20.0);
        child.add_sized(
            [name_w, 18.0],
            egui::Label::new(nm_txt).truncate().selectable(false),
        );
        child.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(cnt_txt).size(10.0).weak().monospace());
        });
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

fn draw_specimen_groups(
    groups: &[SpecimenGroup],
    active_file: Option<&PathBuf>,
    expanded: &mut HashSet<String>,
    filter: &str,
    ui: &mut egui::Ui,
    pick_file: &mut Option<PathBuf>,
) {
    let mut shown = 0usize;
    for g in groups {
        let id_match = crate::collection::matches(&g.id, filter);
        let matching_files: Vec<&SpecimenFile> = g
            .files
            .iter()
            .filter(|f| {
                id_match
                    || crate::collection::matches(&file_name(&f.path), filter)
                    || f.tag.as_deref().is_some_and(|t| crate::collection::matches(t, filter))
            })
            .collect();
        if matching_files.is_empty() {
            continue;
        }
        shown += 1;
        let is_open = !filter.is_empty() || expanded.contains(&g.id);
        let arrow = if is_open { "▾" } else { "▸" };
        let hdr = RichText::new(format!("{arrow} {}  (n={})", g.id, g.files.len())).strong();
        let resp = draw_row_left(ui, 0.0, false, hdr, Some(&format!("{} — n={} file(s)", g.id, g.files.len())));
        if resp.clicked() {
            if is_open {
                expanded.remove(&g.id);
            } else {
                expanded.insert(g.id.clone());
            }
        }
        if is_open {
            // Detect duplicate filenames within this specimen group so we can disambiguate them.
            let mut name_counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
            for f in &g.files {
                *name_counts.entry(file_name(&f.path).to_lowercase()).or_insert(0) += 1;
            }
            for f in matching_files {
                let nm = file_name(&f.path);
                let display_name = if name_counts.get(&nm.to_lowercase()).copied().unwrap_or(0) > 1 {
                    let parent_nm = f.path.parent().map(file_name).unwrap_or_default();
                    if parent_nm.is_empty() {
                        nm
                    } else {
                        format!("{nm} [{parent_nm}]")
                    }
                } else {
                    nm
                };
                let sel = active_file.map_or(false, |af| af == &f.path);
                let tip = match &f.tag {
                    Some(tag) => format!("{tag} — {}", f.path.display()),
                    None => f.path.display().to_string(),
                };
                let resp = draw_specimen_file_row(ui, 12.0, sel, f.tag.as_deref(), &display_name, f.cubes, &tip);
                if resp.clicked() {
                    *pick_file = Some(f.path.clone());
                }
            }
        }
    }
    if shown == 0 {
        ui.label(RichText::new(if filter.is_empty() { "No .jr6 / .rs3 files here" } else { "No matching specimens or files" }).weak().small());
    }
}

/// Tree 1: AMS-style left filetree bar with Back/Up/Home navigation and alphabetical specimen grouping or folder tree.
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

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let heading = if app.br_group_by_specimen {
            format!("Specimens (n={})", app.br_groups.len())
        } else {
            "Files".to_string()
        };
        ui.strong(heading);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            crate::app::info_icon(
                ui,
                "Specimens mode combines all linked project files (NRM, DC aq, AC aq, AC demag, AIRM, AARM) together with .jr6 / .jra / .rs3 files in the browsed folder (skipping nested backup folders), sorted alphabetically by specimen ID. Selecting a file stays on the current tab. Folders mode shows the raw directory tree.",
            );
            if ui.selectable_label(!app.br_group_by_specimen, "Folders").on_hover_text("Show the raw folder tree").clicked() {
                app.br_group_by_specimen = false;
            }
            if ui.selectable_label(app.br_group_by_specimen, "Specimens").on_hover_text("Group all files alphabetically by specimen ID").clicked() {
                app.br_group_by_specimen = true;
            }
        });
    });
    // The two open buttons duplicate File > Open ... / Open Folder ... in the menu bar at the top, so they only
    // stay in the tree while no file is selected or open - there they fill the empty space of the sidebar
    // (user decision 2026-12-17). With a file open the menu carries them.
    // (browsing a folder that holds AIRM runs loads the Anisotropy page by itself without any file being
    // selected, so the page is keyed on the mode and the selection, not on loaded tensors)
    if app.mode == crate::app::Mode::Browser && app.br_cur.is_none() && app.br_active_file.is_none() && app.pv_files.is_empty() {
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
    ui.horizontal(|ui| {
        let clear_w = if app.br_filter.is_empty() { 0.0 } else { 24.0 };
        let w = (ui.available_width() - clear_w).max(40.0);
        let mut f = app.br_filter.clone();
        if ui.add(egui::TextEdit::singleline(&mut f).hint_text("filter").desired_width(w)).changed() {
            app.br_filter = f;
        }
        if !app.br_filter.is_empty() && ui.small_button("×").on_hover_text("Clear filter").clicked() {
            app.br_filter.clear();
        }
    });
    ui.separator();

    let tree_opt = app.br_tree.clone();
    let groups_snap = app.br_groups.clone();
    let group_mode = app.br_group_by_specimen;
    let filter_snap = app.br_filter.clone();
    let active_file = app.br_active_file.clone().or_else(|| app.br_cur.and_then(|i| app.br_files.get(i).cloned()));
    let mut expanded = std::mem::take(&mut app.br_expanded);
    let mut spec_expanded = std::mem::take(&mut app.br_spec_expanded);
    let mut pick_file: Option<PathBuf> = None;
    let mut enter_dir: Option<PathBuf> = None;

    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        if group_mode && (!groups_snap.is_empty() || tree_opt.is_some()) {
            draw_specimen_groups(&groups_snap, active_file.as_ref(), &mut spec_expanded, &filter_snap, ui, &mut pick_file);
        } else if let Some(ref tree) = tree_opt {
            if tree.dirs.is_empty() && tree.files.is_empty() {
                ui.label(RichText::new("No folders or .jr6 / .rs3 files here").weak().small());
            } else {
                draw_dir_node(tree, 0, active_file.as_ref(), &mut expanded, &filter_snap, ui, &mut pick_file, &mut enter_dir);
            }
        } else {
            ui.label(RichText::new("Open a folder or file to browse").weak().small());
        }
    });
    app.br_expanded = expanded;
    app.br_spec_expanded = spec_expanded;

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
        let title = app
            .br_active_file
            .as_ref()
            .or_else(|| app.br_cur.and_then(|i| app.br_files.get(i)))
            .map(|p| file_name(p))
            .unwrap_or_else(|| "Sub-specimens".into());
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
        app.mode = crate::app::Mode::Browser;
        app.tab = crate::app::Tab::Overview;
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

    #[test]
    fn group_files_by_specimen_sorts_handles_multi_codes_and_skips_backups() {
        let root = PathBuf::from("/data/core_samples_ARM");
        let tree = DirNode {
            path: root.clone(),
            name: "core_samples_ARM".into(),
            dirs: vec![
                DirNode {
                    path: root.join("core_samples_AARM"),
                    name: "core_samples_AARM".into(),
                    dirs: vec![
                        DirNode {
                            path: root.join("core_samples_AARM/ER26PB012_AARM"),
                            name: "ER26PB012_AARM".into(),
                            dirs: vec![],
                            files: vec![(root.join("core_samples_AARM/ER26PB012_AARM/ER26PB012_AARM_use.jr6"), 4)],
                        },
                        DirNode {
                            path: root.join("core_samples_AARM/ER26PB002_AARM"),
                            name: "ER26PB002_AARM".into(),
                            dirs: vec![],
                            files: vec![(root.join("core_samples_AARM/ER26PB002_AARM/ER26PB002_AARM_use.jr6"), 5)],
                        },
                    ],
                    files: vec![],
                },
                DirNode {
                    path: root.join("core_samples_acquisition_backup_before_reorganization"),
                    name: "core_samples_acquisition_backup_before_reorganization".into(),
                    dirs: vec![],
                    files: vec![(root.join("core_samples_acquisition_backup_before_reorganization/ER26PB099_acq.jr6"), 1)],
                },
                DirNode {
                    path: root.join("core_samples_NRM"),
                    name: "core_samples_NRM".into(),
                    dirs: vec![],
                    files: vec![
                        (root.join("core_samples_NRM/ER26PB002+004_fail.jr6"), 6),
                        (root.join("core_samples_NRM/NFM_AFD_002+004.jr6"), 6),
                        (root.join("core_samples_NRM/ER26PB012_NRM.jr6"), 4),
                    ],
                },
                DirNode {
                    path: root.join("ER26PB015_sub"),
                    name: "ER26PB015_sub".into(),
                    dirs: vec![],
                    files: vec![(root.join("ER26PB015_sub/notes_only.jr6"), 2)],
                },
            ],
            files: vec![],
        };

        let groups = group_files_by_specimen(&tree);
        let ids: Vec<&str> = groups.iter().map(|g| g.id.as_str()).collect();
        assert_eq!(ids, vec!["ER26PB002", "ER26PB004", "ER26PB012", "ER26PB015"]);

        let f002: Vec<String> = groups[0].files.iter().map(|f| file_name(&f.path)).collect();
        assert_eq!(f002, vec!["ER26PB002+004_fail.jr6", "ER26PB002_AARM_use.jr6", "NFM_AFD_002+004.jr6"]);

        let f004: Vec<String> = groups[1].files.iter().map(|f| file_name(&f.path)).collect();
        assert_eq!(f004, vec!["ER26PB002+004_fail.jr6", "NFM_AFD_002+004.jr6"]);

        let f012: Vec<String> = groups[2].files.iter().map(|f| file_name(&f.path)).collect();
        assert_eq!(f012, vec!["ER26PB012_AARM_use.jr6", "ER26PB012_NRM.jr6"]);

        let f015: Vec<String> = groups[3].files.iter().map(|f| file_name(&f.path)).collect();
        assert_eq!(f015, vec!["notes_only.jr6"]);
    }

    #[test]
    fn group_files_by_specimen_falls_back_when_no_project_code() {
        let root = PathBuf::from("/tmp/plain");
        let tree = DirNode {
            path: root.clone(),
            name: "plain".into(),
            dirs: vec![],
            files: vec![
                (root.join("beta_run.jr6"), 2),
                (root.join("alpha_run.jr6"), 1),
            ],
        };
        let groups = group_files_by_specimen(&tree);
        let ids: Vec<&str> = groups.iter().map(|g| g.id.as_str()).collect();
        assert_eq!(ids, vec!["alpha", "beta"]);
    }

    #[test]
    fn merge_project_links_orders_by_stage_and_dedups() {
        let base = std::env::temp_dir().join(format!("arm_trees_merge_{}", std::process::id()));
        let nrm_dir = base.join("core_samples_NRM");
        let ac_dir = base.join("core_samples_acquisition");
        let _ = std::fs::create_dir_all(&nrm_dir);
        let _ = std::fs::create_dir_all(&ac_dir);
        let f_nrm_multi = nrm_dir.join("ER26PB002+004_fail.jr6");
        let f_nrm_short = nrm_dir.join("NFM_AFD_002+004.jr6");
        let f_nrm_012 = nrm_dir.join("ER26PB012_NRM.jr6");
        let f_dc = ac_dir.join("ER26PB002_DC_aq.jr6");
        let f_ac = ac_dir.join("ER26PB002_AC_aq.jr6");
        let f_demag = ac_dir.join("ER26PB002_AC_demag.jr6");
        let f_airm = base.join("ER26PB002_AIRM_use.jr6");
        let f_aarm = base.join("ER26PB002_AARM_use.jr6");
        for f in [&f_nrm_multi, &f_nrm_short, &f_nrm_012, &f_dc, &f_ac, &f_demag, &f_airm, &f_aarm] {
            std::fs::write(f, "x").unwrap();
        }

        let nrm_links = scan_nrm_dir_links(&nrm_dir, Some("ER26PB"));
        let mut linked = nrm_links;
        linked.push(("ER26PB002".into(), "AARM".into(), f_aarm.clone()));
        linked.push(("ER26PB002".into(), "AIRM".into(), f_airm.clone()));
        linked.push(("ER26PB002".into(), "AC demag".into(), f_demag.clone()));
        linked.push(("ER26PB002".into(), "AC aq".into(), f_ac.clone()));
        linked.push(("ER26PB002".into(), "DC aq".into(), f_dc.clone()));

        // Seed with untagged f_aarm from br_tree so dedup/tagging is verified.
        let mut groups = vec![SpecimenGroup {
            id: "ER26PB002".into(),
            files: vec![SpecimenFile { path: f_aarm.clone(), cubes: 5, tag: None }],
        }];
        merge_project_links_into_groups(&mut groups, &linked, &|_| 3);

        let ids: Vec<&str> = groups.iter().map(|g| g.id.as_str()).collect();
        assert_eq!(ids, vec!["ER26PB002", "ER26PB004", "ER26PB012"]);

        let g002: Vec<(Option<&str>, String)> = groups[0]
            .files
            .iter()
            .map(|f| (f.tag.as_deref(), file_name(&f.path)))
            .collect();
        assert_eq!(
            g002,
            vec![
                (Some("NRM"), "ER26PB002+004_fail.jr6".into()),
                (Some("NRM"), "NFM_AFD_002+004.jr6".into()),
                (Some("DC aq"), "ER26PB002_DC_aq.jr6".into()),
                (Some("AC aq"), "ER26PB002_AC_aq.jr6".into()),
                (Some("AC demag"), "ER26PB002_AC_demag.jr6".into()),
                (Some("AIRM"), "ER26PB002_AIRM_use.jr6".into()),
                (Some("AARM"), "ER26PB002_AARM_use.jr6".into()),
            ]
        );
        // Existing cube count preserved when attaching tag to already-present file.
        assert_eq!(groups[0].files.last().unwrap().cubes, 5);
    }
}
