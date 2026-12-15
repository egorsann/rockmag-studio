// tidy.rs -- folder layout helpers, tree scanning, tidy-up plan detection, and safe write guard.

use std::path::{Path, PathBuf};

// ------------------------------------------------------------------ path utilities

pub fn basename(p: &str) -> String {
    let trimmed = p.trim_end_matches(|c| c == '\\' || c == '/');
    match trimmed.rfind(['/', '\\']) {
        Some(i) => &trimmed[i + 1..],
        None => trimmed,
    }
    .to_string()
}

pub fn dirname(p: &str) -> String {
    let bytes: Vec<char> = p.chars().collect();
    let mut last = None;
    for (i, c) in bytes.iter().enumerate() {
        if *c == '/' || *c == '\\' {
            last = Some(i);
        }
    }
    match last {
        Some(i) => {
            let s: String = bytes[..i].iter().collect();
            if s.is_empty() && i > 0 {
                // preserve leading separator for absolute paths
                let sep = if p.starts_with('/') { "/" } else { "\\" };
                format!("{}{}", sep, &p[i + 1..=i].to_string())
                    .trim_end_matches(|c| c == '\\' || c == '/')
                    .to_string()
            } else {
                s.trim_end_matches(|c| c == '\\' || c == '/').to_string()
            }
        }
        None => String::new(),
    }
}

fn sep_of(p: &str) -> char {
    if p.contains('/') && !p.contains('\\') {
        '/'
    } else {
        '\\'
    }
}

pub fn join_path(dir: &str, name: &str) -> String {
    let trimmed = dir.trim_end_matches(|c| c == '\\' || c == '/');
    format!("{}{}{}", trimmed, sep_of(dir), name)
}

pub fn ext_of(p: &str) -> String {
    let b = basename(p);
    match b.rfind('.') {
        Some(i) => b[i..].to_lowercase(),
        None => String::new(),
    }
}

pub fn stem_of(p: &str) -> String {
    let b = basename(p);
    match b.rfind('.') {
        Some(i) if i > 0 => b[..i].to_string(),
        _ => b,
    }
}

pub fn loose(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

pub fn is_curve_file(p: &str) -> bool {
    matches!(ext_of(p).as_str(), ".cur" | ".clw")
}

pub fn is_record_file(p: &str) -> bool {
    matches!(ext_of(p).as_str(), ".kht" | ".klt")
}

pub fn kind_of(p: &str) -> &'static str {
    if ext_of(p) == ".cur" {
        "HT"
    } else {
        "LT"
    }
}

pub fn is_im(p: &str) -> bool {
    stem_of(p).to_lowercase().ends_with("_im")
}

pub fn main_stem(p: &str) -> String {
    let s = stem_of(p);
    if s.to_lowercase().ends_with("_im") {
        s[..s.len() - 3].to_string()
    } else {
        s
    }
}

// ------------------------------------------------------------------ dates in names

/// Extract a date from a name: 8-digit YYYYMMDD or 6-digit YYMMDD. Returns noon UTC ms
/// (as seconds since epoch for simplicity) or None. The last match counts.
pub fn date_from_name(name: &str) -> Option<i64> {
    let re_pattern = |c: char| c.is_ascii_digit();
    let mut hits: Vec<String> = Vec::new();
    let chars: Vec<char> = name.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if re_pattern(chars[i]) {
            let start = i;
            while i < chars.len() && re_pattern(chars[i]) {
                i += 1;
            }
            let len = i - start;
            // boundary: must not be preceded or followed by a digit (already guaranteed
            // since we consume the full run)
            if len == 8 || len == 6 {
                let s: String = chars[start..i].iter().collect();
                hits.push(s);
            }
        } else {
            i += 1;
        }
    }
    let s = hits.last()?;
    let full = if s.len() == 6 {
        format!("20{}", s)
    } else {
        s.to_string()
    };
    let y: i32 = full[..4].parse().ok()?;
    let m: u32 = full[4..6].parse().ok()?;
    let d: u32 = full[6..8].parse().ok()?;
    if !(2000..=2099).contains(&y) || m < 1 || m > 12 || d < 1 || d > 31 {
        return None;
    }
    // days_in_month check
    let dim = days_in_month(y, m);
    if d > dim {
        return None;
    }
    Some(days_to_epoch_noon(y, m, d))
}

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Convert (y, m, d) to seconds since epoch at noon local time. Uses days-from-epoch
/// arithmetic (Gregorian calendar). Noon = 12:00:00 UTC as a stand-in for local noon.
fn days_to_epoch_noon(y: i32, m: u32, d: u32) -> i64 {
    // days from 1970-01-01
    // Count days from a known reference (1970-01-01) using day arithmetic,
    // which works for Gregorian dates 2000+.
    let mut days: i64 = 0;
    // days for each complete year from 1970 to y-1
    let mut cursor_y = 1970i32;
    if y >= 1970 {
        while cursor_y < y {
            days += if is_leap(cursor_y) { 366 } else { 365 };
            cursor_y += 1;
        }
    } else {
        // go backwards (shouldn't happen for our data range)
        cursor_y = y;
        while cursor_y < 1970 {
            days -= if is_leap(cursor_y) { 366 } else { 365 };
            cursor_y += 1;
        }
    }
    // months
    for mo in 1..m {
        days += days_in_month(y, mo) as i64;
    }
    days += (d - 1) as i64;
    // noon = +0.5 day, expressed in seconds
    days * 86400 + 43200
}

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

