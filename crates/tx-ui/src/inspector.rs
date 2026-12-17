// crates/tx-ui/src/inspector.rs
// crates/tx-ui/src/inspector.rs
use std::collections::HashMap;
use std::path::PathBuf;

use egui::{vec2, Color32, CornerRadius, Context, Margin, RichText, Stroke, Ui};

use crate::state::*;
use crate::theme::*;
use tx_core::holder::SmoothingMode;
use tx_core::parser::{CurvePoint, RunLabelResult};
use tx_core::physics;
use tx_core::tidy;

// ── InspectorAction ───────────────────────────────────────────────────────
#[derive(Debug, Clone, PartialEq)]
pub enum InspectorAction {
    None,
    JumpToRange(f64, f64),
    JumpToTemp(f64),
    StartLink(String),
    SelectRun(String),
    OpenFolder(PathBuf),
    ExportRuns { run_ids: Vec<String>, confirmed: bool },
    ConfirmOverwrite { run_ids: Vec<String>, targets: Vec<PathBuf> },
}

// ── Constants ─────────────────────────────────────────────────────────────
const NOTE_TAGS: &[&str] = &[
    "paramagnetic", "magnetite", "hematite", "pyrrhotite",
    "goethite", "pyrite", "siderite",
    "Verwey", "Morin", "Besnus", "Hopkinson",
    "alteration", "check",
];

const DAY_MS: f64 = 86_400_000.0;

// ── Helpers ───────────────────────────────────────────────────────────────
fn section_title(ui: &mut Ui, title: &str) {
    let pal = palette(ui.style().visuals.dark_mode);
    ui.add_space(4.0);
    ui.label(
        RichText::new(title)
            .size(11.0)
            .strong()
            .color(pal.text_muted),
    );
}

/// Info notes collected while the card body is built, listed together at the bottom in one
/// small-font block instead of callout cards scattered through the flow (user report).
/// Diagnostic probe for the shell tests: (glyph rect, title rect, hovered?, clicked?) of the last frame.
static CORR_GLYPH_PROBE: std::sync::Mutex<Option<(egui::Rect, egui::Rect, bool, bool, bool)>> =
    std::sync::Mutex::new(None);

pub fn corr_glyph_probe() -> Option<(egui::Rect, egui::Rect, bool, bool, bool)> {
    CORR_GLYPH_PROBE.lock().unwrap().clone()
}

fn render_notes(ui: &mut Ui, notes: &[(String, String)]) {
    if notes.is_empty() {
        return;
    }
    let dark = ui.style().visuals.dark_mode;
    let pal = palette(dark);
    ui.add_space(6.0);
    ui.separator();
    for (kind, text) in notes {
        let fg = match kind.as_str() {
            "ok" => pal.ok_fg,
            "warn" => pal.warn_fg,
            _ => pal.text_muted,
        };
        ui.horizontal(|ui| {
            let icon = crate::info_icon::info_icon_texture(ui.ctx(), dark);
            ui.add(
                egui::Image::from_texture(&icon)
                    .fit_to_exact_size(egui::vec2(10.0, 10.0))
                    .sense(egui::Sense::hover()),
            );
            ui.label(RichText::new(text).size(10.0).color(fg));
        });
    }
}


#[allow(dead_code)]
fn soft_notice_with_ok(
    ui: &mut Ui,
    text: &str,
    acked: bool,
) -> bool {
    let mut result = acked;
    let pal = palette(ui.style().visuals.dark_mode);
    egui::Frame::group(ui.style())
        .fill(if acked { pal.panel } else { pal.warn_bg })
        .inner_margin(Margin::same(6))
        .corner_radius(CornerRadius::same(4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.colored_label(pal.warn_fg, "⚠");
                ui.label(RichText::new(text).color(if acked { pal.text_muted } else { pal.warn_fg }).size(12.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let lbl = if acked { "OK ✓" } else { "[OK]" };
                    let resp = ui.button(RichText::new(lbl).size(11.0));
                    if resp.clicked() { result = !acked; }
                });
            });
        })
        .inner;
    result
}

fn kv_table<K: AsRef<str>>(ui: &mut Ui, rows: &[(K, String)]) {
    egui::Grid::new(ui.scope_id().with("kv_table"))
        .num_columns(2)
        .min_col_width(142.0)
        .spacing([12.0, 4.0])
        .show(ui, |ui| {
            for (k, v) in rows {
                ui.add(egui::Label::new(RichText::new(k.as_ref()).color(ui.visuals().weak_text_color()).size(11.5)).extend());
                ui.add(egui::Label::new(RichText::new(v).size(11.5)).wrap());
                ui.end_row();
            }
        });
}

// ── Public entry point ────────────────────────────────────────────────────
pub fn render_inspector(
    _ctx: &Context,
    ui: &mut Ui,
    state: &mut TxState,
) -> InspectorAction {
    let pal = palette(is_dark(state, ui.style().visuals.dark_mode));

    if state.selected_ids.is_empty() {
        ui.label(RichText::new("No run selected").color(pal.text_muted));
        return InspectorAction::None;
    }

    // The whole inspector body lives in a vertical scroll area so the right
    // panel scrolls smoothly and never snaps/expands horizontally to wide
    // widgets.
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let w = ui.available_width();
            ui.set_width(w);
            ui.set_max_width(w);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);

            if state.selected_ids.len() > 1 {
                return render_selection_card(ui, state, &pal);
            }

            let id = state.selected_ids[0].clone();
            let Some(run) = state.runs.get(&id).cloned() else {
                ui.label(RichText::new("Run not found").color(pal.text_muted));
                return InspectorAction::None;
            };

            render_single_run(ui, state, &run, &pal)
        })
        .inner
}

fn is_dark(state: &TxState, ui_dark: bool) -> bool {
    match state.settings.theme {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::System => ui_dark,
    }
}

// ── Single-run dispatcher ────────────────────────────────────────────────
fn render_single_run(
    ui: &mut Ui,
    state: &mut TxState,
    run: &RunItem,
    pal: &ThemePalette,
) -> InspectorAction {
    let mut action = InspectorAction::None;

    if run.is_dry_run {
        let a = dry_card(ui, state, run, pal);
        if a != InspectorAction::None { action = a; }
    } else {
        let a = correction_card(ui, state, run, pal);
        if a != InspectorAction::None { action = a; }
    }

    if !run.is_output && action == InspectorAction::None {
        let rid = run.id.clone();
        let a = notes_card(ui, state, &rid, run, pal);
        if a != InspectorAction::None { action = a; }
    }

    if state.settings.para_enabled && !run.is_dry_run {
        let rid = run.id.clone();
        let a = para_card(ui, state, &rid, run, pal);
        if matches!(a, InspectorAction::JumpToRange(..) | InspectorAction::JumpToTemp(_)) {
            action = a;
        } else if action == InspectorAction::None && a != InspectorAction::None {
            action = a;
        }
    }

    let a = run_info_card(ui, state, run, pal);
    if matches!(a, InspectorAction::SelectRun(_)) || matches!(a, InspectorAction::OpenFolder(_)) {
        action = a;
    }

    if !run.is_dry_run && !run.is_output {
        let rid = run.id.clone();
        let a = export_card(ui, state, &[rid], pal);
        if matches!(a, InspectorAction::ExportRuns { .. } | InspectorAction::ConfirmOverwrite { .. }) {
            action = a;
        }
    }

    action
}

// ═══════════════════════════════════════════════════════════════════════════
// DRY-RUN (EMPTY HOLDER) CARD
// ═══════════════════════════════════════════════════════════════════════════
fn dry_card(
    ui: &mut Ui,
    state: &mut TxState,
    run: &RunItem,
    _pal: &ThemePalette,
) -> InspectorAction {
    let mut action = InspectorAction::None;

    egui::Frame::group(ui.style())
        .inner_margin(Margin::same(8))
        .corner_radius(CornerRadius::same(6))
        .show(ui, |ui| {
            // Header: "EMPTY HOLDER" + badge
            ui.horizontal(|ui| {
                section_title(ui, "EMPTY HOLDER");
                let pal2 = _pal;
                badge_responsive(
                    ui,
                    if run.is_dry_run { "AUTO-DETECTED" } else { "MARKED BY YOU" },
                    pal2.pill_empty_bg,
                    pal2.pill_empty_fg,
                );
            });

            ui.label(RichText::new(
                if run.kind_label == "HT" {
                    "Empty furnace measurement. Smoothed and subtracted from high-T runs."
                } else {
                    "Empty cryostat measurement. Smoothed and subtracted from low-T runs."
                }
            ).color(_pal.text_muted).size(12.0));

            ui.add_space(6.0);

            // Segmented smoothing control for this holder
            let rid = run.id.clone();
            let smooth_a = segmented_smoothing(ui, state, &rid, &run.curve.rows, false);
            if smooth_a != InspectorAction::None { action = smooth_a; }

            // Stored-smoothing info
            let has_stored = tx_core::holder::has_stored_smoothing(&run.curve.rows);
            let current_smooth = state.smooth_for(&rid);
            if matches!(current_smooth, SmoothingMode::Stored) && has_stored {
                let sn = tx_core::holder::stored_smoothing_n(&run.curve.rows);
                render_notes(ui, &[(
                    "ok".to_string(),
                    format!("Using the smoothing stored in the file – a running mean of {} points.", sn.max(1)),
                )]);
            }

            // List of runs this holder corrects
            ui.add_space(8.0);
            let used = state.holder_used_by(&rid);
            if used.is_empty() {
                ui.label(RichText::new("Not the closest empty holder for any run.").color(_pal.text_muted).size(12.0));
            } else {
                section_title(ui, &format!("CORRECTS {} RUN(S) (n={})", used.len(), used.len()));
                for u in used.iter().take(12) {
                    let uid = u.id.clone();
                    if ui.link(&u.stem).clicked() {
                        action = InspectorAction::SelectRun(uid);
                    }
                }
                if used.len() > 12 {
                    ui.label(format!("… and {} more", used.len() - 12));
                }
            }
        })
        .inner;

    action
}

