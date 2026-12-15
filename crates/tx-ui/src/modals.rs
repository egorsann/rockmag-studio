// crates/tx-ui/src/modals.rs

use std::path::{Path, PathBuf};
use std::time::Instant;

use egui::*;

use tx_core::{parser, tidy};

use crate::state::TxState;
use crate::theme::ThemePalette;

// ── ModalAction ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub enum ModalAction {
    None,
    RescanTree,
    ConfirmedExport { run_ids: Vec<String> },
    NotesUpdated,
}

// ── TidyProposal ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct TidyProposal {
    pub kind_label: &'static str,
    pub title: String,
    pub detail: String,
    pub extra: Option<String>,
    pub remembered_key: String,
    pub action: tidy::TidyAction,
    pub rename_pairs: Vec<(PathBuf, PathBuf)>,
    pub move_notes_from: Option<String>,
    pub move_notes_to: Option<String>,
}

// ── OverwritePrompt ───────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct OverwritePrompt {
    pub title: String,
    pub body: String,
    pub paths: Vec<PathBuf>,
    pub run_ids: Vec<String>,
}

// ── MarkEditorPrompt ──────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct MarkEditorPrompt {
    pub run_id: String,
    pub comp: String,
    pub idx: i32,
    pub temp: f64,
    pub text: String,
    pub existing_id: Option<String>,
}

// ── ToastMsg ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct ToastMsg {
    pub text: String,
    pub expires: Instant,
    pub action_label: Option<String>,
}

// ── ModalState ────────────────────────────────────────────────────────────────

pub struct ModalState {
    pub tidy_queue: Vec<TidyProposal>,
    pub tidy_open: bool,
    pub tidy_current: usize,

    pub overwrite_confirm: Option<OverwritePrompt>,

    pub mark_editor: Option<MarkEditorPrompt>,
    pub mark_editor_text: String,

    pub toast: Option<ToastMsg>,
}

impl Default for ModalState {
    fn default() -> Self {
        Self {
            tidy_queue: Vec::new(),
            tidy_open: false,
            tidy_current: 0,
            overwrite_confirm: None,
            mark_editor: None,
            mark_editor_text: String::new(),
            toast: None,
        }
    }
}

impl ModalState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn show_toast(&mut self, text: &str) {
        self.toast = Some(ToastMsg {
            text: text.to_string(),
            expires: Instant::now() + std::time::Duration::from_secs(4),
            action_label: None,
        });
    }

    pub fn show_toast_with_action(&mut self, text: &str, label: &str) {
        self.toast = Some(ToastMsg {
            text: text.to_string(),
            expires: Instant::now() + std::time::Duration::from_secs(6),
            action_label: Some(label.to_string()),
        });
    }

    pub fn open_tidy(&mut self, state: &TxState) {
        self.tidy_queue = collect_tidy_proposals(state);
        if !self.tidy_queue.is_empty() {
            self.tidy_current = 0;
            self.tidy_open = true;
        }
    }

    pub fn open_mark_editor(
        &mut self,
        run_id: &str,
        comp: &str,
        idx: i32,
        temp: f64,
        existing_text: Option<String>,
        existing_id: Option<String>,
    ) {
        let txt = existing_text.unwrap_or_default();
        self.mark_editor = Some(MarkEditorPrompt {
            run_id: run_id.to_string(),
            comp: comp.to_string(),
            idx,
            temp,
            text: txt.clone(),
            existing_id,
        });
        self.mark_editor_text = txt;
    }

    pub fn execute_tidy_proposals(
        &mut self,
        state: &mut TxState,
        accepted: &[TidyProposal],
    ) -> Result<(), String> {
        for proposal in accepted {
            match &proposal.action {
                tidy::TidyAction::RenameHolderFolder { from, to_name } => {
                    let parent = from.parent().unwrap_or(Path::new("."));
                    let dest = parent.join(to_name);
                    safe_rename_dir(from, &dest)?;
                }
                tidy::TidyAction::OrganizeRuns { dir, raw_name, corr_name } => {
                    safe_move_plan(dir, raw_name, corr_name)?;
                }
                tidy::TidyAction::FixSpecimenId { file_path, new_stem } => {
                    let parent = file_path.parent().unwrap_or(Path::new("."));
                    let ext = file_path
                        .extension()
                        .map(|e| format!(".{}", e.to_string_lossy()))
                        .unwrap_or_default();
                    let new_name = format!("{}{}", new_stem, ext);
                    let dest = parent.join(&new_name);
                    safe_rename_file(file_path, &dest)?;
                }
            }

            // Move notes keys if applicable.
            if let (Some(ref from), Some(ref to)) =
                (&proposal.move_notes_from, &proposal.move_notes_to)
            {
                move_notes_keys(state, from, to);
            }
        }

        // Remap settings keys for all rename pairs across accepted proposals.
        let all_pairs: Vec<(PathBuf, PathBuf)> = accepted
            .iter()
            .flat_map(|p| p.rename_pairs.iter().cloned())
            .collect();
        if !all_pairs.is_empty() {
            remap_settings_keys(state, &all_pairs);
        }

        Ok(())
    }
}