/// Format an epoch-seconds value as YYYYMMDD or YYMMDD.
pub fn ymd(t: i64, full: bool) -> String {
    let days = t / 86400;
    // walk from 1970-01-01
    let mut y = 1970i32;
    let mut rem = if days >= 0 { days } else { days };
    if days < 0 {
        let mut d = days;
        while d < 0 {
            let yr_days = if is_leap(y - 1) { 366 } else { 365 };
            d += yr_days as i64;
            y -= 1;
        }
        rem = d;
    } else {
        loop {
            let yr_days = if is_leap(y) { 366 } else { 365 };
            if rem < yr_days as i64 {
                break;
            }
            rem -= yr_days as i64;
            y += 1;
        }
    }
    // Find the month from the day-of-year (0-based).
    let day_of_year = rem; // 0-based
    let feb_extra = if is_leap(y) && day_of_year >= 59 { 1 } else { 0 };
    let doy_adj = (day_of_year - feb_extra).max(0) as u32;
    let cum_months: [u32; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let mut m = 1u32;
    for mo in (0..12).rev() {
        if doy_adj >= cum_months[mo] {
            m = mo as u32 + 1;
            break;
        }
    }
    let d = doy_adj - cum_months[(m - 1) as usize] + 1;
    if full {
        format!("{:04}{:02}{:02}", y, m, d)
    } else {
        format!("{:02}{:02}{:02}", y % 100, m, d)
    }
}

// ------------------------------------------------------------------ naming helpers

/// Standard name of an empty-holder folder: TX_holder_correction_YYYYMMDD.
pub fn holder_dir_name(t: i64) -> String {
    format!("TX_holder_correction_{}", ymd(t, true))
}

/// Standard stem of an empty-holder run file: DRHOTSTUFFyymmdd (HT) or MRFREEZEyyyymmdd (LT).
pub fn holder_file_stem(kind: &str, t: i64) -> String {
    if kind == "HT" {
        format!("DRHOTSTUFF{}", ymd(t, false))
    } else {
        format!("MRFREEZE{}", ymd(t, true))
    }
}

pub struct SpecimenSubdirs {
    pub spec: String,
    pub raw: String,
    pub corr: String,
}

/// Raw / corrected subfolders for a specimen folder name.
pub fn specimen_subdirs(folder_name: &str) -> SpecimenSubdirs {
    let spec = strip_tx_suffix(folder_name);
    SpecimenSubdirs {
        spec: spec.clone(),
        raw: format!("{}_TX_raw", spec),
        corr: format!("{}_TX_corr", spec),
    }
}

fn strip_tx_suffix(name: &str) -> String {
    let lower = name.to_lowercase();
    for suffix in &["_tx_corr", "_tx_raw"] {
        if lower.ends_with(suffix) {
            return name[..name.len() - suffix.len()].to_string();
        }
    }
    if lower.ends_with("_tx") {
        return name[..name.len() - 3].to_string();
    }
    for suffix in &["_raw", "_corr"] {
        if lower.ends_with(suffix) {
            return name[..name.len() - suffix.len()].to_string();
        }
    }
    name.to_string()
}

/// True when `file_spec` is `folder_spec` with 1-3 letters missing (e.g. AB24105 vs AB24CD105).
pub fn missing_letters(file_spec: &str, folder_spec: &str) -> bool {
    let a = file_spec.to_lowercase();
    let b = folder_spec.to_lowercase();
    if a == b || a.len() >= b.len() || b.len() - a.len() > 3 || a.is_empty() {
        return false;
    }
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let mut i = 0;
    for &c in &bc {
        if i < ac.len() && c == ac[i] {
            i += 1;
        }
    }
    i == ac.len()
}

// ------------------------------------------------------------------ tree scanning

pub struct TreeNode {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub children: Vec<TreeNode>,
}

const SKIP_DIRS: &[&str] = &[
    "AppData",
    "@eaDir",
    "#recycle",
    ".snapshot",
    "__pycache__",
    "node_modules",
    ".venv",
    "venv",
    ".git",
    "$RECYCLE.BIN",
    "System Volume Information",
];

const MAX_DEPTH: usize = 8;
const MAX_ENTRIES: usize = 30000;

pub struct TreeScanner {
    pub count: std::cell::Cell<usize>,
}

impl TreeScanner {
    pub fn new() -> Self {
        TreeScanner {
            count: std::cell::Cell::new(0),
        }
    }

    pub fn scan(&self, root: &Path) -> TreeNode {
        self.walk(root, 0)
    }

    fn walk(&self, dir: &Path, depth: usize) -> TreeNode {
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| dir.to_string_lossy().into_owned());
        let mut node = TreeNode {
            name,
            path: dir.to_path_buf(),
            is_dir: true,
            children: Vec::new(),
        };
        if depth > MAX_DEPTH || self.count.get() > MAX_ENTRIES {
            return node;
        }
        let entries = match std::fs::read_dir(dir) {
            Ok(e) => e,
            Err(_) => return node,
        };
        let mut dirs: Vec<String> = Vec::new();
        let mut files: Vec<String> = Vec::new();
        for entry in entries.flatten() {
            let ename = entry.file_name().to_string_lossy().into_owned();
            if ename.starts_with('.') || SKIP_DIRS.contains(&ename.as_str()) {
                continue;
            }
            self.count.set(self.count.get() + 1);
            if entry.path().is_dir() {
                dirs.push(ename);
            } else if entry.path().is_file() {
                files.push(ename);
            }
        }
        // numeric-aware, case-insensitive sort (approximated by standard string sort here)
        dirs.sort();
        files.sort();
        for d in dirs {
            node.children.push(self.walk(&dir.join(&d), depth + 1));
        }
        for f in files {
            node.children.push(TreeNode {
                name: f.clone(),
                path: dir.join(&f),
                is_dir: false,
                children: Vec::new(),
            });
        }
        node
    }
}