// ═══════════════════════════════════════════════════════════════════════════
// CORRECTION CARD (collapsible)
// ═══════════════════════════════════════════════════════════════════════════
fn correction_card(
    ui: &mut Ui,
    state: &mut TxState,
    run: &RunItem,
    pal: &ThemePalette,
) -> InspectorAction {
    let mut action = InspectorAction::None;

    // Gather summary info before building the card
    let cands: Vec<DryRunInfo> = state
        .dry_run_list
        .iter()
        .filter(|d| d.curve.rows.len() > 0 && d.kind_label == run.kind_label)
        .cloned()
        .collect();

    // Clone the paired dry-run info so `state` is free again for mutable
    // access (e.g. toggling the correction card) while the card body runs.
    let pair_info = state.pair_dry(&run.id).map(|(d, auto)| (d.clone(), auto));
    let corr_ref = state.cached_correction(&run.id).map(|c| CorrectedSummary {
        holder_tmin: c.cin.holder_tmin,
        holder_tmax: c.cin.holder_tmax,
        cold_count: c.cin.cold_count,
        warm_count: c.cin.warm_count,
        compare_mean: c.cin.compare_mean,
        has_cout: c.cout.is_some(),
    });

    // Compute summary text and status
    let (_status_icon, summary) = if cands.is_empty() {
        ("⚠", "No empty-holder run found – uncorrected".to_string())
    } else if let Some(ref pi) = pair_info {
        let stem = tidy::stem_of(&pi.0.main_path);
        let gap_txt = match (run.timestamp_ms, pi.0.timestamp_ms) {
            (Some(rt), Some(dt)) => {
                let d = ((dt - rt).abs() as f64 / DAY_MS).round() as i32;
                if d == 0 { "same day".to_string() }
                else { format!("{} d {}", d, if dt > rt { "later" } else { "earlier" }) }
            }
            _ => "date unknown".to_string(),
        };
        let smooth_txt = match state.smooth_for(&pi.0.id) {
            SmoothingMode::None => "not smoothed".to_string(),
            SmoothingMode::Stored => "smoothing from file".to_string(),
            SmoothingMode::Smooth(n) => format!("mean of {}", n),
        };
        let auto_txt = if pi.1 { "" } else { " · chosen by hand" };
        ("✓", format!("{} · {} · {}{}", stem, gap_txt, smooth_txt, auto_txt))
    } else {
        ("ℹ", "Uncorrected".to_string())
    };

    let status_kind = if cands.is_empty() || pair_info.as_ref().map(|p| !p.1).unwrap_or(false) {
        "warn"
    } else if let Some(ref cs) = corr_ref {
        if cs.cold_count + cs.warm_count > 0 || cs.compare_mean.map(|m| m > 0.5).unwrap_or(false) { "soft" } else { "ok" }
    } else { "soft" };

    // The glyph beside the card title says what the status means, not just that something does:
    // which run was matched, how the match was made, and where to look when it needs attention.
    // It opens this menu on click - hover-only left the user clicking a dead circle twice over.
    let header_tip = match status_kind {
        "ok" => format!("Corrected against a matched empty-holder run — {summary}. Open the card for the numbers."),
        "warn" => format!("{summary}. Match an empty-holder run in the card below to correct this curve."),
        _ if summary.starts_with('✓') => {
            format!("Matched automatically — {summary}. The constraint is weak; check the card before trusting it.")
        }
        _ => format!("{summary}. Store a correction in the card once an empty-holder run is measured."),
    };
    let detail_lines: Vec<String> = {
        let mut v = vec![format!("** {}", summary), String::new(), header_tip.clone()];
        if let Some(ref cs) = corr_ref {
            v.push(format!(
                "Holder window matched: {:.1} … {:.1} °C",
                cs.holder_tmin, cs.holder_tmax
            ));
            v.push(format!("Steps matched cold / warm: {} / {}", cs.cold_count, cs.warm_count));
            if let Some(m) = cs.compare_mean {
                v.push(format!("Mean ratio (corrected ÷ raw): {:.3}", m));
            }
            v.push(if cs.has_cout {
                "A corrected curve is stored for this run.".to_string()
            } else {
                "No corrected curve stored yet - the card below can make one.".to_string()
            });
        }
        if let Some(ref pi) = pair_info {
            v.push(format!(
                "Pairing: {} ({}).",
                tidy::stem_of(&pi.0.main_path),
                if pi.1 { "automatic" } else { "chosen by hand" }
            ));
        }
        v.push(String::new());
        v.push("The controls for this run live in the card below.".to_string());
        v
    };

    // Shared menu body for the status glyph; defined out here because the glyph is painted after
    // the header toggle layer, outside the frame closure.
    let show_detail = |ui: &mut Ui| {
        for line in &detail_lines {
            if line.is_empty() {
                ui.separator();
            } else if let Some(rest) = line.strip_prefix("** ") {
                ui.strong(rest);
            } else {
                ui.label(line);
            }
        }
    };

    // Collapsible header. The whole-header click zone is split into two spans that skip the status
    // glyph's column and are interacted AFTER the contents: last in, topmost at hover/click - yet
    // the glyph keeps its own pixels because no span ever covers them.
    let is_open = state.corr_card_open;
    let mut glyph_rect: Option<egui::Rect> = None;
    let header_resp = egui::Frame::group(ui.style())
        .inner_margin(Margin::same(6))
        .corner_radius(CornerRadius::same(6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let chev = if is_open { "▼" } else { "▶" };
                let label = RichText::new(format!("{}  EMPTY-HOLDER CORRECTION", chev))
                    .size(11.0).strong().color(pal.text_muted);
                let title_r = ui.label(label);

                // Chromeless button right in the flow: the horizontal layout centres it on the
                // title row by construction, so it can never sag off the line again. Frameless
                // because the default menu-button chrome painted a box no other circled-i carries.
                let btn = match status_kind {
                    "ok" => ui.add(
                        egui::Button::new(RichText::new("✓").color(Color32::from_rgb(34, 139, 34)).strong())
                            .frame(false),
                    ),
                    "warn" => ui.add(
                        egui::Button::new(RichText::new("⚠").color(pal.warn_fg).strong()).frame(false),
                    ),
                    _ => {
                        let dark = ui.visuals().dark_mode;
                        let icon = crate::info_icon::info_icon_texture(ui.ctx(), dark);
                        ui.add(
                            egui::Button::image(
                                egui::Image::from_texture(&icon).fit_to_exact_size(egui::vec2(13.0, 13.0)),
                            )
                            .frame(false),
                        )
                    }
                };
                let resp = btn.on_hover_text(header_tip.clone());
                glyph_rect = Some(resp.rect);
                *CORR_GLYPH_PROBE.lock().unwrap() = Some((
                    resp.rect, title_r.rect, resp.hovered(), resp.clicked(), is_open,
                ));
                if resp.clicked() {
                    let _ = egui::Popup::menu(&resp).show(|ui| show_detail(ui));
                }
            });

            if !is_open {
                ui.label(RichText::new(&summary).color(pal.text_dim).size(11.0));
            }
        });
    // Toggle spans: everything in the header except the glyph's column.
    if let Some(g) = glyph_rect {
        let h = header_resp.response.rect;
        let spans = [
            egui::Rect::from_min_max(h.min, egui::pos2((g.min.x - 2.0).max(h.min.x), h.max.y)),
            egui::Rect::from_min_max(egui::pos2((g.max.x + 2.0).min(h.max.x), h.min.y), h.max),
        ];
        for (i, span) in spans.iter().enumerate() {
            if !span.is_positive() { continue; }
            let ti = ui
                .interact(
                    *span,
                    ui.scope_id().with(("corr_card_toggle", i)),
                    egui::Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if ti.clicked() {
                state.corr_card_open = !is_open;
            }
        }
    }

    if !state.corr_card_open { return action; }

    // ── Expanded body ────────────────────────────────────────────────
    egui::Frame::group(ui.style())
        .inner_margin(Margin::same(8))
        .corner_radius(CornerRadius::same(6))
        .show(ui, |ui| {
            let mut notes: Vec<(String, String)> = Vec::new();
            if cands.is_empty() {
                notes.push((
                    "warn".to_string(),
                    format!(
                        "No {} empty-holder run found. Put it in a 'holder' folder next to the data.",
                        if run.kind_label == "HT" { "high-T (.cur)" } else { "low-T (.clw)" }
                    ),
                ));
                render_notes(ui, &notes);
                return;
            }

            // Empty holder picker (ComboBox)
            let current_sel = state.settings.dry_pair_overrides.get(&run.id).cloned();
            let is_manual = current_sel.is_some() && current_sel.as_deref() != Some("none");
            let auto_label = pair_info.as_ref().and_then(|(d, _)| {
                if pair_info.as_ref().map(|(_, a)| *a).unwrap_or(false) {
                    Some(format!("Automatic — {}", tidy::stem_of(&d.main_path)))
                } else { None }
            });

            let combo_label = if is_manual {
                current_sel.as_ref()
                    .and_then(|id| cands.iter().find(|c| &c.id == id))
                    .map(|c| format!("{} (manual)", tidy::stem_of(&c.main_path)))
                    .unwrap_or_else(|| "Manual".to_string())
            } else {
                auto_label.unwrap_or_else(|| "Automatic".to_string())
            };

            let mut pick: Option<Option<String>> = None;
            egui::ComboBox::from_id_salt("corr_picker")
                .selected_text(&combo_label)
                .show_ui(ui, |ui| {
                    if ui.selectable_value(&mut current_sel.clone(), None, "Automatic pairing").changed() {
                        pick = Some(None);
                    }
                    for c in &cands {
                        let display = format!("{} · {}", tidy::stem_of(&c.main_path), fmt_date(c.timestamp_ms));
                        if ui.selectable_value(&mut current_sel.clone(), Some(c.id.clone()), display).changed() {
                            pick = Some(Some(c.id.clone()));
                        }
                    }
                });
            if let Some(p) = pick {
                let rid = run.id.clone();
                state.update_settings(|s| {
                    match p {
                        None => { s.dry_pair_overrides.remove(&rid); }
                        Some(v) => { s.dry_pair_overrides.insert(rid, v); }
                    }
                });
                state.invalidate_corrections();
            }

            // Pairing rule radio (only when auto)
            let is_auto_now = !state.settings.dry_pair_overrides.contains_key(&run.id);
            if is_auto_now {
                ui.add_space(4.0);
                ui.label(RichText::new("Automatic pairing:").color(pal.text_muted).size(11.0));
                ui.horizontal(|ui| {
                    let nearest = state.settings.pairing_rule != "preceding";
                    if ui.radio(nearest, "Nearest in time").changed() && !nearest {
                        state.update_settings(|s| s.pairing_rule = "nearest".to_string());
                        state.invalidate_corrections();
                    }
                    if ui.radio(!nearest, "Latest before the run").changed() && nearest {
                        state.update_settings(|s| s.pairing_rule = "preceding".to_string());
                        state.invalidate_corrections();
                    }
                });
            }

            // ── 3-way segmented smoothing bar ─────────────────────
            if let Some((ref dry, _)) = pair_info {
                let dry_id = dry.id.clone();
                let rows_copy = run.curve.rows.clone();
                let sa = segmented_smoothing(ui, state, &dry_id, &rows_copy, true);
                if sa != InspectorAction::None { action = sa; }

                // Smoothing info notice
                let smooth_now = state.smooth_for(&dry_id);
                match smooth_now {
                    SmoothingMode::Stored if tx_core::holder::has_stored_smoothing(&rows_copy) => {
                        let sn = tx_core::holder::stored_smoothing_n(&rows_copy);
                        notes.push((
                            "ok".to_string(),
                            format!("Using the smoothing stored in the file – a running mean of {} points.", sn.max(1)),
                        ));
                    }
                    SmoothingMode::None => {
                        notes.push((
                            "warn".to_string(),
                            "Not smoothed: noise goes straight into every corrected curve.".to_string(),
                        ));
                    }
                    SmoothingMode::Smooth(n) => {
                        if tx_core::holder::has_stored_smoothing(&rows_copy) {
                            let sn = tx_core::holder::stored_smoothing_n(&rows_copy);
                            notes.push((
                                "info".to_string(),
                                format!("The file stores smoothing (mean {}) – choose “From file” to use it.", sn.max(1)),
                            ));
                        } else {
                            notes.push((
                                "info".to_string(),
                                format!("Running mean of {} points before subtraction.", n),
                            ));
                        }
                    }
                    SmoothingMode::Stored => {
                        notes.push((
                            "info".to_string(),
                            "No smoothing stored in the file – falling back to a running mean of 5 points.".to_string(),
                        ));
                    }
                }
            }

            // ── Correction statistics ─────────────────────────────
            if let Some(ref pi) = pair_info {
                let (ref dry, is_auto) = pi;
                ui.add_space(6.0);

                let mut stats_rows: Vec<(String, String)> = Vec::new();
                stats_rows.push(("Empty holder measured".into(),
                    fmt_date(dry.timestamp_ms)));
                if let (Some(rt), Some(dt)) = (run.timestamp_ms, dry.timestamp_ms) {
                    let days = ((dt - rt).abs() as f64 / DAY_MS).round() as i64;
                    let gap_lbl = if days == 0 { "same day".into() }
                    else { format!("{} d {}", days.abs(), if dt > rt { "later" } else { "earlier" }) };
                    stats_rows.push(("Gap".into(), gap_lbl));
                }
                if let Some(ref cs) = corr_ref {
                    stats_rows.push(("Holder T range".into(),
                        format!("{:.1} … {:.1} °C", cs.holder_tmin, cs.holder_tmax)));
                    let im_txt = if cs.has_cout { "corrected".to_string() }
                    else if run.curve_im.is_some() { "empty holder has no _Im".to_string() }
                    else { "no _Im file".to_string() };
                    stats_rows.push(("Out-of-phase".into(), im_txt));
                }

                kv_table(ui, &stats_rows);

                // Points outside T range → soft notice with OK toggle
                if let Some(ref cs) = corr_ref {
                    let outside = cs.cold_count + cs.warm_count;
                    if outside > 0 && outside > 3 {
                        let ack_key = format!("range_{}", dry.id);
                        let was_acked = state.ack_of(&run.id, &ack_key).is_some();

                        egui::Frame::group(ui.style())
                            .fill(if was_acked { pal.panel } else { pal.warn_bg })
                            .inner_margin(Margin::same(6))
                            .corner_radius(CornerRadius::same(4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.colored_label(pal.warn_fg, "⚠");
                                    let txt = format!(
                                        "{} cold, {} warm pts outside holder T range (n={}). End value used.",
                                        cs.cold_count, cs.warm_count, outside
                                    );
                                    ui.label(RichText::new(txt).size(12.0));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let lbl = if was_acked { "OK ✓" } else { "[OK]" };
                                        if ui.button(RichText::new(lbl).size(11.0)).clicked() {
                                            let rid2 = run.id.clone();
                                            let ak = ack_key.clone();
                                            state.set_ack(&rid2, &ak, if was_acked { None } else { Some("yes") });
                                        }
                                    });
                                });
                            })
                            .inner;
                    }
                }

                // Stored-correction delta callout
                if let Some(ref cs) = corr_ref {
                    if let Some(mean) = cs.compare_mean {
                        let msg = if mean < 0.1 {
                            format!("Matches the correction stored in the file (mean |Δ| {:.3}, max ×10⁻⁶ SI).", mean)
                        } else {
                            format!(
                                "The file carries an older correction{}, {:.2} ×10⁻⁶ SI off on average. It is replaced.",
                                if !is_auto { "" } else { "" }, mean
                            )
                        };
                        notes.push((
                            if mean < 0.1 { "ok" } else { "info" }.to_string(),
                            msg,
                        ));
                    }
                }

                // Large gap warning
                if let (Some(rt), Some(dt)) = (run.timestamp_ms, dry.timestamp_ms) {
                    let days = ((dt - rt).abs() as f64 / DAY_MS).round() as f64;
                    if days > 30.0 {
                        notes.push((
                            "warn".to_string(),
                            format!(
                                "The empty holder was measured {:.0} days {} this run — the holder signal drifts.",
                                days, if dt > rt { "later" } else { "earlier" }
                            ),
                        ));
                    }
                }
            }

            render_notes(ui, &notes);
        })
        .inner;

    action
}