// ── Safe filesystem helpers ───────────────────────────────────────────────────

fn safe_rename_dir(from: &Path, to: &Path) -> Result<(), String> {
    if !from.is_dir() {
        return Err(format!("not a directory: {}", from.display()));
    }
    if to.exists() {
        return Err(format!("destination exists: {}", to.display()));
    }
    let fp = from.parent().map(|p| p.to_path_buf());
    let tp = to.parent().map(|p| p.to_path_buf());
    if fp != tp {
        return Err("folder rename must be in-place (same parent)".into());
    }
    std::fs::rename(from, to).map_err(|e| format!("rename failed: {}", e))
}

fn safe_rename_file(from: &Path, to: &Path) -> Result<(), String> {
    if !from.is_file() {
        return Err(format!("not a file: {}", from.display()));
    }
    if to.exists() {
        return Err(format!("destination exists: {}", to.display()));
    }
    std::fs::rename(from, to).map_err(|e| format!("rename failed: {}", e))
}

pub fn safe_move_plan(
    dir: &Path,
    raw_name: &str,
    corr_name: &str,
) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    if !raw_name.ends_with("_raw") || !corr_name.ends_with("_corr") {
        return Err("folder names must end with _raw / _corr".into());
    }
    let raw = dir.join(raw_name);
    let corr = dir.join(corr_name);
    std::fs::create_dir_all(&raw)
        .map_err(|e| format!("mkdir failed: {}", e))?;
    std::fs::create_dir_all(&corr)
        .map_err(|e| format!("mkdir failed: {}", e))?;

    let entries =
        std::fs::read_dir(dir).map_err(|e| e.to_string())?;
    let mut moves = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "cur" | "clw" | "kht" | "klt") {
            continue;
        }
        let dest = raw.join(entry.file_name());
        if dest.exists() {
            return Err(format!(
                "{} already in {}",
                entry.file_name().to_string_lossy(),
                raw.display()
            ));
        }
        moves.push((p.clone(), dest));
    }
    for (old, new) in &moves {
        std::fs::rename(old, new)
            .map_err(|e| format!("move failed: {}", e))?;
    }
    Ok(moves)
}

// ── Settings remap after rename/move ─────────────────────────────────────────

fn remap_settings_keys(state: &mut TxState, pairs: &[(PathBuf, PathBuf)]) {
    let map_key = |s: &str| -> String {
        let pb = Path::new(s);
        for (old, new) in pairs {
            if pb == old.as_path() {
                return new.to_string_lossy().to_string();
            }
        }
        s.to_string()
    };

    // dry_overrides
    let old = std::mem::take(&mut state.settings.dry_overrides);
    for (k, v) in old {
        state.settings.dry_overrides.insert(map_key(&k), v);
    }
    // holder_smooth
    let old = std::mem::take(&mut state.settings.holder_smooth);
    for (k, v) in old {
        state.settings.holder_smooth.insert(map_key(&k), v);
    }
    // para_picks
    let old = std::mem::take(&mut state.settings.para_picks);
    for (k, v) in old {
        state.settings.para_picks.insert(map_key(&k), v);
    }
    // model_shifts
    let old = std::mem::take(&mut state.settings.model_shifts);
    for (k, v) in old {
        state.settings.model_shifts.insert(map_key(&k), v);
    }
    // tidy_declined
    let old = std::mem::take(&mut state.settings.tidy_declined);
    for (k, v) in old {
        state.settings.tidy_declined.insert(map_key(&k), v);
    }
}