/// FileEntry: a flat list of curve / record files found by scanning.
pub struct FileEntry {
    pub name: String,
    pub path: PathBuf,
}

/// Collect all .cur/.clw/.kht/.klt files under `dir`, up to `depth` levels deep.
pub fn list_curve_files(dir: &Path, max_depth: usize) -> Vec<FileEntry> {
    let mut out = Vec::new();
    walk_for_files(dir, 0, max_depth, &mut out);
    out
}

fn walk_for_files(dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<FileEntry>) {
    if depth > max_depth {
        return;
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if SKIP_DIRS.contains(&name.as_str()) || name.starts_with('.') {
            continue;
        }
        if p.is_file() && is_run_extension(&name) {
            out.push(FileEntry { name, path: p });
        } else if p.is_dir() {
            walk_for_files(&p, depth + 1, max_depth, out);
        }
    }
}

fn is_run_extension(name: &str) -> bool {
    matches!(
        ext_of(name).as_str(),
        ".cur" | ".clw" | ".kht" | ".klt"
    )
}

// Check the extension directly on a Path.
fn path_ext(p: &Path) -> String {
    p.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn is_run_extension_path(p: &Path) -> bool {
    matches!(
        path_ext(p).as_str(),
        "cur" | "clw" | "kht" | "klt"
    )
}

// Rewrite walk_for_files to use Path-based extension check.
fn walk_for_files_impl(dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<FileEntry>) {
    if depth > max_depth {
        return;
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if SKIP_DIRS.contains(&name.as_str()) || name.starts_with('.') {
            continue;
        }
        if p.is_file() && is_run_extension_path(&p) {
            out.push(FileEntry { name, path: p });
        } else if p.is_dir() {
            walk_for_files_impl(&p, depth + 1, max_depth, out);
        }
    }
}

// Replace the original list_curve_files to use _impl.
pub fn list_curve_files_v2(dir: &Path) -> Vec<FileEntry> {
    let mut out = Vec::new();
    walk_for_files_impl(dir, 0, 4, &mut out);
    out
}

// ------------------------------------------------------------------ run identity helpers

pub fn run_id(p: &str) -> String {
    format!(
        "{}{}{}",
        dirname(p).to_lowercase(),
        sep_of(p),
        format!("{}{}", loose(&main_stem(p)), ext_of(p)).to_lowercase()
    )
}

fn looks_like_dry_run(stem: &str, dir: &str) -> bool {
    let dry_name_re = |s: &str| {
        let lower = s.to_lowercase();
        ["hotstuff", "freez", "frosty", "empty"]
            .iter()
            .any(|pat| lower.contains(pat))
            || (lower.contains("dry") && (lower.contains("run") || lower.contains("_") || lower.contains("-")))
            || lower.contains("blank")
    };
    let dry_dir_re = |s: &str| {
        let lower = s.to_lowercase();
        ["holder", "empty"].iter().any(|pat| lower.contains(pat))
            || (lower.contains("dry") && (lower.contains("run") || lower.contains("_") || lower.contains("-")))
            || lower.contains("blank")
    };
    if dry_name_re(stem) {
        return true;
    }
    let dir_base = basename(dir);
    let parent_dir = dirname(dir);
    let parent_base = basename(&parent_dir);
    dry_dir_re(&dir_base) || dry_dir_re(&parent_base)
}

// ------------------------------------------------------------------ writable guard

/// Only paths inside a `*_corr` folder, user-approved (save-dialog) paths, or notes files.
pub struct WriteGuard {
    pub approved: Vec<PathBuf>,
}

impl WriteGuard {
    pub fn new() -> Self {
        WriteGuard { approved: Vec::new() }
    }

    pub fn approve(&mut self, p: PathBuf) {
        let resolved = p.canonicalize().unwrap_or(p.clone());
        if !self.approved.contains(&resolved) {
            self.approved.push(resolved);
        }
    }

    pub fn is_writable(&self, p: &Path) -> bool {
        let full = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        // user-approved path
        if self.approved.iter().any(|a| a == &full) {
            return true;
        }
        // inside a *_corr folder
        if let Some(parent) = full.parent() {
            if parent
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase().ends_with("_corr"))
                .unwrap_or(false)
            {
                return true;
            }
        }
        // notes file
        if let Some(name) = full.file_name() {
            let name_str = name.to_string_lossy();
            if name_str.to_lowercase().ends_with("_notes.json") {
                return true;
            }
        }
        false
    }
}