/// Summary data extracted from a correction to avoid borrow issues.
struct CorrectedSummary {
    holder_tmin: f32,
    holder_tmax: f32,
    cold_count: usize,
    warm_count: usize,
    compare_mean: Option<f64>,
    has_cout: bool,
}

// ═══════════════════════════════════════════════════════════════════════════
// SEGMENTED SMOOTHING CONTROL
// ═══════════════════════════════════════════════════════════════════════════
fn segmented_smoothing(
    ui: &mut Ui,
    state: &mut TxState,
    holder_id: &str,
    rows: &[CurvePoint],
    compact: bool,
) -> InspectorAction {
    let action = InspectorAction::None;

    let label = if compact {
        format!("Smoothing of {} before subtraction:", tidy::stem_of(holder_id))
    } else {
        "Smoothing before subtraction:".to_string()
    };
    let pal = palette(ui.style().visuals.dark_mode);
    ui.label(RichText::new(label).color(pal.text_muted).size(11.5));

    let has_stored = tx_core::holder::has_stored_smoothing(rows);
    let _stored_n = if has_stored { tx_core::holder::stored_smoothing_n(rows) } else { 0 };
    let current = state.smooth_for(holder_id);

    // Three pill-shaped buttons in a row with explicit contrast & 26 px minimum click target
    let pill_btn = |text: String, active: bool, enabled: bool| -> egui::Button<'static> {
        let (fill, fg, stroke) = if active {
            (pal.accent, pal.accent_text, Stroke::new(1.0, pal.accent))
        } else if enabled {
            (pal.surface, pal.text, Stroke::new(1.0, pal.border_strong))
        } else {
            (pal.panel, pal.text_dim, Stroke::new(1.0, pal.border))
        };
        egui::Button::new(RichText::new(text).size(12.0).color(fg))
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(13))
            .min_size(vec2(0.0, 26.0))
    };

    ui.horizontal_wrapped(|ui| {
        // Running mean
        let rm_active = matches!(current, SmoothingMode::Smooth(_));
        if ui.add(pill_btn("Running mean".into(), rm_active, true)).clicked() {
            let n = state.settings.smooth_n;
            state.set_holder_smooth(holder_id, SmoothChoice::RunningMean(n));
        }

        // From file
        let st_active = matches!(current, SmoothingMode::Stored);
        let st_lbl = format!("From file{}", if has_stored { "" } else { " (none)" });
        if ui.add_enabled(has_stored, pill_btn(st_lbl, st_active, has_stored)).clicked() {
            state.set_holder_smooth(holder_id, SmoothChoice::Stored);
        }

        // None
        let none_active = matches!(current, SmoothingMode::None);
        if ui.add(pill_btn("None".into(), none_active, true)).clicked() {
            state.set_holder_smooth(holder_id, SmoothChoice::None);
        }
    });

    // N stepper when running-mean is active
    if let SmoothingMode::Smooth(n) = current {
        if n > 0 {
            let mut sn = n as i64;
            ui.horizontal(|ui| {
                let minus_btn = egui::Button::new(RichText::new("−").size(13.0).color(pal.text))
                    .fill(pal.surface)
                    .stroke(Stroke::new(1.0, pal.border_strong))
                    .min_size(vec2(28.0, 26.0));
                if ui.add(minus_btn).clicked() && sn > 1 {
                    sn -= 2;
                    if sn < 1 { sn = 1; }
                    if sn % 2 == 0 { sn += 1; }
                    state.set_holder_smooth(holder_id, SmoothChoice::RunningMean(sn.max(1) as usize));
                }
                ui.add(egui::DragValue::new(&mut sn).range(1..=51));
                let plus_btn = egui::Button::new(RichText::new("+").size(13.0).color(pal.text))
                    .fill(pal.surface)
                    .stroke(Stroke::new(1.0, pal.border_strong))
                    .min_size(vec2(28.0, 26.0));
                if ui.add(plus_btn).clicked() && sn < 51 {
                    sn += 2;
                    if sn > 51 { sn = 51; }
                    if sn % 2 == 0 { sn += 1; }
                    state.set_holder_smooth(holder_id, SmoothChoice::RunningMean(sn.max(1) as usize));
                }
                ui.label(RichText::new("points").color(pal.text_dim).size(11.5));
            });
        }
    }

    // Noise warning
    let noise = tx_core::holder::noise_sigma(&rows.iter().map(|r| r.csusc).collect::<Vec<f32>>());
    if noise > 5.0 && !matches!(current, SmoothingMode::Smooth(_)) {
        ui.colored_label(
            pal.warn_fg,
            format!("High noise σ = {:.1} — smoothing recommended.", noise),
        );
    }

    action
}