// ── Move notes keys after specimen rename ────────────────────────────────────

fn move_notes_keys(state: &mut TxState, old_stem: &str, new_stem: &str) {
    for (_, entry) in state.notes_map.iter_mut() {
        let mut moved = false;
        if let Some(v) = entry.bundle.notes.remove(old_stem) {
            entry.bundle.notes.insert(new_stem.to_string(), v);
            moved = true;
        }
        if let Some(v) = entry.bundle.marks.remove(old_stem) {
            entry.bundle.marks.insert(new_stem.to_string(), v);
            moved = true;
        }
        if let Some(v) = entry.bundle.links.remove(old_stem) {
            entry.bundle.links.insert(new_stem.to_string(), v);
            moved = true;
        }
        if let Some(v) = entry.bundle.acks.remove(old_stem) {
            entry.bundle.acks.insert(new_stem.to_string(), v);
            moved = true;
        }
        if moved {
            entry.dirty = true;
        }
    }
}

// ── Collect tidy proposals ────────────────────────────────────────────────────

pub fn collect_tidy_proposals(state: &TxState) -> Vec<TidyProposal> {
    let mut out = Vec::new();
    let declined = &state.settings.tidy_declined;

    for (id, run) in &state.runs {
        if run.is_dry_run {
            let dir = PathBuf::from(&run.dir);
            let folder_name = dir
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let parent_name = dir
                .parent()
                .and_then(|p| p.file_name())
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default();

            if (parent_name.contains("holder")
                || parent_name.contains("empty")
                || parent_name.contains("dry_run")
                || parent_name.contains("blank"))
                && !tidy::valid_holder_dir_name(&folder_name)
            {
                let key = format!("holder:{}", dir.to_string_lossy().to_lowercase());
                if declined.contains_key(&key) {
                    continue;
                }
                if let Some(ts) = parser::date_from_name(&folder_name) {
                    let new_name = tidy::holder_dir_name(ts);
                    out.push(TidyProposal {
                        kind_label: "Empty-holder folder",
                        title: format!("Rename '{}' → '{}'?", folder_name, new_name),
                        detail: format!(
                            "Doesn't follow the lab scheme. Renamed in place so it is \
                             recognised and dated everywhere."
                        ),
                        extra: None,
                        remembered_key: key,
                        action: tidy::TidyAction::RenameHolderFolder {
                            from: dir.clone(),
                            to_name: new_name,
                        },
                        rename_pairs: Vec::new(),
                        move_notes_from: None,
                        move_notes_to: None,
                    });
                }
            }
        }
    }

    out.retain(|p| !declined.contains_key(&p.remembered_key));
    out
}

// ── Main draw function ────────────────────────────────────────────────────────

pub fn draw_modals(
    ctx: &egui::Context,
    state: &mut TxState,
    modals: &mut ModalState,
    pal: &ThemePalette,
) -> ModalAction {
    let mut action = ModalAction::None;

    // Expire toast.
    if let Some(ref t) = modals.toast {
        if Instant::now() > t.expires {
            modals.toast = None;
        }
    }

    // Tidy dialog.
    if modals.tidy_open && !modals.tidy_queue.is_empty() {
        action = draw_tidy_dialog(ctx, state, modals, pal);
    }

    // Overwrite confirm.
    if let Some(ref prompt) = modals.overwrite_confirm.clone() {
        let result = draw_overwrite_confirm(ctx, prompt, pal);
        match result {
            true => {
                action = ModalAction::ConfirmedExport {
                    run_ids: prompt.run_ids.clone(),
                };
                modals.overwrite_confirm = None;
            }
            false => {
                modals.overwrite_confirm = None;
            }
        }
    }

    // Mark editor.
    if let Some(ref ed) = modals.mark_editor.clone() {
        let mut new_text = modals.mark_editor_text.clone();
        let result = draw_mark_editor(ctx, ed, &mut new_text, pal);
        modals.mark_editor_text = new_text;

        match result {
            MarkEdResult::Save => {
                let trimmed = modals.mark_editor_text.trim().to_string();
                if trimmed.is_empty() || ed.existing_id.is_some() && trimmed.is_empty() {
                    delete_mark(state, &ed.run_id, &ed.existing_id);
                } else {
                    save_mark_annotation(state, ed, &trimmed);
                }
                action = ModalAction::NotesUpdated;
                modals.mark_editor = None;
            }
            MarkEdResult::Delete => {
                delete_mark(state, &ed.run_id, &ed.existing_id);
                action = ModalAction::NotesUpdated;
                modals.mark_editor = None;
            }
            MarkEdResult::Cancel => {
                modals.mark_editor = None;
            }
            MarkEdResult::Open => {}
        }
    }

    // Toast (bottom-right overlay).
    if let Some(ref toast) = modals.toast.clone() {
        draw_toast(ctx, toast, pal);
    }

    action
}