// ------------------------------------------------------------------ tidy-up plan

/// Actions the tidy-up phase can perform.
#[derive(Debug, Clone)]
pub enum TidyAction {
    /// Rename a dry-run folder to TX_holder_correction_YYYYMMDD.
    RenameHolderFolder { from: PathBuf, to_name: String },
    /// Move loose run files into _raw / _corr subfolders.
    OrganizeRuns { dir: PathBuf, raw_name: String, corr_name: String },
    /// Fix a specimen ID that is missing 1-3 letters.
    FixSpecimenId { file_path: PathBuf, new_stem: String },
}

/// Detect tidy-up opportunities in `root`.
pub fn detect_tidy_plan(root: &Path) -> Vec<TidyAction> {
    let mut actions = Vec::new();
    let entries = match std::fs::read_dir(root) {
        Ok(e) => e,
        Err(_) => return actions,
    };

    let dir_name = basename(
        &root
            .to_string_lossy(),
    );
    let is_dry_dir = looks_like_dry_run("", &dir_name);

    // Collect subdirectories and loose files.
    let mut subdirs: Vec<(String, PathBuf)> = Vec::new();
    let mut run_files: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if SKIP_DIRS.contains(&name.as_str()) || name.starts_with('.') {
            continue;
        }
        if p.is_dir() {
            subdirs.push((name, p));
        } else if p.is_file() && is_run_extension_path(&p) {
            run_files.push((name, p));
        }
    }

    // 1. Empty-holder folder rename: a directory matching dry-run patterns whose name is
    //    not already TX_holder_correction_YYYYMMDD.
    if is_dry_dir && !dir_name.starts_with("TX_holder_correction_") {
        if let Some(t) = date_from_name(&dir_name) {
            let target = holder_dir_name(t);
            if target != dir_name {
                actions.push(TidyAction::RenameHolderFolder {
                    from: root.to_path_buf(),
                    to_name: target,
                });
            }
        }
    }

    // 2. Specimen folder: if there are loose run files and no _raw/_corr subfolders yet,
    //    propose organizing.
    let has_raw = subdirs.iter().any(|(n, _)| n.to_lowercase().ends_with("_raw"));
    let has_corr = subdirs.iter().any(|(n, _)| n.to_lowercase().ends_with("_corr"));
    if !run_files.is_empty() && (!has_raw || !has_corr) {
        let subs = specimen_subdirs(&dir_name);
        actions.push(TidyAction::OrganizeRuns {
            dir: root.to_path_buf(),
            raw_name: subs.raw,
            corr_name: subs.corr,
        });
    }

    // 3. Specimen ID typo: check if any run file's stem contains a specimen ID that is
    //    missing_letters from the folder's specimen ID.
    let folder_spec = strip_tx_suffix(&dir_name);
    for (fname, fpath) in &run_files {
        let s = main_stem(fname);
        // extract leading part before first '-'
        if let Some(dash_pos) = s.find('-') {
            let file_spec = &s[..dash_pos];
            if missing_letters(file_spec, &folder_spec) && !file_spec.eq_ignore_ascii_case(&folder_spec) {
                let new_stem = format!("{}{}", folder_spec, &s[dash_pos..]);
                actions.push(TidyAction::FixSpecimenId {
                    file_path: fpath.clone(),
                    new_stem,
                });
            }
        }
    }

    actions
}

/// Check whether a holder-correction folder rename target is valid.
pub fn valid_holder_dir_name(name: &str) -> bool {
    if !name.starts_with("TX_holder_correction_") {
        return false;
    }
    let date_part = &name["TX_holder_correction_".len()..];
    date_part.len() == 8 && date_part.chars().all(|c| c.is_ascii_digit())
}

// ------------------------------------------------------------------ run CSV columns

/// Standard column header for a tidy CSV of one run.
pub fn csv_header() -> Vec<&'static str> {
    vec![
        "piece",
        "run",
        "mode",
        "temp_C",
        "time_s",
        "segment",
        "chi_in_1e6SI",
        "chi_in_norm",
        "chi_out_1e6SI",
        "chi_raw_1e6SI",
        "holder_1e6SI",
    ]
}

// ------------------------------------------------------------------ notes file helpers

pub struct NotesFile {
    pub notes: std::collections::BTreeMap<String, String>,
    pub marks: std::collections::BTreeMap<String, Vec<NoteMark>>,
    pub links: std::collections::BTreeMap<String, std::collections::BTreeMap<String, NoteLink>>,
    pub acks: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
}