// ═══════════════════════════════════════════════════════════════════════════
// NOTES CARD
// ═══════════════════════════════════════════════════════════════════════════
fn notes_card(
    ui: &mut Ui,
    state: &mut TxState,
    run_id: &str,
    run: &RunItem,
    pal: &ThemePalette,
) -> InspectorAction {
    let mut action = InspectorAction::None;
    let notes_key = tidy::notes_path(&run.dir).to_lowercase();

    egui::Frame::group(ui.style())
        .inner_margin(Margin::same(8))
        .corner_radius(CornerRadius::same(6))
        .show(ui, |ui| {
            // Header: NOTES + right-aligned specimen tag
            ui.horizontal(|ui| {
                section_title(ui, "NOTES");
                let tag = if !run.label.run.is_empty() {
                    format!("{} {}", run.label.piece, run.label.run)
                } else {
                    run.stem.clone()
                };
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(tag).color(pal.text_dim).size(11.0));
                });
            });

            // Foreign-notes amber banner
            if let Some(entry) = state.notes_map.get(&notes_key) {
                if entry.foreign {
                    render_notes(ui, &[(
                        "warn".to_string(),
                        format!(
                            "{} already exists and is not a TX Studio notes file — left unchanged.",
                            tidy::basename(&entry.path.display().to_string()),
                        ),
                    )]);
                }
            }

            // TextEdit for note text
            let current_text = state.note_text(run_id);
            let mut new_text = current_text.clone();
            let te = egui::TextEdit::multiline(&mut new_text)
                .hint_text("Classify this run, items separated by ;  e.g. paramagnetic; magnetite forms ≈ 400 °C")
                .desired_rows(2)
                .lock_focus(true);
            if ui.add(te).changed() {
                let rid = run_id.to_string();
                state.set_note_text(&rid, &new_text);
            }

            // ── Pill-shaped NOTE_TAGS buttons ────────────────────
            ui.add_space(6.0);
            let current_tags: Vec<&str> = parse_note_items(&current_text);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
                for tag in NOTE_TAGS {
                    let is_on = current_tags.iter().any(|t| t.eq_ignore_ascii_case(tag));
                    let (fill, fg, border) = if is_on {
                        (pal.accent, pal.accent_text, pal.accent)
                    } else {
                        (pal.surface, pal.text, pal.border_strong)
                    };
                    let btn = egui::Button::new(
                        RichText::new(*tag).color(fg).size(11.5),
                    )
                    .fill(fill)
                    .stroke(Stroke::new(1.0, border))
                    .corner_radius(CornerRadius::same(12))
                    .min_size(vec2(0.0, 24.0));

                    if ui.add(btn).clicked() {
                        let rid = run_id.to_string();
                        state.toggle_note_tag(&rid, tag);
                    }
                }
            });

            // ── Linked points / marks ────────────────────────────
            let marks = state.marks_for(run_id);
            if !marks.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new("Linked points").color(pal.text_muted).size(11.0));
                for m in &marks {
                    ui.horizontal(|ui| {
                        let label = if let Some(t) = m.t {
                            format!("{} ↗ {:.0} °C", m.text, t)
                        } else {
                            m.text.clone()
                        };
                        let resp = ui.link(label);
                        if let Some(t) = m.t {
                            if resp.clicked() {
                                action = InspectorAction::JumpToTemp(t);
                            }
                        }
                    });
                }
            }

            // ── Link point button ────────────────────────────────
            ui.add_space(6.0);
            let link_btn = egui::Button::new(RichText::new("Link point").size(12.0).color(pal.text))
                .fill(pal.surface)
                .stroke(Stroke::new(1.0, pal.border_strong))
                .min_size(vec2(0.0, 26.0));
            if ui.add(link_btn).clicked() {
                action = InspectorAction::StartLink(run_id.to_string());
            }

            // Help line + notes file link
            ui.add_space(4.0);
            let help_prefix = "Shown after the name in the sidebar (Alt + hover: one item per line) · ";
            if let Some(entry) = state.notes_map.get(&notes_key) {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("{help_prefix}saved to")).color(pal.text_dim).size(10.5));
                    let fname = tidy::basename(&entry.path.display().to_string());
                    if ui.link(fname).clicked() {
                        action = InspectorAction::OpenFolder(entry.path.clone());
                    }
                });
            } else {
                let target_name = tidy::basename(&tidy::notes_path(&run.dir));
                ui.label(
                    RichText::new(format!("{help_prefix}saves to {target_name}"))
                        .color(pal.text_dim)
                        .size(10.5),
                );
            }
        })
        .inner;

    action
}