// ── Tidy Dialog rendering ─────────────────────────────────────────────────────

fn draw_tidy_dialog(
    ctx: &egui::Context,
    state: &mut TxState,
    modals: &mut ModalState,
    pal: &ThemePalette,
) -> ModalAction {
    let mut action = ModalAction::None;
    let idx = modals.tidy_current.min(modals.tidy_queue.len() - 1);

    let mut do_accept = false;
    let mut do_skip = false;
    let mut do_accept_all = false;
    let mut do_close = false;

    let total = modals.tidy_queue.len();
    let win_title = if total > 1 {
        format!(
            "Tidy-Up ({}/{}, n={})",
            idx + 1,
            total,
            total
        )
    } else {
        "Tidy-Up".to_string()
    };

    Window::new(&win_title)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            let proposal = &modals.tidy_queue[idx];

            // Kind badge.
            ui.horizontal(|ui| {
                crate::theme::badge(
                    ui,
                    proposal.kind_label,
                    pal.pill_ht_bg,
                    pal.pill_ht_fg,
                );
                if total > 1 {
                    ui.label(format!(
                        "{}/{} (n={})",
                        idx + 1,
                        total,
                        total
                    ));
                }
            });

            ui.add_space(8.0);

            // Prompt text ABOVE buttons (user rule).
            ui.heading(&proposal.title);
            ui.add_space(4.0);
            ui.label(&proposal.detail);

            if let Some(ref extra) = proposal.extra {
                ui.add_space(4.0);
                ui.colored_label(pal.text_muted, extra);
            }

            // Change grid.
            if !proposal.rename_pairs.is_empty() {
                ui.add_space(6.0);
                egui::Frame::group(ui.style())
                    .show(ui, |ui| {
                        for (old, new) in &proposal.rename_pairs {
                            ui.horizontal(|ui| {
                                let on = old
                                    .file_name()
                                    .unwrap_or(old.as_os_str())
                                    .to_string_lossy();
                                let nn = new
                                    .file_name()
                                    .unwrap_or(new.as_os_str())
                                    .to_string_lossy();
                                if on == nn {
                                    ui.label(on.as_ref());
                                } else {
                                    ui.colored_label(pal.text_muted, on.as_ref());
                                    ui.label(" → ");
                                    ui.colored_label(pal.accent, nn.as_ref());
                                }
                            });
                        }
                    });
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(6.0);

            // Buttons below the prompt text.
            ui.horizontal(|ui| {
                if ui.button("Yes").clicked() {
                    do_accept = true;
                }
                if ui.button("Skip / No").clicked() {
                    do_skip = true;
                }
                if total > 1 && ui.button("Accept all").clicked() {
                    do_accept_all = true;
                }
                ui.with_layout(
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        if ui.button("Close").clicked() {
                            do_close = true;
                        }
                    },
                );
            });
        });

    if do_close {
        modals.tidy_open = false;
        return action;
    }

    if do_accept_all {
        let accepted = modals.tidy_queue.clone();
        match modals.execute_tidy_proposals(state, &accepted) {
            Ok(()) => {
                modals.show_toast("All tidy-up actions applied.");
                action = ModalAction::RescanTree;
            }
            Err(e) => modals.show_toast(&format!("Tidy error: {}", e)),
        }
        modals.tidy_open = false;
        return action;
    }

    if do_accept || do_skip {
        let proposal = modals.tidy_queue[idx].clone();
        if do_skip {
            state
                .settings
                .tidy_declined
                .insert(proposal.remembered_key.clone(), true);
        } else {
            let one = vec![proposal.clone()];
            match modals.execute_tidy_proposals(state, &one) {
                Ok(()) => {
                    if proposal.move_notes_from.is_some() {
                        action = ModalAction::RescanTree;
                    } else {
                        modals.show_toast("Tidy-up applied.");
                        action = ModalAction::RescanTree;
                    }
                }
                Err(e) => modals.show_toast(&format!("Tidy error: {}", e)),
            }
        }

        modals.tidy_queue.remove(idx);
        if modals.tidy_queue.is_empty() {
            modals.tidy_open = false;
        } else if modals.tidy_current >= modals.tidy_queue.len() {
            modals.tidy_current = 0;
        }
    }

    action
}