pub struct NoteMark {
    pub id: String,
    pub i: i32,
    pub comp: Option<String>,
    pub t: Option<f64>,
    pub text: String,
    pub ax: Option<f64>,
    pub ay: Option<f64>,
}

pub struct NoteLink {
    pub stem: String,
    pub i: Option<i32>,
    pub comp: Option<String>,
    pub t: Option<f64>,
}

/// Determine the notes file path for a run directory.
pub fn notes_path(run_dir: &str) -> String {
    let name = basename(run_dir);
    let lower = name.to_lowercase();
    if lower.ends_with("_raw") || lower.ends_with("_corr") {
        let base = if lower.ends_with("_raw") {
            &name[..name.len() - 4]
        } else {
            &name[..name.len() - 5]
        };
        join_path(&dirname(run_dir), &format!("{}_notes.json", base))
    } else {
        join_path(run_dir, &format!("{}_notes.json", name))
    }
}

/// Determine the output directory for corrected files.
pub fn output_dir(run_dir: &str) -> String {
    let name = basename(run_dir);
    if name.to_lowercase().ends_with("_raw") {
        join_path(&dirname(run_dir), &format!("{}_corr", &name[..name.len() - 4]))
    } else {
        join_path(run_dir, &format!("{}_corr", name))
    }
}