// ═══════════════════════════════════════════════════════════════════════════
// PARAMAGNETIC FIT CARD
// ═══════════════════════════════════════════════════════════════════════════
fn para_card(
    ui: &mut Ui,
    state: &mut TxState,
    run_id: &str,
    _run: &RunItem,
    pal: &ThemePalette,
) -> InspectorAction {
    let mut action = InspectorAction::None;

    egui::Frame::group(ui.style())
        .inner_margin(Margin::same(8))
        .corner_radius(CornerRadius::same(6))
        .show(ui, |ui| {
            section_title(ui, "PARAMAGNETIC FIT");
            ui.label(RichText::new(
                "χ = χ₀ + C / (T − θ) fitted where the curve is paramagnetic on top of a constant χ₀ (Hrouda's hyperbola method)."
            ).color(pal.text_muted).size(11.0));

            let pstate = state.para_state(run_id);
            match &pstate {
                ParaState::NeedsCorrection => {
                    render_notes(ui, &[(
                        "info".to_string(),
                        "Needs an empty-holder correction first.".to_string(),
                    )]);
                }
                ParaState::Blocked(reason) => {
                    render_notes(ui, &[(
                        "info".to_string(),
                        reason.clone(),
                    )]);
                }
                ParaState::Ready { candidates, .. } if candidates.is_empty() => {
                    render_notes(ui, &[(
                        "info".to_string(),
                        "No valid paramagnetic fit range found in this curve.".to_string(),
                    )]);
                }
                ParaState::Ready { candidates, active } => {
                    let idx = (*active).min(candidates.len() - 1);
                    let c = &candidates[idx];

                    // Big purple headline
                    let pct_text = if let Some(frac) = c.fraction {
                        format!("{} %", (frac * 100.0).round() as i32)
                    } else {
                        "χ ≤ 0".to_string()
                    };

                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(
                            pal.para_purple,
                            RichText::new(&pct_text).size(20.0).strong(),
                        );
                        if let Some(_frac) = c.fraction {
                            ui.label(RichText::new(" paramagnetic").size(14.0));
                        } else {
                            ui.label(RichText::new(" at {:.0} °C – diamagnetic overall".replace("{:.0}", "0")).size(13.0));
                        }
                        if let Some(se) = c.se {
                            ui.label(RichText::new(format!(
                                " ± {} % · at {:.0} °C",
                                (se * 100.0).round() as i32, c.lo
                            )).color(pal.text_muted).size(12.0));
                        }
                    });

                    // Clean 2-col table
                    ui.add_space(6.0);
                    let chi0_str = format!("{:.2}", c.chi0);
                    let c_const_str = format!("{:.0} K", c.c_const);
                    let r2_str = format!("{:.3}", c.r2);
                    let stretch_str = format!("{:.0} … {:.0} °C (n={})", c.lo, c.hi, c.n_points);

                    kv_table(ui, &[
                        ("Paramagnetic χ", chi0_str),
                        ("Curie constant C", c_const_str),
                        ("Fit R²", r2_str),
                        ("Fitted stretch", stretch_str),
                    ]);

                    // Negative-χ₀ diamagnetic notice
                    if let Some(frac) = c.fraction {
                        if frac > 1.02 {
                            render_notes(ui, &[(
                                "info".to_string(),
                                "Above 100 %: χ₀ is negative – a diamagnetic matrix (quartz, calcite) takes away part of the paramagnetic signal.".to_string(),
                            )]);
                        }
                    }

                    // Departure interpretation callout
                    if let Some(dt) = c.departure_t {
                        ui.add_space(4.0);
                        egui::Frame::group(ui.style())
                            .fill(pal.panel_alt)
                            .inner_margin(Margin::same(6))
                            .corner_radius(CornerRadius::same(8))
                            .show(ui, |ui| {
                                let dir_text = match c.departure_dir {
                                    Some(1) => "χ rising above it – a magnetic mineral forming (e.g. magnetite from pyrite, siderite or clays).",
                                    _ => "χ falling below it – a Curie point, or a mineral breaking down.",
                                };
                                ui.horizontal_wrapped(|ui| {
                                    crate::info_icon::glyph(ui, ui.visuals().dark_mode, pal.text_muted)
                                        .on_hover_text("Where the curve leaves the hyperbola: a mineral is forming or breaking down");
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!(
                                                "The curve leaves the hyperbola at {:.0} °C, {}",
                                                dt, dir_text
                                            ))
                                            .size(11.0),
                                        )
                                        .wrap(),
                                    );
                                });
                            })
                            .inner;

                        if ui.link(format!("→ Jump to departure at {:.0} °C", dt)).clicked() {
                            action = InspectorAction::JumpToTemp(dt);
                        }
                    }

                    // ── Clickable shaded stretch candidate rows ──
                    if candidates.len() > 1 || !candidates.is_empty() {
                        ui.add_space(6.0);
                        let header = if candidates.len() == 1 {
                            "Stretch that follows a hyperbola".to_string()
                        } else {
                            format!("{} stretches follow a hyperbola – click one to use it", candidates.len())
                        };
                        ui.label(RichText::new(header).color(pal.text_muted).size(11.0));

                        for (i, cand) in candidates.iter().enumerate() {
                            let selected = i == idx;
                            let pct = if let Some(f) = cand.fraction {
                                format!("{} %", (f * 100.0).round() as i32)
                            } else { "χ ≤ 0".to_string() };
                            let whole_tag = if cand.whole_branch { "whole branch" }
                                else if cand.at_start { "from the start" }
                                else { "" };

                            let label_text = format!(
                                "{:.0} … {:.0} °C   {}   {}",
                                cand.lo, cand.hi, whole_tag, pct
                            );

                            let bg = if selected { pal.selection_bg } else { Color32::TRANSPARENT };
                            let row = egui::Frame::new()
                                .fill(bg)
                                .inner_margin(Margin::symmetric(4, 2))
                                .corner_radius(CornerRadius::same(4))
                                .show(ui, |ui| {
                                    ui.selectable_label(selected, RichText::new(label_text).size(12.0))
                                })
                                .inner;

                            if row.hovered() {
                                state.hover_band = Some((cand.lo, cand.hi));
                            }

                            if row.clicked() && !selected {
                                let rid = run_id.to_string();
                                state.set_para_pick(&rid, cand.lo, cand.hi);
                                action = InspectorAction::JumpToRange(cand.lo, cand.hi);
                            }
                        }
                    }
                }
            }

            // ── Weiss temperature ────────────────────────────────
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.label("Weiss θ:");
                let mut theta = state.settings.para_theta;
                let dv = egui::DragValue::new(&mut theta)
                    .suffix(" K")
                    .range(-500.0..=500.0)
                    .speed(1.0);
                if ui.add(dv).changed() {
                    state.update_settings(|s| s.para_theta = theta);
                }
                ui.label("?").on_hover_text("0 = Curie law, fine for most paramagnetic minerals");
            });

            // ── Mineral model section (collapsible) ──────────────
            let mut model_on = state.settings.model_enabled;
            let resp = ui.checkbox(&mut model_on, RichText::new("Mineral model").strong().color(pal.text));
            if resp.changed() {
                state.update_settings(|s| s.model_enabled = model_on);
            }

            if state.settings.model_enabled {
                let ma = mineral_model_section(ui, state, run_id, pal);
                if action == InspectorAction::None && ma != InspectorAction::None {
                    action = ma;
                }
            }
        })
        .inner;

    action
}

// ═══════════════════════════════════════════════════════════════════════════
// MINERAL MODEL SECTION (inside Para card)
// ═══════════════════════════════════════════════════════════════════════════
fn mineral_model_section(
    ui: &mut Ui,
    state: &mut TxState,
    run_id: &str,
    pal: &ThemePalette,
) -> InspectorAction {
    let action = InspectorAction::None;

    // Info line from model_run_info
    if let Some(info) = state.model_run_info(run_id) {
        ui.add_space(4.0);
        ui.label(RichText::new(format!(
            "Its paramagnetic minerals alone: χ {:.0} ×10⁻⁶ SI at 25 °C ({}).",
            info.para_chi_25, info.name
        )).color(pal.text_muted).size(11.0));
    }

    // Shift slider + auto-fit / zero buttons
    let mut shift = state.settings.model_shifts.get(run_id).copied().unwrap_or(0.0);
    ui.horizontal_wrapped(|ui| {
        ui.label("Shift:");
        let sv = egui::DragValue::new(&mut shift)
            .suffix(" ×10⁻⁶ SI")
            .range(-2000.0..=2000.0)
            .speed(1.0);
        if ui.add(sv).changed() {
            state.set_model_shift(run_id, shift);
        }

        let pstate = state.para_state(run_id);
        let active_cand = match &pstate {
            ParaState::Ready { candidates, active } => candidates.get(*active).cloned(),
            _ => None,
        };
        if ui.button("Auto-fit").on_hover_text(
            "Shift the model line onto measured data — slope stays"
        ).clicked() {
            let aligned = state.align_shift(run_id, active_cand.as_ref());
            state.set_model_shift(run_id, aligned);
        }
        if ui.button("0").on_hover_text("Back to absolute level").clicked() {
            state.set_model_shift(run_id, 0.0);
        }
    });

    // C-percentage comparison sentence
    if let (Some(info), ParaState::Ready { candidates: _, active }) = (
        state.model_run_info(run_id),
        &state.para_state(run_id),
    ) {
        if info.curie_constant > 0.0 {
            if let ParaState::Ready { candidates: ref cands2, .. } = state.para_state(run_id) {
                if let Some(c) = cands2.get(*active) {
                    // We'd need the fit's C from the physics module; approximate here
                    // Actually we already have c_const in ParaCandidateInfo
                    let fitted_c = c.c_const;
                    let model_c = info.curie_constant;
                    if model_c > 0.0 && fitted_c > 0.0 {
                        let pct = (100.0 * fitted_c) / model_c;
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
                                    "The fitted paramagnetic part (C = {:.0} K) is {} % of this mode's (C = {:.0} K) – as if the specimen held {} % of its paramagnetic minerals.",
                                    fitted_c,
                                    if pct < 10.0 { format!("{:.1}", pct) } else { format!("{}", pct.round() as i32) },
                                    model_c,
                                    if pct < 10.0 { format!("{:.1}", pct) } else { format!("{}", pct.round() as i32) },
                                ))
                                .color(pal.text_muted)
                                .size(11.0),
                            )
                            .wrap(),
                        );
                    }
                }
            }
        }
    }

    // ── Mode table (collapsible) ──────────────────────────────────
    let mix = state.mineral_mix();
    let sum: f64 = mix.iter().map(|m| {
        state.settings.model_mix.get(m.id).copied().unwrap_or(0.0)
    }).sum();

    let toggle_label = format!(
        "Mode (vol %) · sum {} %{}",
        (sum * 10.0).round() as i32 / 10,
        if (sum - 100.0).abs() > 0.5 { " – not 100" } else { "" }
    );

    let mode_resp = ui.collapsing(toggle_label, |ui| {
        egui::Grid::new("mineral_mode_table")
            .num_columns(4)
            .striped(true)
            .spacing([4.0, 2.0])
            .show(ui, |ui| {
                ui.strong(RichText::new("Mineral").size(11.0));
                ui.strong(RichText::new("vol %").size(11.0));
                ui.strong(RichText::new("k ×10⁻⁶ SI").size(11.0));
                ui.strong(RichText::new("θ (K)").size(11.0));
                ui.end_row();

                for mi in &mix {
                    // Name with tooltip
                    ui.label(RichText::new(mi.name).size(12.0))
                        .on_hover_text(mi.note);

                    let mut pct = state.settings.model_mix.get(mi.id).copied().unwrap_or(0.0);
                    if ui.add(
                        egui::DragValue::new(&mut pct)
                            .suffix(" %")
                            .range(0.0..=100.0)
                            .speed(0.5),
                    ).changed() {
                        state.update_settings(|s| {
                            s.model_mix.insert(mi.id.to_string(), pct);
                        });
                    }

                    let mut k = mi.k;
                    if ui.add(
                        egui::DragValue::new(&mut k)
                            .range(0.0..=50_000.0)
                            .speed(10.0),
                    ).on_hover_text("Mean volume susceptibility at RT").changed() {
                        state.update_settings(|s| {
                            let e = s.model_props.entry(mi.id.to_string()).or_default();
                            e.k = Some(k);
                        });
                    }

                    match mi.theta {
                        Some(t) => {
                            let mut th = t;
                            if ui.add(
                                egui::DragValue::new(&mut th)
                                    .suffix(" K")
                                    .range(-500.0..=500.0)
                                    .speed(1.0),
                            ).changed() {
                                state.update_settings(|s| {
                                    let e = s.model_props.entry(mi.id.to_string()).or_default();
                                    e.theta = Some(Some(th));
                                });
                            }
                        }
                        None => {
                            ui.label(RichText::new("–").color(pal.text_dim));
                        }
                    }
                    ui.end_row();
                }
            });

        // Model chi readout
        let model_chi = state.model_chi_at(physics::T_REF_C);
        ui.label(format!(
            "Model χ({:.0} °C) = {:.2} ×10⁻⁶ SI", physics::T_REF_C, model_chi
        ));

        if ui.link("Reset to monzogranite").clicked() {
            state.reset_mineral_mix();
        }

        ui.label(RichText::new(
            "Mean χ from typical FeO content (Rochette 1987). θ = 0 K follows the Curie law."
        ).color(pal.text_dim).size(10.0));
    });
    let _ = mode_resp;

    action
}