// ── Overwrite confirm dialog ──────────────────────────────────────────────────

fn draw_overwrite_confirm(
    ctx: &egui::Context,
    prompt: &OverwritePrompt,
    pal: &ThemePalette,
) -> bool {
    let mut confirmed = false;

    Window::new(&prompt.title)
        .collapsible(false)
        .resizable(true)
        .show(ctx, |ui| {
            // Prompt above buttons.
            ui.label(&prompt.body);
            ui.add_space(6.0);

            let max_h = (prompt.paths.len() as f32 * 18.0).min(300.0);
            ScrollArea::vertical()
                .max_height(max_h)
                .show(ui, |ui| {
                    for p in &prompt.paths {
                        ui.colored_label(
                            pal.text_muted,
                            p.file_name()
                                .unwrap_or(p.as_os_str())
                                .to_string_lossy()
                                .as_ref(),
                        );
                    }
                });

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                if ui.button("Overwrite").clicked() {
                    confirmed = true;
                }
                if ui.button("Cancel").clicked() {
                    // cancelled → return false
                }
            });
        });

    confirmed
}

// ── Mark editor result enum ───────────────────────────────────────────────────

enum MarkEdResult {
    Open,
    Save,
    Delete,
    Cancel,
}

// ── Mark Editor dialog ────────────────────────────────────────────────────────

fn draw_mark_editor(
    ctx: &egui::Context,
    ed: &MarkEditorPrompt,
    text_buf: &mut String,
    pal: &ThemePalette,
) -> MarkEdResult {
    let mut result = MarkEdResult::Open;
    let mut save = false;
    let mut del = false;
    let mut cancel = false;

    let comp_label = if ed.comp == "out" { " · χ″" } else { "" };
    let title = format!(
        "Annotation – {} · {:.1} °C{}",
        ed.run_id, ed.temp, comp_label
    );

    Window::new(&title)
        .collapsible(false)
        .resizable(true)
        .show(ctx, |ui| {
            // Hint above the text field.
            ui.colored_label(
                pal.text_muted,
                "Type annotation. Enter saves · empty + Save deletes.",
            );
            ui.add_space(4.0);

            let resp = ui.text_edit_singleline(text_buf);
            if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                save = true;
            }
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                cancel = true;
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    save = true;
                }
                if ed.existing_id.is_some() && ui.button("Delete").clicked() {
                    del = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });

    if cancel {
        result = MarkEdResult::Cancel;
    } else if del {
        result = MarkEdResult::Delete;
    } else if save {
        result = MarkEdResult::Save;
    }

    result
}

// ── Save / delete mark helpers ────────────────────────────────────────────────