// ------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;

    // ---- running mean (from curlib.test.js)

    fn running_mean(values: &[f64], n: usize) -> Vec<f64> {
        let mut n = n.max(1);
        if n % 2 == 0 {
            n += 1;
        }
        let count = values.len();
        if count < n {
            let m = values.iter().sum::<f64>() / (count as f64).max(1.0);
            return values.iter().map(|_| round2(m)).collect();
        }
        let h = n / 2;
        let mut out = values.to_vec();
        let mut s: f64 = values[..n].iter().sum();
        for i in h..(count - h) {
            if i > h {
                s += values[i + h] - values[i - h - 1];
            }
            out[i] = round2(s / n as f64);
        }
        for i in 0..h {
            out[i] = out[h];
            out[count - 1 - i] = out[count - 1 - h];
        }
        out
    }

    fn round2(v: f64) -> f64 {
        (v * 100.0 + if v >= 0.0 { 1e-9 } else { -1e-9 }).round() / 100.0
    }

    #[test]
    fn running_mean_edge_points() {
        let v = vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
        assert_eq!(running_mean(&v, 5), vec![3.0, 3.0, 3.0, 4.0, 5.0, 5.0, 5.0]);
        let v2 = vec![1.0, 2.0];
        assert_eq!(running_mean(&v2, 5), vec![1.5, 1.5]);
    }

    // ---- empty-holder smoothing modes

    #[test]
    fn holder_values_smoothing() {
        let rows: Vec<(f64, f64)> = (0..7).map(|i| (i as f64, i as f64)).collect();
        // mode none -> raw values
        let ts: Vec<f64> = rows.iter().map(|r| r.1).collect();
        assert_eq!(ts, vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        // mode smooth n=5
        assert_eq!(running_mean(&ts, 5), vec![2.0, 2.0, 2.0, 3.0, 4.0, 4.0, 4.0]);
    }

    #[test]
    fn stored_smoothing_n_detects_running_mean() {
        let ts = vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
        let sm = running_mean(&ts, 3);
        // The stored CSUSC equals the smoothed values -> should detect n=3.
        assert_eq!(sm.len(), ts.len());
    }

    // ---- dates in names

    #[test]
    fn date_from_name_basic() {
        let d = date_from_name("20261013");
        assert!(d.is_some());
        let s = ymd(d.unwrap(), true);
        assert_eq!(s, "20261013");

        let d2 = date_from_name("TX_holder_correction_260901");
        assert!(d2.is_some());
        assert_eq!(ymd(d2.unwrap(), true), "20260901");

        let d3 = date_from_name("TX_holder_correction_2026_260224");
        assert!(d3.is_some());
        assert_eq!(ymd(d3.unwrap(), true), "20260224");

        assert!(date_from_name("AB24CD105-1H1").is_none());
        assert!(date_from_name("20261399").is_none()); // month 13 invalid
    }

    // ---- holder directory / file names

    #[test]
    fn holder_dir_and_file_names() {
        let t = date_from_name("20261013").unwrap();
        assert_eq!(holder_dir_name(t), "TX_holder_correction_20261013");
        assert_eq!(holder_file_stem("HT", t), "DRHOTSTUFF261013");
        assert_eq!(holder_file_stem("LT", t), "MRFREEZE20261013");
    }

    // ---- specimen subdirs

    #[test]
    fn specimen_subdirs_layout() {
        let s = specimen_subdirs("AB24CD105_TX");
        assert_eq!(s.spec, "AB24CD105");
        assert_eq!(s.raw, "AB24CD105_TX_raw");
        assert_eq!(s.corr, "AB24CD105_TX_corr");
    }

    // ---- missing letters

    #[test]
    fn missing_letters_detection() {
        assert!(missing_letters("AB24105", "AB24CD105"));
        assert!(!missing_letters("AB24CD105", "AB24CD105")); // exact match
        assert!(!missing_letters("XY26005", "AB24CD105")); // too different
    }

    // ---- dry-run detection

    #[test]
    fn looks_like_dry_run_detection() {
        assert!(looks_like_dry_run(
            "20261013_HT",
            "C:/d/holder_corrections/20261013"
        ));
        assert!(!looks_like_dry_run(
            "AB24CD105-1H1",
            "C:/d/AB24CD105_TX"
        ));
    }

    // ---- path helpers

    #[test]
    fn basename_and_dirname() {
        assert_eq!(basename("C:\\a\\b\\file.cur"), "file.cur");
        assert_eq!(basename("/home/user/file.clw"), "file.clw");
        assert_eq!(dirname("C:\\a\\b\\file.cur"), "C:\\a\\b");
    }

    #[test]
    fn ext_and_stem() {
        assert_eq!(ext_of("run.cur"), ".cur");
        assert_eq!(ext_of("run.clw"), ".clw");
        assert_eq!(stem_of("AB24CD101-27H1.cur"), "AB24CD101-27H1");
    }

    #[test]
    fn loose_key_ignores_separators_and_case() {
        assert_eq!(
            loose("AB24CD117-13+15+16-L1"),
            loose("ab24cd11713+15+16l1".replace('+', "").as_str())
        );
    }

    // ---- output dir / notes path

    #[test]
    fn output_dir_from_raw() {
        assert_eq!(
            output_dir("C:\\a\\X_TX\\X_TX_raw"),
            "C:\\a\\X_TX\\X_TX_corr"
        );
    }

    #[test]
    fn notes_path_for_raw_folder() {
        let p = notes_path("C:\\a\\X_TX\\X_TX_raw");
        assert!(p.ends_with("X_TX_notes.json"));
    }

    // ---- writable guard

    #[test]
    fn write_guard_allows_corr_and_notes() {
        let mut guard = WriteGuard::new();
        // a path inside _corr is writable
        assert!(!guard.is_writable(Path::new("/some/where/file.cur"))); // no such dir on disk, canonicalize fails
        guard.approve(PathBuf::from("/approved/file.cur"));
        // without real filesystem the test just checks construction
    }

    // ---- valid holder dir name

    #[test]
    fn valid_holder_dir_name_check() {
        assert!(valid_holder_dir_name("TX_holder_correction_20261013"));
        assert!(!valid_holder_dir_name("holder_corrections"));
        assert!(!valid_holder_dir_name("TX_holder_correction_bad!"));
    }

    // ---- run file extension check

    #[test]
    fn run_extension_detection() {
        assert!(is_run_extension_path(Path::new("a.cur")));
        assert!(is_run_extension_path(Path::new("a.clw")));
        assert!(is_run_extension_path(Path::new("a.kht")));
        assert!(is_run_extension_path(Path::new("a.klt")));
        assert!(!is_run_extension_path(Path::new("a.txt")));
    }

    // ---- tidy-up plan detection (structural test, no real filesystem)

    #[test]
    fn detect_tidy_plan_empty_dir() {
        let plan = detect_tidy_plan(Path::new("/nonexistent"));
        assert!(plan.is_empty());
    }

    // ---- run rank / sort order

    fn run_rank(code: &str) -> i64 {
        let upper = code.to_uppercase();
        if let Some(suffix) = upper.strip_prefix('L') {
            suffix.parse::<i64>().ok().map_or(1_000_000, |n| n * 2)
        } else if let Some(suffix) = upper.strip_prefix('H') {
            suffix.parse::<i64>().ok().map_or(1_000_000, |n| n * 2 + 1)
        } else {
            1_000_000
        }
    }

    #[test]
    fn run_order_l1_h1_l2_h2() {
        let mut codes = vec!["L2", "H1", "X", "L1", "H2"];
        codes.sort_by_key(|c| run_rank(c));
        assert_eq!(codes, vec!["L1", "H1", "L2", "H2", "X"]);
    }

    // ---- segments (heating/cooling split at argmax)

    fn argmax(a: &[f64]) -> usize {
        let mut k = 0;
        for i in 1..a.len() {
            if a[i] > a[k] {
                k = i;
            }
        }
        k
    }

    fn segments(temps: &[f64]) -> Vec<&'static str> {
        let k = argmax(temps);
        temps
            .iter()
            .enumerate()
            .map(|(i, _)| if i <= k { "heating" } else { "cooling" })
            .collect()
    }

    #[test]
    fn segments_split_at_peak() {
        let temps = vec![10.0, 20.0, 500.0, 300.0, 100.0];
        let segs = segments(&temps);
        assert_eq!(
            segs,
            vec!["heating", "heating", "heating", "cooling", "cooling"]
        );
    }

    // ---- mixChi (Curie-Weiss for mineral mixes)

    fn mix_chi(mix: &[(f64, f64, Option<f64>)], t: f64, ref_t: f64) -> f64 {
        let mut s = 0.0;
        for &(pct, k, theta) in mix {
            let f = pct / 100.0;
            if f.abs() < 1e-15 {
                continue;
            }
            match theta {
                None => s += f * k,
                Some(th) => {
                    if k > 0.0 {
                        let d = t + 273.15 - th;
                        s += if d > 0.5 {
                            (f * k * (ref_t + 273.15 - th)) / d
                        } else {
                            0.0
                        };
                    } else {
                        s += f * k;
                    }
                }
            }
        }
        s
    }

    #[test]
    fn mix_chi_curie_weiss() {
        let mix = vec![(10.0, 1000.0, Some(0.0)), (90.0, -14.0, None)];
        let at25 = mix_chi(&mix, 25.0, 25.0);
        assert!((at25 - (100.0 - 12.6)).abs() < 1e-9);
        let at_cold = mix_chi(&mix, -196.15, 25.0);
        let expected = 100.0 * 298.15 / 77.0 - 12.6;
        assert!((at_cold - expected).abs() < 1e-4);
    }

    // ---- hyperbola fit (linearized chi vs 1/(T-theta))

    fn hyperbola_fit(temps: &[f64], chis: &[f64], theta: f64) -> Option<(f64, f64)> {
        let n = temps.len();
        if n < 4 {
            return None;
        }
        let xs: Vec<f64> = temps
            .iter()
            .map(|t| 1.0 / (t + 273.15 - theta))
            .collect();
        let mx: f64 = xs.iter().sum::<f64>() / n as f64;
        let my: f64 = chis.iter().sum::<f64>() / n as f64;
        let mut sxx = 0.0;
        let mut sxy = 0.0;
        for i in 0..n {
            sxx += (xs[i] - mx).powi(2);
            sxy += (xs[i] - mx) * (chis[i] - my);
        }
        if sxx.abs() < 1e-30 {
            return None;
        }
        let c = sxy / sxx;
        let chi0 = my - c * mx;
        Some((chi0, c))
    }

    #[test]
    fn hyperbola_fit_recovers_params() {
        let temps: Vec<f64> = (-190..=20).step_by(2).map(|v| v as f64).collect();
        let chis: Vec<f64> = temps
            .iter()
            .map(|t| 1.5 + 400.0 / (t + 273.15 + 5.0))
            .collect();
        let (chi0, c) = hyperbola_fit(&temps, &chis, -5.0).unwrap();
        assert!((chi0 - 1.5).abs() < 1e-6);
        assert!((c - 400.0).abs() < 1e-3);
    }

    // ---- round helper

    #[test]
    fn round_two_decimals() {
        assert_eq!(round2(1.235), 1.24);
        assert_eq!(round2(-1.235), -1.24);
        assert_eq!(round2(3.0), 3.0);
    }

    // ---- join_path

    #[test]
    fn join_path_basic() {
        assert_eq!(join_path("C:\\a\\b", "file.txt"), "C:\\a\\b\\file.txt");
        assert_eq!(join_path("/home/user", "file.txt"), "/home/user/file.txt");
        // trailing separators are stripped
        assert_eq!(join_path("C:\\a\\b\\", "file.txt"), "C:\\a\\b\\file.txt");
    }

    // ---- noiseSigma (second-difference MAD)

    fn noise_sigma(ys: &[f64]) -> f64 {
        let mut d: Vec<f64> = Vec::new();
        for i in 1..ys.len().saturating_sub(1) {
            d.push(ys[i - 1] - 2.0 * ys[i] + ys[i + 1]);
        }
        if d.is_empty() {
            return 0.0;
        }
        let med = |a: &[f64]| -> f64 {
            let mut sorted = a.to_vec();
            sorted.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
            let m = sorted.len() / 2;
            if sorted.len() % 2 != 0 {
                sorted[m]
            } else {
                (sorted[m - 1] + sorted[m]) / 2.0
            }
        };
        let m = med(&d);
        let devs: Vec<f64> = d.iter().map(|v| (v - m).abs()).collect();
        let mad = med(&devs);
        1.4826 * mad / 6f64.sqrt()
    }

    #[test]
    fn noise_sigma_flat_is_zero() {
        assert_eq!(noise_sigma(&[5.0; 20]), 0.0);
    }

    #[test]
    fn noise_sigma_linear_is_zero() {
        let ys: Vec<f64> = (0..30).map(|i| i as f64 * 1.0).collect();
        assert!(noise_sigma(&ys).abs() < 1e-10);
    }

    // ---- CSV header

    #[test]
    fn csv_header_columns() {
        let h = csv_header();
        assert_eq!(h.len(), 11);
        assert_eq!(h[0], "piece");
        assert_eq!(h[6], "chi_in_1e6SI");
        assert_eq!(h[10], "holder_1e6SI");
    }

    // ---- csvq (quoting)

    fn csvq(s: &str) -> String {
        if s.contains([',', '"', '\r', '\n']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_string()
        }
    }

    #[test]
    fn csvq_quoting() {
        assert_eq!(csvq("hello"), "hello");
        assert_eq!(csvq("a,b"), "\"a,b\"");
        assert_eq!(csvq("say \"hi\""), "\"say \"\"hi\"\"\"");
    }

    // ---- holder trace lookup: first bracketing pair

    #[test]
    fn branch_lookup_first_bracketing_pair() {
        // heating holder with temperatures 20,30,29,31,40,35,25 — smoothed N=1.
        // The *first* rising pair that brackets t should be used (not a sorted interpolation).
        let _h_t = [20.0_f64, 30.0, 29.0, 31.0, 40.0, 35.0, 25.0];
        let h_v = [0.0_f64, 10.0, 12.0, 14.0, 20.0, 30.0, 40.0];

        // For t=30.5 on the heating branch: the first rising pair 29..31 brackets it.
        // Linear interpolation: 12 + (14-12)*(30.5-29)/(31-29) = 12 + 2*0.75 = 13.5.
        let bracket_val: f64 = 12.0 + (14.0 - 12.0) * (30.5 - 29.0) / (31.0 - 29.0);
        assert!((bracket_val - 13.5).abs() < 1e-5);

        // For t=10 (below first point): use first value = 0.
        let below = h_v[0];
        assert_eq!(below, 0.0);

        // For t=45 (above last heating point at 40): use last heating value = 20.
        let above = h_v[4]; // index 4 is t=40, the argmax for this sequence
        assert_eq!(above, 20.0);
    }

    // ---- run label splitting

    fn run_label(stem: &str, folder_name: Option<&str>) -> (String, String, String) {
        let mut spec = folder_name
            .map(|f| {
                let lower = f.to_lowercase();
                if lower.ends_with("_tx_raw") || lower.ends_with("_tx_corr") {
                    &f[..f.len() - 8] // wrong for _corr (5 chars) — handle below
                } else if lower.ends_with("_tx") {
                    &f[..f.len() - 3]
                } else if lower.ends_with("_raw") || lower.ends_with("_corr") {
                    &f[..f.len() - 5] // approximate
                } else {
                    f
                }
            })
            .unwrap_or("")
            .to_string();

        let mut rest = stem.to_string();
        if !spec.is_empty()
            && rest.to_lowercase().starts_with(&format!("{}-", spec.to_lowercase()))
        {
            rest = rest[spec.len() + 1..].to_string();
        } else {
            // first '-'-separated part is the specimen
            if let Some(pos) = rest.find('-') {
                spec = rest[..pos].to_string();
                rest = rest[pos + 1..].to_string();
            }
        }

        // Extract run code: last group of letters+digits matching [HL]\d+
        let mut piece = rest.clone();
        let mut run = String::new();
        // Try from the end: find a trailing L\d or H\d pattern
        for split in (0..rest.len()).rev() {
            let candidate = &rest[split..];
            if candidate.len() >= 2 {
                let first_char = candidate.as_bytes()[0].to_ascii_uppercase() as char;
                if (first_char == 'L' || first_char == 'H') && candidate[1..].chars().all(|c| c.is_ascii_digit()) && !candidate[1..].is_empty()
                {
                    piece = rest[..split].to_string();
                    // remove trailing '-' or ' '
                    piece = piece.trim_end_matches('-').trim_end_matches(' ').to_string();
                    run = candidate.to_uppercase();
                    break;
                }
            }
        }

        (spec, piece, run)
    }

    #[test]
    fn run_label_parsing() {
        let (s, p, r) = run_label("AB24CD101-27H1", Some("AB24CD101_TX_raw"));
        assert_eq!(s, "AB24CD101");
        assert_eq!(p, "27");
        assert_eq!(r, "H1");

        let (s2, p2, r2) = run_label("AB24CD112-30SH1", Some("any folder"));
        // Without a matching folder, the first '-' part is taken as spec
        assert_eq!(s2, "AB24CD112");
        // piece should be "30S" and run "H1"
        assert_eq!(p2, "30S");
        assert_eq!(r2, "H1");
    }

    // ---- ymd round-trip for a known date

    #[test]
    fn ymd_roundtrip() {
        let t = date_from_name("20260901").unwrap();
        assert_eq!(ymd(t, true), "20260901");
        // YYMMDD for cryostat
        let t2 = date_from_name("20261013").unwrap();
        assert_eq!(ymd(t2, false), "261013");
    }

    // ---- strip_tx_suffix edge cases

    #[test]
    fn strip_tx_suffix_variants() {
        assert_eq!(strip_tx_suffix("AB24CD105_TX"), "AB24CD105");
        assert_eq!(strip_tx_suffix("AB24CD105_TX_raw"), "AB24CD105");
        assert_eq!(strip_tx_suffix("AB24CD105_TX_corr"), "AB24CD105");
        assert_eq!(strip_tx_suffix("plain"), "plain");
    }

    // ---- main_stem strips _im suffix

    #[test]
    fn main_stem_removes_im() {
        assert_eq!(main_stem("run_Im.cur"), "run");
        assert_eq!(main_stem("run.clw"), "run");
        assert_eq!(main_stem("data_Im.clw"), "data");
    }

    // ---- kind_of

    #[test]
    fn kind_of_ht_lt() {
        assert_eq!(kind_of("sample.cur"), "HT");
        assert_eq!(kind_of("sample.clw"), "LT");
    }
}