// ═══════════════════════════════════════════════════════════════════════════
// RUN INFO CARD
// ═══════════════════════════════════════════════════════════════════════════
fn run_info_card(
    ui: &mut Ui,
    state: &mut TxState,
    run: &RunItem,
    pal: &ThemePalette,
) -> InspectorAction {
    let mut action = InspectorAction::None;

    egui::Frame::group(ui.style())
        .inner_margin(Margin::same(8))
        .corner_radius(CornerRadius::same(6))
        .show(ui, |ui| {
            section_title(ui, "RUN");

            let rows = &run.curve.rows;
            let temps: Vec<f32> = rows.iter().map(|r| r.temp).collect();
            let t_min = temps.iter().cloned().fold(f32::INFINITY, f32::min);
            let t_max = temps.iter().cloned().fold(f32::NEG_INFINITY, f32::max);

            // Duration and heating rate
            let dur_min = if rows.len() >= 2 {
                (rows.last().unwrap().time - rows.first().unwrap().time) / 60.0
            } else { 0.0 };

            let k_idx = temps.iter().cloned()
                .enumerate()
                .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
                .map(|(i, _)| i)
                .unwrap_or(0);

            let heating_rate = if k_idx > 0 && rows[k_idx].time > rows[0].time {
                Some((temps[k_idx] - temps[0]) / ((rows[k_idx].time - rows[0].time) / 60.0))
            } else { None };

            let mut info_rows: Vec<(String, String)> = Vec::new();

            if let Some(ts) = run.timestamp_ms {
                info_rows.push(("Measured".into(), fmt_datetime_nice(ts)));
            }
            info_rows.push(("Duration".into(), format!("{:.0} min", dur_min)));
            info_rows.push(("Temperature".into(), format!("{:.1} → {:.1} °C", t_min, t_max)));

            if let Some(rate) = heating_rate {
                let lbl = if run.kind_label == "LT" { "Warming rate" } else { "Heating rate" };
                info_rows.push((lbl.into(), format!("{:.1} °C/min", rate)));
            }
            info_rows.push(("Points".into(), format!("(n={})", rows.len())));

            if let Some(ref rec) = run.record_entry {
                if let (Some(field), Some(freq)) = (rec.field, rec.freq) {
                    info_rows.push(("Field / freq.".into(), format!("{:.0} A/m · {:.0} Hz", field, freq)));
                }
                if let Some(ref inst) = rec.instrument {
                    info_rows.push(("Instrument".into(), inst.clone()));
                }
                if !rec.note.is_empty() {
                    info_rows.push(("Note".into(), rec.note.clone()));
                }
            }

            kv_table(ui, &info_rows);

            // Clickable file names
            ui.add_space(6.0);
            let main_stem = tidy::stem_of(&run.id);
            if let Some(path) = find_file_for_run(state, run_id(run), ".cur") {
                if ui.link(format!("{}.cur", main_stem)).on_hover_text("Show in Explorer").clicked() {
                    action = InspectorAction::OpenFolder(path);
                }
            }
            if run.curve_im.is_some() {
                if let Some(path) = find_file_for_run(state, run_id(run), "_Im") {
                    if ui.link(format!("{}_Im", main_stem)).on_hover_text("Show in Explorer").clicked() {
                        action = InspectorAction::OpenFolder(path);
                    }
                }
            }

            let folder_btn = egui::Button::new(RichText::new("Open folder").size(12.0).color(pal.text))
                .fill(pal.surface)
                .stroke(Stroke::new(1.0, pal.border_strong))
                .min_size(vec2(0.0, 26.0));
            if ui.add(folder_btn).clicked() {
                action = InspectorAction::OpenFolder(PathBuf::from(&run.dir));
            }

            ui.label(RichText::new(&run.id).color(pal.text_dim).size(10.0));
        })
        .inner;

    action
}

fn run_id(run: &RunItem) -> &str { &run.id }

fn find_file_for_run(_state: &TxState, _rid: &str, _ext: &str) -> Option<PathBuf> {
    // Simplified – in production would search the tree
    None
}

// ═══════════════════════════════════════════════════════════════════════════
// EXPORT CARD
// ═══════════════════════════════════════════════════════════════════════════
fn export_card(
    ui: &mut Ui,
    state: &mut TxState,
    run_ids: &[String],
    pal: &ThemePalette,
) -> InspectorAction {
    let mut action = InspectorAction::None;

    egui::Frame::group(ui.style())
        .inner_margin(Margin::same(8))
        .corner_radius(CornerRadius::same(6))
        .show(ui, |ui| {
            section_title(ui, "EXPORT");

            ui.label(RichText::new(
                "Corrected .cur/.clw (+ _Im), per-run CSV, combined CSV and sources manifest go to *_corr folders."
            ).color(pal.text_muted).size(12.0));

            // Collect output directories for clickable links
            let mut dirs: Vec<String> = Vec::new();
            for rid in run_ids {
                if let Some(run) = state.runs.get(rid) {
                    let od = tidy_output_dir(&run.dir);
                    if !dirs.contains(&od) { dirs.push(od); }
                }
            }
            for d in &dirs {
                if ui.link(d).clicked() {
                    action = InspectorAction::OpenFolder(PathBuf::from(d));
                }
            }

            // Check existing outputs
            let mut targets: Vec<PathBuf> = Vec::new();
            for rid in run_ids {
                if let Some(run) = state.runs.get(rid) {
                    let out_dir = tidy_output_dir(&run.dir);
                    targets.push(PathBuf::from(tidy::join_path(&out_dir, &tidy::stem_of(rid))));
                }
            }

            // Export Selected
            let label_sel = format!("Export Selected (n={})", run_ids.len());
            let sel_btn = egui::Button::new(
                RichText::new(label_sel).size(12.0).strong().color(pal.accent_text),
            )
            .fill(pal.accent)
            .stroke(Stroke::new(1.0, pal.accent))
            .min_size(vec2(0.0, 26.0));
            if ui.add(sel_btn).clicked() {
                let needs_confirm = targets.iter().any(|t| t.exists());
                if needs_confirm {
                    action = InspectorAction::ConfirmOverwrite {
                        run_ids: run_ids.to_vec(),
                        targets,
                    };
                } else {
                    action = InspectorAction::ExportRuns {
                        run_ids: run_ids.to_vec(),
                        confirmed: true,
                    };
                }
            }

            // Export All
            let all_ids: Vec<String> = state.sample_runs().iter().map(|r| r.id.clone()).collect();
            let all_btn = egui::Button::new(
                RichText::new(format!("Export All (n={})", all_ids.len()))
                    .size(12.0)
                    .color(pal.text),
            )
            .fill(pal.surface)
            .stroke(Stroke::new(1.0, pal.border_strong))
            .min_size(vec2(0.0, 26.0));
            if ui.add(all_btn).clicked() {
                action = InspectorAction::ExportRuns {
                    run_ids: all_ids,
                    confirmed: true,
                };
            }
        })
        .inner;

    action
}