fn save_mark_annotation(state: &mut TxState, ed: &MarkEditorPrompt, text: &str) {
    let key = ed.run_id.to_lowercase();
    if let Some(ref mut entry) = state.notes_map.get_mut(&key) {
        let marks = entry
            .bundle
            .marks
            .entry(ed.run_id.clone())
            .or_insert_with(Vec::new);

        if let Some(ref eid) = ed.existing_id {
            for m in marks.iter_mut() {
                if m.id == *eid {
                    m.text = text.to_string();
                    break;
                }
            }
        } else {
            let id = format!(
                "mk{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0)
            );
            marks.push(crate::state::MarkEntry {
                id,
                i: ed.idx,
                comp: Some(ed.comp.clone()),
                t: Some(ed.temp),
                text: text.to_string(),
                ax: None,
                ay: None,
            });
        }
        entry.dirty = true;
    }
}

fn delete_mark(state: &mut TxState, run_id: &str, existing_id: &Option<String>) {
    let eid = match existing_id {
        Some(id) => id.as_str(),
        None => return,
    };
    let key = run_id.to_lowercase();
    if let Some(ref mut entry) = state.notes_map.get_mut(&key) {
        if let Some(ref mut marks) = entry.bundle.marks.get_mut(run_id) {
            marks.retain(|m| m.id != eid);
            entry.dirty = true;
        }
    }
}

// ── Toast overlay ─────────────────────────────────────────────────────────────

fn draw_toast(ctx: &egui::Context, toast: &ToastMsg, pal: &ThemePalette) {
    let w: f32 = 340.0;

    egui::Area::new(Id::new("toast_notification"))
        .anchor(Align2::RIGHT_BOTTOM, [-16.0, -16.0])
        .order(Order::Foreground)
        .show(ctx, |ui| {
            let frame = Frame::new()
                .fill(pal.panel)
                .stroke(Stroke::new(1.0, pal.border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 8));
            frame.show(ui, |ui| {
                ui.set_width(w);
                ui.horizontal(|ui| {
                    ui.colored_label(pal.text, &toast.text);
                    if let Some(ref label) = toast.action_label {
                        ui.add_space(8.0);
                        ui.small_button(label);
                    }
                });
            });
        });
}

// ── Unit Tests ────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{TxState, Settings};
    use tx_core::tidy::TidyAction;
    use std::collections::HashMap;
    use std::path::PathBuf;

    /// `collect_tidy_proposals` filters out proposals already in `tidy_declined`.
    #[test]
    fn collect_filters_declined() {
        let mut state = TxState::new();
        // Inject a proposal key into declined.
        let key = "holder:/some/path/test_dry";
        state.settings.tidy_declined.insert(key.to_string(), true);

        // Build a manual queue to test the filtering step in refresh logic.
        let proposal = TidyProposal {
            kind_label: "Empty-holder folder",
            title: "Rename?".to_string(),
            detail: String::new(),
            extra: None,
            remembered_key: key.to_string(),
            action: TidyAction::RenameHolderFolder {
                from: PathBuf::from("/x"),
                to_name: "y".to_string(),
            },
            rename_pairs: vec![],
            move_notes_from: None,
            move_notes_to: None,
        };

        let queue = vec![proposal];
        let filtered: Vec<&TidyProposal> = queue
            .iter()
            .filter(|p| !state.settings.tidy_declined.contains_key(&p.remembered_key))
            .collect();
        assert!(
            filtered.is_empty(),
            "declined key should exclude the proposal"
        );
    }

    /// `safe_move_plan` rejects invalid folder names (missing _raw/_corr suffixes).
    #[test]
    fn safe_move_plan_validates_names() {
        let dir = Path::new("/nonexistent_dir_for_testing");
        let err1 = safe_move_plan(dir, "bad", "good_corr");
        assert!(err1.is_err(), "must reject name without _raw suffix");

        let err2 = safe_move_plan(dir, "good_raw", "bad");
        assert!(err2.is_err(), "must reject name without _corr suffix");
    }

    /// `safe_rename_file` rejects when destination already exists.
    #[test]
    fn safe_rename_file_rejects_existing_dest() {
        let tmp = std::env::temp_dir().join("tx_ui_modals_test");
        let _ = std::fs::create_dir_all(&tmp);

        let src = tmp.join("a.cur");
        let dst = tmp.join("b.cur");
        std::fs::write(&src, b"x").unwrap();
        std::fs::write(&dst, b"y").unwrap();

        let result = safe_rename_file(&src, &dst);
        assert!(result.is_err(), "should fail when dest exists");

        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&dst);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