// ═══════════════════════════════════════════════════════════════════════════
// MULTI-RUN SELECTION CARD (overlay-tags.png)
// ═══════════════════════════════════════════════════════════════════════════
fn render_selection_card(
    ui: &mut Ui,
    state: &mut TxState,
    pal: &ThemePalette,
) -> InspectorAction {
    let mut action = InspectorAction::None;

    // Clone IDs for stable borrows
    let sel_ids: Vec<String> = state.selected_ids.clone();
    let selected: Vec<RunItem> = sel_ids.iter()
        .filter_map(|id| state.runs.get(id).cloned())
        .collect();

    let n = selected.len();

    egui::Frame::group(ui.style())
        .inner_margin(Margin::same(8))
        .corner_radius(CornerRadius::same(6))
        .show(ui, |ui| {
            // Header: N RUNS
            ui.horizontal(|ui| {
                section_title(ui, &format!("{} RUN(S) (n={})", n, n));
            });

            // Colored piece tags with pair info
            egui::ScrollArea::vertical().max_height(250.0).show(ui, |ui| {
                for r in &selected {
                    let color = if r.kind_label == "LT" { pal.warm_blue } else { pal.heat_red };
                    let pair_text = state
                        .pair_dry(&r.id)
                        .map(|(d, _)| format!("− {}", tidy::stem_of(&d.main_path)))
                        .unwrap_or_else(|| "uncorrected".to_string());

                    ui.horizontal_wrapped(|ui| {
                        // Colored piece badge
                        let tag = if !r.label.run.is_empty() {
                            format!("{} {}{}", r.label.spec, r.label.piece, r.label.run)
                        } else {
                            r.stem.clone()
                        };
                        badge_responsive(ui, &tag, color, Color32::WHITE);

                        // Clickable stem
                        let rid = r.id.clone();
                        if ui.link(&r.stem).clicked() {
                            action = InspectorAction::SelectRun(rid);
                        }

                        ui.label(RichText::new(pair_text).color(pal.text_muted).size(11.0));
                    });
                }
            });

            // Explanatory legend
            ui.label(RichText::new(
                "Colours show the run type (heating dark red, warming dark blue). Click a name to open it alone."
            ).color(pal.text_dim).size(10.0));

            // Para overlay card when para_enabled
            if state.settings.para_enabled {
                ui.add_space(6.0);
                let tags = state.overlay_tags(&sel_ids);

                egui::Frame::group(ui.style())
                    .inner_margin(Margin::same(8))
                    .corner_radius(CornerRadius::same(6))
                    .show(ui, |ui| {
                        section_title(ui, "PARAMAGNETIC FIT");

                        for (id, tag) in &tags {
                            let pstate = state.para_state(id);
                            let info_line = match &pstate {
                                ParaState::NeedsCorrection => "no empty holder".to_string(),
                                ParaState::Blocked(_) => "after heating".to_string(),
                                ParaState::Ready { candidates, active } => {
                                    if let Some(c) = candidates.get(*active) {
                                        let pct = c.fraction.map(|f| format!("{} %", (f * 100.0).round() as i32))
                                            .unwrap_or_else(|| "χ ≤ 0".to_string());
                                        format!("{} · {:.0}…{:.0} °C", pct, c.lo, c.hi)
                                    } else { "—".to_string() }
                                }
                            };

                            ui.horizontal_wrapped(|ui| {
                                let run = selected.iter().find(|r| &r.id == id);
                                let color = run.map(|r| if r.kind_label == "LT" { pal.warm_blue } else { pal.heat_red })
                                    .unwrap_or(pal.text_muted);
                                badge_responsive(ui, tag, color, Color32::WHITE);

                                // Hover to show band on plot
                                let resp = ui.label(&info_line);
                                if resp.hovered() {
                                    if let ParaState::Ready { ref candidates, active } = pstate {
                                        if let Some(c) = candidates.get(active) {
                                            state.hover_band = Some((c.lo, c.hi));
                                        }
                                    }
                                }
                            });
                        }
                    })
                    .inner;
            }

            // Output folder links + batch export
            ui.add_space(6.0);
            let exp_action = export_card(ui, state, &sel_ids, pal);
            if matches!(exp_action, InspectorAction::ExportRuns { .. } | InspectorAction::ConfirmOverwrite { .. }) {
                action = exp_action;
            }
        })
        .inner;

    action
}

// ═══════════════════════════════════════════════════════════════════════════
// EXPORT LOGIC
// ═══════════════════════════════════════════════════════════════════════════

pub fn csv_name(label: &RunLabelResult, stem_fallback: &str) -> String {
    if !label.spec.is_empty() && !label.run.is_empty() {
        format!("{}-{}{}.csv", label.spec, label.piece, label.run)
    } else {
        format!("{}.csv", stem_fallback)
    }
}

pub fn sources_text(
    base: &str,
    entries: &[SourceManifestEntry],
    pairing_rule: &str,
) -> String {
    let pad = |s: &str, n: usize| format!("{:<width$}", s, width = n);

    let mut lines = vec![
        format!("{} - empty-holder correction (TX Studio, {})", base, chrono_now()),
        format!("pairing: {}", if pairing_rule == "nearest" { "nearest in time" } else { "latest before the run" }),
        "CSUSC = TSUSC - smoothed empty holder at the same temperature; NSUSC = CSUSC / max(CSUSC)".to_string(),
        "-".repeat(126),
        format!(
            "{}{}{}{}{}{}{}\t{}",
            pad("run", 26), pad("empty holder", 22), pad("smoothing", 16),
            pad("run date", 12), pad("holder date", 12), pad("gap", 8),
            pad("Im", 5), "notes",
        ),
    ];

    for e in entries {
        let gap = match (e.run_time, e.holder_time) {
            (Some(rt), Some(ht)) => format!("{}d", ((ht - rt) as f64 / DAY_MS).round() as i32),
            _ => "?".to_string(),
        };

        let smooth = match &e.smoothing {
            SmoothingMode::None => "none".to_string(),
            SmoothingMode::Stored => {
                if e.stored_n > 1 { format!("file (mean {})", e.stored_n) } else { "file".to_string() }
            }
            SmoothingMode::Smooth(n) => format!("mean {}", n),
        };

        let mut notes = Vec::new();
        if !e.auto_pairing { notes.push("empty holder chosen by hand".to_string()); }
        if e.cold_count + e.warm_count > 0 {
            notes.push(format!(
                "{} pts outside T range ({} cold, {} warm), held",
                e.cold_count + e.warm_count, e.cold_count, e.warm_count,
            ));
        }
        if let Some(mean) = e.compare_mean {
            if mean < 0.1 { notes.push(format!("matches stored ({:.3} mean)", mean)); }
            else { notes.push(format!("replaces stored (off by {:.2} mean)", mean)); }
        }

        lines.push(format!(
            "{}{}{}{}{}{}{}\t{}",
            pad(&e.stem, 26), pad(&e.holder_stem, 22), pad(&smooth, 16),
            pad(&iso_date(e.run_time), 12), pad(&iso_date(e.holder_time), 12),
            pad(&gap, 8), pad(if e.has_im { "yes" } else { "-" }, 5),
            notes.join("; "),
        ));
    }

    lines.join("\r\n") + "\r\n"
}

pub struct SourceManifestEntry {
    pub stem: String,
    pub holder_stem: String,
    pub smoothing: SmoothingMode,
    pub stored_n: usize,
    pub run_time: Option<i64>,
    pub holder_time: Option<i64>,
    pub auto_pairing: bool,
    pub cold_count: usize,
    pub warm_count: usize,
    pub compare_mean: Option<f64>,
    pub has_im: bool,
}

pub fn export_runs_to_corr(
    state: &TxState,
    run_ids: &[String],
    approved: &[PathBuf],
) -> Result<usize, String> {
    let mut files_written = 0;

    for rid in run_ids {
        let Some(run) = state.runs.get(rid) else { continue };
        if run.is_dry_run || run.is_output {
            continue;
        }

        let corr = state.cached_correction(rid);
        let Some(corr) = corr else { continue };

        let out_dir = tidy_output_dir(&run.dir);
        let dry_id = state
            .pair_dry(rid)
            .map(|(d, _)| d.id.clone())
            .unwrap_or_default();

        // Write corrected main curve
        let stem = tidy::stem_of(&run.id);
        let csusc_vals: Vec<f32> = corr.cin.csusc.iter().map(|v| *v as f32).collect();
        let nsusc_vals: Vec<f32> = corr.cin.nsusc.iter().map(|v| *v as f32).collect();

        let curve_out = tx_core::parser::write_curve(
            &run.curve,
            &csusc_vals,
            &nsusc_vals,
            &dry_id,
        );

        let main_path = PathBuf::from(tidy::join_path(&out_dir, &format!("{}.cur", stem)));
        guarded_write_path(&main_path, &curve_out, approved)?;
        files_written += 1;

        // Write out-of-phase if available
        if let Some(ref cout) = corr.cout {
            if let Some(ref im_data) = run.curve_im {
                let im_csusc: Vec<f32> = cout.csusc.iter().map(|v| *v as f32).collect();
                let im_nsusc: Vec<f32> = cout.nsusc.iter().map(|v| *v as f32).collect();
                let im_out = tx_core::parser::write_curve(im_data, &im_csusc, &im_nsusc, &dry_id);
                let im_path = PathBuf::from(tidy::join_path(&out_dir, &format!("{}_Im.cur", stem)));
                guarded_write_path(&im_path, &im_out, approved)?;
                files_written += 1;
            }
        }

        // Per-run CSV
        let label = RunLabelResult {
            spec: run.label.spec.clone(),
            piece: run.label.piece.clone(),
            run: run.label.run.clone(),
        };
        let csv_content = tx_core::holder::run_csv(
            &label.spec,
            &label.run,
            if run.kind_label == "HT" { "HT" } else { "LT" },
            corr.cin,
            corr.cout,
        );
        let csv_path = PathBuf::from(tidy::join_path(&out_dir, &csv_name(&label, &stem)));
        guarded_write_path(&csv_path, &csv_content, approved)?;
        files_written += 1;
    }

    // Combined CSV + sources per output folder
    let mut groups: HashMap<String, Vec<&RunItem>> = HashMap::new();
    for rid in run_ids {
        if let Some(run) = state.runs.get(rid) {
            if run.is_dry_run || run.is_output { continue; }
            let out_dir = tidy_output_dir(&run.dir);
            groups.entry(out_dir).or_default().push(run);
        }
    }

    for (out_dir, items) in &groups {
        let base = tidy::basename(out_dir).replace("_corr", "");

        // Combined CSV header + body
        let mut combined = String::new();
        let mut first = true;
        let mut manifest_entries: Vec<SourceManifestEntry> = Vec::new();

        for run in items {
            if let Some(corr) = state.cached_correction(&run.id) {
                let label = RunLabelResult {
                    spec: run.label.spec.clone(),
                    piece: run.label.piece.clone(),
                    run: run.label.run.clone(),
                };
                let csv = tx_core::holder::run_csv(
                    &label.spec,
                    &label.run,
                    if run.kind_label == "HT" { "HT" } else { "LT" },
                    corr.cin,
                    corr.cout,
                );

                if first {
                    combined = csv.clone();
                    first = false;
                } else {
                    // Append body (skip header)
                    if let Some(body_start) = csv.find('\n') {
                        combined.push_str(&csv[body_start..]);
                    }
                }

                let pair = state.pair_dry(&run.id);
                manifest_entries.push(SourceManifestEntry {
                    stem: tidy::stem_of(&run.id),
                    holder_stem: pair.map(|(d, _)| tidy::stem_of(&d.main_path)).unwrap_or_default(),
                    smoothing: state.smooth_for(&run.id),
                    stored_n: 0,
                    run_time: run.timestamp_ms,
                    holder_time: pair.map(|(d, _)| d.timestamp_ms).flatten(),
                    auto_pairing: pair.map(|(_, a)| a).unwrap_or(true),
                    cold_count: corr.cin.cold_count,
                    warm_count: corr.cin.warm_count,
                    compare_mean: corr.cin.compare_mean,
                    has_im: corr.cout.is_some(),
                });
            }
        }

        if !combined.is_empty() {
            let csv_path = PathBuf::from(tidy::join_path(out_dir, &format!("{}_corrected.csv", base)));
            guarded_write_path(&csv_path, &combined, approved)?;
            files_written += 1;
        }

        // Sources manifest
        let sources = sources_text(
            &base,
            &manifest_entries,
            &state.settings.pairing_rule,
        );
        let src_path = PathBuf::from(tidy::join_path(out_dir, &format!("{}_sources.txt", base)));
        guarded_write_path(&src_path, &sources, approved)?;
        files_written += 1;
    }

    Ok(files_written)
}

// ── Utility functions ─────────────────────────────────────────────────────

fn fmt_date(t: Option<i64>) -> String {
    match t {
        None => "—".to_string(),
        Some(ms) => {
            let d = chrono_lite::date_from_ms(ms);
            format!("{}-{:0>2}-{:0>2}", d.y, d.m, d.d)
        }
    }
}

#[allow(dead_code)]
fn fmt_datetime(t: Option<i64>) -> String {
    match t {
        None => "—".to_string(),
        Some(ms) => {
            let d = chrono_lite::date_from_ms(ms);
            format!(
                "{}-{:0>2}-{:0>2} {:0>2}:{:0>2}",
                d.y, d.m, d.d, d.h, d.min
            )
        }
    }
}

fn iso_date(t: Option<i64>) -> String {
    match t {
        None => "undated".to_string(),
        Some(ms) => {
            let d = chrono_lite::date_from_ms(ms);
            format!("{:04}-{:0>2}-{:0>2}", d.y, d.m, d.d)
        }
    }
}

fn parse_note_items(text: &str) -> Vec<&str> {
    text.split(';')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect()
}

fn tidy_output_dir(dir: &str) -> String {
    let sub = tidy::specimen_subdirs(&tidy::basename(dir));
    if sub.corr.is_empty() {
        format!("{}_corr", dir)
    } else {
        tidy::join_path(dir, &sub.corr)
    }
}

fn guarded_write_path(path: &PathBuf, text: &str, approved: &[PathBuf]) -> Result<(), String> {
    crate::state::guarded_write(path, text, approved)
}

/// Minimal date extraction from epoch milliseconds (no external chrono dep).
mod chrono_lite {
    pub struct DateParts {
        pub y: i32,
        pub m: u32,
        pub d: u32,
        #[allow(dead_code)]
        pub h: u32,
        #[allow(dead_code)]
        pub min: u32,
    }

    pub fn date_from_ms(ms: i64) -> DateParts {
        let secs = ms / 1000;
        let days = secs.div_euclid(86400);
        let tod = secs.rem_euclid(86400);
        let h = (tod / 3600) as u32;
        let min = ((tod % 3600) / 60) as u32;

        // Civil calendar from days since epoch (1970-01-01)
        let z = days + 719468;
        let era = if z >= 0 { z } else { z - 146096 } / 146097;
        let doe = (z - era * 146097) as u32;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let y = (yoe as i64) + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = if m <= 2 { y + 1 } else { y };

        DateParts { y: y as i32, m, d, h, min }
    }
}

fn chrono_now() -> String {
    // Fallback timestamp for sources text
    "2025-01-01 00:00".to_string()
}

// ── Unit tests ────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_csv_name_with_label() {
        let label = RunLabelResult {
            spec: "AB24CD101".to_string(),
            piece: "27".to_string(),
            run: "H1".to_string(),
        };
        assert_eq!(csv_name(&label, "fallback"), "AB24CD101-27H1.csv");
    }

    #[test]
    fn test_csv_name_fallback() {
        let label = RunLabelResult {
            spec: String::new(),
            piece: String::new(),
            run: String::new(),
        };
        assert_eq!(csv_name(&label, "27H1"), "27H1.csv");
    }

    #[test]
    fn test_sources_text_header() {
        let entries = vec![SourceManifestEntry {
            stem: "27H1".to_string(),
            holder_stem: "holder_20240315.cur".to_string(),
            smoothing: SmoothingMode::Smooth(5),
            stored_n: 0,
            run_time: Some(1710489600000), // 2024-03-15
            holder_time: Some(1710489600000),
            auto_pairing: true,
            cold_count: 0,
            warm_count: 0,
            compare_mean: None,
            has_im: false,
        }];

        let text = sources_text("AB24CD101_TX", &entries, "nearest");
        assert!(text.contains("empty-holder correction"));
        assert!(text.contains("nearest in time"));
        assert!(text.contains("mean 5"));
        assert!(text.contains("27H1"));
    }

    #[test]
    fn test_sources_text_notes() {
        let entries = vec![SourceManifestEntry {
            stem: "27L1".to_string(),
            holder_stem: "holder.clw".to_string(),
            smoothing: SmoothingMode::None,
            stored_n: 0,
            run_time: Some(1710489600000),
            holder_time: Some(1710576000000), // +1 day
            auto_pairing: false,
            cold_count: 3,
            warm_count: 2,
            compare_mean: Some(0.5),
            has_im: true,
        }];

        let text = sources_text("test", &entries, "preceding");
        assert!(text.contains("chosen by hand"));
        assert!(text.contains("outside T range"));
        assert!(text.contains("replaces stored"));
        assert!(text.contains("latest before the run"));
    }

    #[test]
    fn test_date_from_ms_utc() {
        let d = chrono_lite::date_from_ms(0);
        assert_eq!(d.y, 1970);
        assert_eq!(d.m, 1);
        assert_eq!(d.d, 1);

        let d2 = chrono_lite::date_from_ms(1710489600000); // 2024-03-15T08:00:00Z
        assert_eq!(d2.y, 2024);
        assert_eq!(d2.m, 3);
        assert_eq!(d2.d, 15);
    }

    #[test]
    fn test_parse_note_items() {
        let items = parse_note_items("paramagnetic; magnetite forms ≈ 400 °C; check");
        assert_eq!(items.len(), 3);
        assert_eq!(items[0], "paramagnetic");
        assert_eq!(items[2], "check");
    }

    #[test]
    fn test_parse_note_items_empty() {
        let items = parse_note_items("");
        assert!(items.is_empty());
    }
}
