// crates/tx-ui/src/inspector.rs
use std::collections::HashMap;
use std::path::PathBuf;

use egui::{Color32, Context, CornerRadius, Margin, RichText, Ui};

use crate::state::*;
use crate::theme::*;
use tx_core::holder::{CorrectedCurve as CorrCurve, SmoothingMode};
use tx_core::parser::{Segment, RunLabelResult};
use tx_core::physics;
use tx_core::tidy;

// ── InspectorAction ───────────────────────────────────────────────────────
#[derive(Debug, Clone, PartialEq)]
pub enum InspectorAction {
    None,
    JumpToRange(f64, f64),
    JumpToTemp(f64),
    StartLink(String),
    OpenFolder(PathBuf),
    ExportRuns { run_ids: Vec<String>, confirmed: bool },
    ConfirmOverwrite { run_ids: Vec<String>, targets: Vec<PathBuf> },
}

// ── Helper constants ──────────────────────────────────────────────────────
const NOTE_TAGS: &[&str] = &[
    "paramagnetic", "magnetite", "hematite", "pyrrhotite",
    "goethite", "pyrite", "siderite",
    "Verwey", "Morin", "Besnus", "Hopkinson",
    "alteration", "check",
];

const DAY_MS: f64 = 86_400_000.0;

// ── Public entry point ────────────────────────────────────────────────────
/// Renders the right inspector panel for `selected_ids`. Returns any action
/// the parent frame should act on (e.g. jump the plot, export runs).
pub fn render_inspector(
    _ctx: &Context,
    ui: &mut Ui,
    state: &mut TxState,
) -> InspectorAction {
    let pal = palette(state.settings.theme == ThemeMode::Dark);

    if state.selected_ids.is_empty() {
        ui.label(RichText::new("No run selected").color(pal.text_muted));
        return InspectorAction::None;
    }

    if state.selected_ids.len() > 1 {
        return render_selection_card(ui, state, &pal);
    }

    let id = state.selected_ids[0].clone();
    let Some(run) = state.runs.get(&id).cloned() else {
        ui.label(RichText::new("Run not found").color(pal.text_muted));
        return InspectorAction::None;
    };

    render_single_run_card(ui, state, &run, &pal)
}

// ── Single-run inspector ──────────────────────────────────────────────────
fn render_single_run_card(
    ui: &mut Ui,
    state: &mut TxState,
    run: &RunItem,
    pal: &ThemePalette,
) -> InspectorAction {
    let mut action = InspectorAction::None;

    if run.is_dry_run {
        action = dry_card(ui, state, run, pal);
    } else {
        action = correction_card(ui, state, run, pal);
    }

    if !run.is_output && action == InspectorAction::None {
        let notes_action = notes_card(ui, state, run, pal);
        if matches!(notes_action, InspectorAction::StartLink(_)) {
            action = notes_action;
        }
    }

    if state.settings.para_enabled && !run.is_dry_run {
        let para_action = para_card(ui, state, run, pal);
        if let InspectorAction::JumpToRange(..) | InspectorAction::JumpToTemp(_) = para_action {
            action = para_action;
        }
    }

    let info_action = run_info_card(ui, run, pal);
    if let InspectorAction::OpenFolder(_) = &info_action {
        action = info_action;
    }

    if !run.is_dry_run && !run.is_output {
        let export_action = export_card(
            ui,
            state,
            &[run.id.clone()],
            pal,
        );
        if let InspectorAction::ExportRuns { .. } | InspectorAction::ConfirmOverwrite { .. } = &export_action {
            action = export_action;
        }
    }

    action
}

// ── Dry-run (empty holder) card ───────────────────────────────────────────
fn dry_card(
    ui: &mut Ui,
    state: &mut TxState,
    run: &RunItem,
    pal: &ThemePalette,
) -> InspectorAction {
    egui::Frame::group(ui.style())
        .inner_margin(Margin::same(8))
        .corner_radius(CornerRadius::same(6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Empty Holder");
                badge_responsive(
                    ui,
                    if run.is_dry_run { "auto-detected" } else { "marked by you" },
                    pal.pill_empty_bg,
                    pal.pill_empty_fg,
                );
            });

            let desc = if run.kind_label == "HT" {
                "Empty furnace measurement. Smoothed and subtracted from high-T runs."
            } else {
                "Empty cryostat measurement. Smoothed and subtracted from low-T runs."
            };
            ui.label(RichText::new(desc).color(pal.text_muted).size(12.0));

            // Smoothing field for this holder
            let smooth_action = holder_smoothing_field(ui, state, run, pal, false);

            // Usage list
            ui.add_space(6.0);
            let used: Vec<&RunItem> = state
                .runs
                .values()
                .filter(|r| {
                    !r.is_dry_run
                        && r.kind_label == run.kind_label
                        && state
                            .pair_dry(&r.id)
                            .map(|(d, _)| d.id == run.id)
                            .unwrap_or(false)
                })
                .collect();

            if used.is_empty() {
                ui.label(RichText::new("Not the closest empty holder for any run.").color(pal.text_muted).size(12.0));
            } else {
                ui.label(format!("Corrects (n={}) run(s):", used.len()));
                for u in used.iter().take(12) {
                    ui.label(RichText::new(&u.stem).color(pal.accent));
                }
                if used.len() > 12 {
                    ui.label(format!("… and {} more", used.len() - 12));
                }
            }

            smooth_action
        })
        .inner
}

// ── Correction card (empty-holder pairing) ────────────────────────────────
fn correction_card(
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
            ui.heading("Empty-holder correction");

            let cands: Vec<DryRunInfo> = state
                .dry_run_list
                .iter()
                .filter(|d| d.curve.rows.len() > 0 && d.kind_label == run.kind_label)
                .cloned()
                .collect();

            if cands.is_empty() {
                ui.colored_label(
                    pal.warn_fg,
                    format!(
                        "No {} empty-holder run found.",
                        if run.kind_label == "HT" { "high-T (.cur)" } else { "low-T (.clw)" }
                    ),
                );
                return;
            }

            // Auto / manual picker (clone the pair info so `state` can be
            // borrowed mutably further down).
            let auto_pick =
                state.pair_dry(&run.id).map(|(d, is_auto)| (d.clone(), is_auto));
            let is_overridden = state.settings.dry_pair_overrides.contains_key(&run.id)
                || state.settings.dry_pair_overrides.contains_key(&run.main_path());
            let current_selection: Option<String> = if is_overridden {
                auto_pick.as_ref().map(|(d, _)| d.id.clone())
            } else {
                None
            };

            let label = match &auto_pick {
                Some((d, true)) => format!("Automatic — {}", tidy::stem_of(&d.main_path)),
                Some((d, false)) => format!("Manual — {}", tidy::stem_of(&d.main_path)),
                None => "No correction".to_string(),
            };

            let mut next_override: Option<Option<String>> = None;
            egui::ComboBox::from_id_salt("dry_picker")
                .selected_text(&label)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(!is_overridden, "Automatic pairing").clicked() {
                        next_override = Some(None);
                    }
                    if ui.selectable_label(state.settings.dry_pair_overrides.get(&run.id).map(|v| v == "none").unwrap_or(false), "No empty-holder correction").clicked() {
                        next_override = Some(Some("none".to_string()));
                    }
                    for c in &cands {
                        let display = format!(
                            "{} · {}",
                            tidy::stem_of(&c.main_path),
                            fmt_date(c.timestamp_ms)
                        );
                        if ui.selectable_label(
                            current_selection.as_deref() == Some(c.id.as_str()),
                            display,
                        ).clicked() {
                            next_override = Some(Some(c.id.clone()));
                        }
                    }
                });
            if let Some(ov) = next_override {
                let rid = run.id.clone();
                let mp = run.main_path();
                state.update_settings(|s| {
                    s.dry_pair_overrides.remove(&mp);
                    match ov {
                        None => { s.dry_pair_overrides.remove(&rid); }
                        Some(v) => { s.dry_pair_overrides.insert(rid, v); }
                    }
                });
                state.invalidate_corrections();
            }

            // Pairing rule radio
            ui.add_space(4.0);
            ui.label("Automatic pairing:");
            ui.horizontal(|ui| {
                let is_nearest = state.settings.pairing_rule != "preceding";
                if ui.radio(is_nearest, "Nearest in time").clicked() && !is_nearest {
                    state.update_settings(|s| s.pairing_rule = "nearest".to_string());
                    state.invalidate_corrections();
                }
                if ui.radio(!is_nearest, "Latest before the run").clicked() && is_nearest {
                    state.update_settings(|s| s.pairing_rule = "preceding".to_string());
                    state.invalidate_corrections();
                }
            });

            // Smoothing field for paired holder
            if let Some((ref dry, _)) = auto_pick {
                let dry_id = dry.id.clone();
                let smooth_action = {
                    let mut dummy_run = run.clone();
                    dummy_run.id = dry_id.clone();
                    holder_smoothing_field(ui, state, &dummy_run, pal, true)
                };
                if matches!(smooth_action, InspectorAction::JumpToRange(..)) {
                    action = smooth_action;
                }
            }

            // Correction stats
            if let Some((ref dry, _is_auto)) = auto_pick {
                if let Some(corr_ref) = state.cached_correction(&run.id) {
                    ui.add_space(6.0);
                    egui::Grid::new("corr_stats").num_columns(2).show(ui, |ui| {
                        ui.label("Empty holder measured");
                        ui.label(fmt_date(dry.timestamp_ms));
                        ui.end_row();

                        if let (Some(rt), Some(dt)) = (run.timestamp_ms, dry.timestamp_ms) {
                            let gap_days = ((dt - rt).abs() as f64 / DAY_MS).round() as i64;
                            let gap_label = if gap_days == 0 {
                                "same day".to_string()
                            } else {
                                format!(
                                    "{}d {}",
                                    gap_days.abs(),
                                    if dt > rt { "later" } else { "earlier" }
                                )
                            };
                            ui.label("Gap");
                            ui.label(gap_label);
                            ui.end_row();
                        }

                        let cc = corr_ref.cin;
                        ui.label("Holder T range");
                        ui.label(format!(
                            "{:.1} … {:.1} °C",
                            cc.holder_tmin, cc.holder_tmax
                        ));
                        ui.end_row();

                        ui.label("Out-of-phase");
                        let im_label = if corr_ref.cout.is_some() {
                            "corrected"
                        } else if run.curve_im.is_some() {
                            "empty holder has no _Im"
                        } else {
                            "no _Im file"
                        };
                        ui.label(im_label);
                        ui.end_row();

                        let outside_total = cc.cold_count + cc.warm_count;
                        if outside_total > 0 {
                            ui.label("Outside T range");
                            ui.label(format!(
                                "{} cold, {} warm (n={})",
                                cc.cold_count, cc.warm_count, outside_total
                            ));
                            ui.end_row();
                        }

                        if let Some(mean) = cc.compare_mean {
                            ui.label("Stored Δ");
                            let cmp_text = if mean < 0.1 {
                                format!("matches stored ({:.3})", mean)
                            } else {
                                format!("off by {:.2} (replaced)", mean)
                            };
                            ui.label(cmp_text);
                            ui.end_row();
                        }
                    });
                }
            }
        })
        .inner;

    action
}

// ── Notes card ────────────────────────────────────────────────────────────
fn notes_card(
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
            ui.heading("Notes");

            // Foreign-notes banner
            if let Some(entry) = state.notes_map.get(&run.id.to_lowercase()) {
                if entry.foreign {
                    ui.colored_label(
                        pal.warn_fg,
                        format!(
                            "{} already exists and is not a TX Studio notes file — left unchanged.",
                            tidy::basename(&entry.path.display().to_string()),
                        ),
                    );
                }
            }

            // Multiline text edit
            let current_text = state.note_text(&run.id);
            let mut new_text = current_text.clone();
            let te = egui::TextEdit::multiline(&mut new_text)
                .hint_text(
                    "Classify this run, items separated by ;",
                )
                .desired_rows(2)
                .lock_focus(true);
            if ui.add(te).changed() {
                state.set_note_text(&run.id, &new_text);
            }

            // Tag chips
            ui.add_space(4.0);
            let current_tags: Vec<&str> = parse_note_items(&current_text);
            ui.horizontal_wrapped(|ui| {
                for tag in NOTE_TAGS {
                    let is_on = current_tags.iter().any(|t| t.eq_ignore_ascii_case(tag));
                    let btn = egui::Button::new(
                        RichText::new(*tag)
                            .color(if is_on { pal.accent_text } else { pal.text }),
                    )
                    .fill(if is_on { pal.accent } else { pal.panel_alt })
                    .corner_radius(CornerRadius::same(10))
                    .small();

                    if ui.add(btn).clicked() {
                        let new_on = state.toggle_note_tag(&run.id, tag);
                        action = InspectorAction::None; // tags changed in state
                        let _ = new_on;
                    }
                }
            });

            // Marks / linked points
            let marks = state.marks_for(&run.id);
            if !marks.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new("Linked points").color(pal.text_muted).size(12.0));
                for m in &marks {
                    ui.horizontal(|ui| {
                        let label = if let Some(t) = m.t {
                            format!("{} @ {:.0} °C", m.text, t)
                        } else {
                            m.text.clone()
                        };
                        if ui.link(label).clicked() {
                            if let Some(t) = m.t {
                                action = InspectorAction::JumpToTemp(t);
                            }
                        }
                    });
                }
            }

            // Link button
            if ui.button("Link point").clicked() {
                action = InspectorAction::StartLink(run.id.clone());
            }
        })
        .inner;

    action
}

// ── Paramagnetic fit card ─────────────────────────────────────────────────
fn para_card(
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
            ui.heading("Paramagnetic fit");

            let pstate = state.para_state(&run.id);
            match &pstate {
                ParaState::NeedsCorrection => {
                    ui.colored_label(pal.text_muted, "Needs an empty-holder correction first.");
                }
                ParaState::Blocked(reason) => {
                    ui.colored_label(pal.warn_fg, reason.clone());
                }
                ParaState::Ready { candidates, active } => {
                    // Summary of active candidate
                    let c = &candidates[*active.min(&candidates.len().saturating_sub(1))];

                    let pct_text = if let Some(frac) = c.fraction {
                        format!("{} %", (frac * 100.0).round() as i32)
                    } else {
                        "χ ≤ 0".to_string()
                    };

                    ui.horizontal(|ui| {
                        ui.colored_label(
                            pal.accent,
                            RichText::new(&pct_text).size(18.0).strong(),
                        );
                        if let Some(se) = c.se {
                            ui.label(format!(
                                " ± {} % · at {:.0} °C",
                                (se * 100.0).round() as i32,
                                c.lo // approximate
                            ));
                        }
                    });

                    egui::Grid::new("para_stats").num_columns(2).show(ui, |ui| {
                        ui.label("Paramagnetic χ");
                        ui.label(format!("{:.2}", c.chi0));
                        ui.end_row();
                        ui.label("Curie constant C");
                        ui.label(format!("{:.0} K", c.c_const));
                        ui.end_row();
                        ui.label("Fit R²");
                        ui.label(format!("{:.3}", c.r2));
                        ui.end_row();
                        ui.label("Stretch");
                        ui.label(format!(
                            "{:.0} … {:.0} °C (n={})",
                            c.lo, c.hi, c.n_points
                        ));
                        ui.end_row();
                        if let Some(dt) = c.departure_t {
                            ui.label("Departure");
                            let dir_text = match c.departure_dir {
                                Some(1) => "χ rising above",
                                _ => "χ falling below",
                            };
                            ui.label(format!("{:.0} °C, {}", dt, dir_text));
                            ui.end_row();
                        }
                    });

                    // Candidate selector
                    if candidates.len() > 1 {
                        ui.add_space(4.0);
                        ui.label("Stretches following a hyperbola:");
                        for (i, cand) in candidates.iter().enumerate() {
                            let selected = i == *active;
                            let label = format!(
                                "{:.0}…{:.0} °C — {}",
                                cand.lo,
                                cand.hi,
                                if let Some(f) = cand.fraction {
                                    format!("{} %", (f * 100.0).round() as i32)
                                } else {
                                    "χ ≤ 0".to_string()
                                }
                            );
                            if ui
                                .selectable_value(&mut active.clone(), i, label)
                                .on_hover_text("Click to zoom plot to this stretch")
                                .changed()
                            {
                                state.set_para_pick(&run.id, cand.lo, cand.hi);
                                action = InspectorAction::JumpToRange(cand.lo, cand.hi);
                            }
                        }
                    }

                    // Departure markers as clickable labels
                    if let Some(dt) = c.departure_t {
                        ui.add_space(4.0);
                        if ui
                            .link(format!("→ Jump to departure at {:.0} °C", dt))
                            .clicked()
                        {
                            action = InspectorAction::JumpToTemp(dt);
                        }
                    }
                }
            }

            // Weiss temperature slider
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Weiss θ:");
                let mut theta = state.settings.para_theta;
                let dv = egui::DragValue::new(&mut theta)
                    .suffix(" K")
                    .range(-500.0..=500.0)
                    .speed(1.0);
                if ui.add(dv).changed() {
                    state.update_settings(|s| s.para_theta = theta);
                }
                ui.label("?").on_hover_text(
                    "0 = Curie law, fine for most paramagnetic minerals",
                );
            });

            // Mineral model section (collapsible)
            if state.settings.model_enabled {
                ui.add_space(8.0);
                let model_action = model_section(ui, state, run, pal);
                if let InspectorAction::JumpToRange(..) | InspectorAction::JumpToTemp(_) = &model_action {
                    action = model_action;
                }
            } else {
                if ui.button("Enable mineral model").clicked() {
                    state.update_settings(|s| s.model_enabled = true);
                }
            }
        })
        .inner;

    action
}

// ── Mineral model section ─────────────────────────────────────────────────
fn model_section(
    ui: &mut Ui,
    state: &mut TxState,
    run: &RunItem,
    pal: &ThemePalette,
) -> InspectorAction {
    let mut action = InspectorAction::None;

    ui.collapsing("Mineral Model", |ui| {
        let mix = state.mineral_mix();

        // Info line
        if let Some(info) = state.model_run_info(&run.id) {
            ui.label(format!(
                "Para χ(25 °C) = {:.0} ×10⁻⁶ SI · C = {:.0} K",
                info.para_chi_25, info.curie_constant
            ));
        }

        // Shift slider
        ui.add_space(4.0);
        let mut shift = state.settings.model_shifts.get(&run.id).copied().unwrap_or(0.0);
        let sv = egui::Slider::new(&mut shift, -2000.0..=2000.0)
            .suffix(" ×10⁻⁶ SI")
            .text("Shift");
        if ui.add(sv).changed() {
            state.set_model_shift(&run.id, shift);
        }

        if ui.button("Lay onto curve").on_hover_text(
            "Shift the model line onto measured data — slope stays",
        ).clicked() {
            // Auto-align via state helper
            let pstate = state.para_state(&run.id);
            let active_cand = match &pstate {
                ParaState::Ready { candidates, active } => candidates.get(*active),
                _ => None,
            };
            let aligned_shift = state.align_shift(&run.id, active_cand);
            state.set_model_shift(&run.id, aligned_shift);
        }

        if ui.button("Reset").clicked() {
            state.reset_mineral_mix();
        }

        // Mineral table
        ui.add_space(6.0);
        egui::Grid::new("mineral_table")
            .num_columns(4)
            .striped(true)
            .show(ui, |ui| {
                ui.strong("Mineral");
                ui.strong("vol %");
                ui.strong("k ×10⁻⁶ SI");
                ui.strong("θ (K)");
                ui.end_row();

                for mi in &mix {
                    let name = mi.name.to_string();
                    ui.label(&name);

                    // vol%
                    let mut pct = state
                        .settings
                        .model_mix
                        .get(mi.id)
                        .copied()
                        .unwrap_or(0.0);
                    if ui
                        .add(
                            egui::DragValue::new(&mut pct)
                                .suffix(" %")
                                .range(0.0..=100.0)
                                .speed(0.5),
                        )
                        .changed()
                    {
                        state.update_settings(|s| {
                            s.model_mix.insert(mi.id.to_string(), pct);
                        });
                    }

                    // k override
                    let mut k = mi.k;
                    if ui
                        .add(
                            egui::DragValue::new(&mut k)
                                .range(0.0..=50_000.0)
                                .speed(10.0),
                        )
                        .on_hover_text("Mean volume susceptibility at RT")
                        .changed()
                    {
                        state.update_settings(|s| {
                            s.model_props
                                .insert(mi.id.to_string(), MineralPropOverride {
                                    k: Some(k),
                                    theta: None,
                                });
                        });
                    }

                    // theta override
                    let mut theta = mi.theta.unwrap_or(0.0);
                    if ui
                        .add(
                            egui::DragValue::new(&mut theta)
                                .suffix(" K")
                                .range(-500.0..=500.0)
                                .speed(1.0),
                        )
                        .changed()
                    {
                        state.update_settings(|s| {
                            s.model_props
                                .insert(mi.id.to_string(), MineralPropOverride {
                                    k: None,
                                    theta: Some(Some(theta)),
                                });
                        });
                    }

                    ui.end_row();
                }
            });

        // Model χ readout at selected temp
        let model_chi = state.model_chi_at(physics::T_REF_C);
        ui.label(format!(
            "Model χ({:.0} °C) = {:.2} ×10⁻⁶ SI",
            physics::T_REF_C, model_chi
        ));

        if ui.button("Reset to monzogranite").clicked() {
            state.reset_mineral_mix();
        }
    });

    action
}

// ── Run info card ─────────────────────────────────────────────────────────
fn run_info_card(
    ui: &mut Ui,
    run: &RunItem,
    pal: &ThemePalette,
) -> InspectorAction {
    let mut action = InspectorAction::None;

    egui::Frame::group(ui.style())
        .inner_margin(Margin::same(8))
        .corner_radius(CornerRadius::same(6))
        .show(ui, |ui| {
            ui.heading("Run Info");

            let rows = &run.curve.rows;
            let temps: Vec<f32> = rows.iter().map(|r| r.temp).collect();
            let t_min = temps.iter().cloned().fold(f32::INFINITY, f32::min);
            let t_max = temps.iter().cloned().fold(f32::NEG_INFINITY, f32::max);

            egui::Grid::new("run_info").num_columns(2).show(ui, |ui| {
                ui.label("Specimen");
                ui.label(&run.label.spec);
                ui.end_row();

                ui.label("Piece");
                ui.label(&run.label.piece);
                ui.end_row();

                ui.label("Run code");
                ui.label(&run.label.run);
                ui.end_row();

                if let Some(ref rec) = run.record_entry {
                    if let Some(inst) = &rec.instrument {
                        ui.label("Instrument");
                        ui.label(inst);
                        ui.end_row();
                    }
                    if let Some(field) = rec.field {
                        ui.label("Field / freq.");
                        ui.label(format!("{:.0} A/m · {:.0} Hz", field, rec.freq.unwrap_or(0.0)));
                        ui.end_row();
                    }
                }

                ui.label("Temperature");
                ui.label(format!("{:.1} → {:.1} °C", t_min, t_max));
                ui.end_row();

                // Heating / cooling segment counts
                let segs = tx_core::holder::segments(&temps);
                let n_heat = segs.iter().filter(|s| **s == Segment::Heating).count();
                let n_cool = segs.iter().filter(|s| **s == Segment::Cooling).count();
                ui.label("Segments");
                ui.label(format!(
                    "heating (n={}), cooling (n={})",
                    n_heat, n_cool
                ));
                ui.end_row();

                ui.label("Points");
                ui.label(format!("(n={})", rows.len()));
                ui.end_row();

                ui.label("Duration");
                if rows.len() >= 2 {
                    let dur_min = (rows.last().unwrap().time - rows.first().unwrap().time) / 60.0;
                    ui.label(format!("{:.0} min", dur_min));
                } else {
                    ui.label("—");
                }
                ui.end_row();

                if let Some(ts) = run.timestamp_ms {
                    ui.label("Measured");
                    ui.label(fmt_datetime(Some(ts)));
                    if run.ts_from_name {
                        ui.label("(from name)");
                    }
                    ui.end_row();
                }
            });

            // Raw file path + open folder
            ui.add_space(4.0);
            ui.label(RichText::new(&run.id).color(pal.text_dim).size(11.0));

            if ui.button("Open folder").clicked() {
                let dir = PathBuf::from(&run.dir);
                action = InspectorAction::OpenFolder(dir);
            }
        })
        .inner;

    action
}

// ── Export card ───────────────────────────────────────────────────────────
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
            ui.heading("Export");

            ui.label(RichText::new(
                "Corrected .cur/.clw (+ _Im), per-run CSV, combined CSV and sources manifest go to *_corr folders.",
            ).color(pal.text_muted).size(12.0));

            // Check for existing outputs (overwrite confirmation)
            let mut targets = Vec::new();
            for rid in run_ids {
                if let Some(run) = state.runs.get(rid) {
                    let out_dir = tidy_output_dir(&run.dir);
                    targets.push(PathBuf::from(tidy::join_path(&out_dir, &tidy::stem_of(rid))));
                }
            }

            // Export Selected button
            let mut clicked = false;
            if ui.button(format!(
                "Export Selected (n={})",
                run_ids.len()
            )).clicked() {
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
                clicked = true;
            }

            // Export All button
            if !clicked {
                let all_sample_ids: Vec<String> = state
                    .sample_runs()
                    .iter()
                    .map(|r| r.id.clone())
                    .collect();

                if ui.add(
                    egui::Button::new(format!("Export All (n={})", all_sample_ids.len()))
                        .shortcut_text("Ctrl+Shift+E"),
                ).clicked() {
                    action = InspectorAction::ExportRuns {
                        run_ids: all_sample_ids,
                        confirmed: true,
                    };
                }
            }
        })
        .inner;

    action
}

// ── Multi-run selection card ──────────────────────────────────────────────
fn render_selection_card(
    ui: &mut Ui,
    state: &mut TxState,
    pal: &ThemePalette,
) -> InspectorAction {
    let mut action = InspectorAction::None;
    // Clone so the `state` borrow ends before the UI closures below.
    let selected: Vec<RunItem> =
        state.selected_runs().into_iter().cloned().collect();

    egui::Frame::group(ui.style())
        .inner_margin(Margin::same(8))
        .corner_radius(CornerRadius::same(6))
        .show(ui, |ui| {
            ui.heading(format!("{} runs", selected.len()));

            // Overlay paramagnetic summary
            if state.settings.para_enabled {
                let tags = state.overlay_tags(&state.selected_ids);
                for (id, tag) in &tags {
                    let pi_info = para_summary_line(state, id);
                    ui.horizontal(|ui| {
                        badge_responsive(ui, tag, pal.accent, pal.accent_text);
                        ui.label(&pi_info);
                    });
                }
            }

            // Compact run list
            egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                for r in &selected {
                    let color = if r.kind_label == "LT" { pal.warm_blue } else { pal.heat_red };
                    ui.horizontal(|ui| {
                        badge_responsive(ui, &r.label.run, color, Color32::WHITE);
                        ui.label(&r.stem);
                        let pair_text = state
                            .pair_dry(&r.id)
                            .map(|(d, _)| format!("− {}", tidy::stem_of(&d.main_path)))
                            .unwrap_or_else(|| "uncorrected".to_string());
                        ui.label(RichText::new(pair_text).color(pal.text_muted).size(11.0));
                    });
                }
            });

            // Batch export
            let run_ids: Vec<String> = selected.iter().map(|r| r.id.clone()).collect();
            if !run_ids.is_empty() {
                let export_action = export_card(ui, state, &run_ids, pal);
                if let InspectorAction::ExportRuns { .. } | InspectorAction::ConfirmOverwrite { .. } = &export_action {
                    action = export_action;
                }
            }
        })
        .inner;

    action
}

// ── Smoothing field (shared between dry and correction cards) ─────────────
fn holder_smoothing_field(
    ui: &mut Ui,
    state: &mut TxState,
    run: &RunItem,
    pal: &ThemePalette,
    compact: bool,
) -> InspectorAction {
    let mut action = InspectorAction::None;

    let label = if compact {
        format!("Smoothing of {} before subtraction", tidy::stem_of(&run.dir))
    } else {
        "Smoothing before subtraction".to_string()
    };

    ui.label(label);

    let current = state.smooth_for(&run.id);
    let has_stored = tx_core::holder::has_stored_smoothing(&run.curve.rows);
    let stored_n = if has_stored {
        tx_core::holder::stored_smoothing_n(&run.curve.rows)
    } else {
        0
    };

    ui.horizontal(|ui| {
        // Running mean
        let rm_label = format!("Running mean (n={})", state.settings.smooth_n);
        if ui.selectable_label(matches!(current, SmoothingMode::Smooth(_)), &rm_label).clicked() {
            state.set_holder_smooth(&run.id, SmoothChoice::RunningMean(state.settings.smooth_n));
        }

        // Stored
        let st_label =
            format!("From file{}", if has_stored { "" } else { " (none)" });
        let stored_resp = ui.add_enabled(has_stored, egui::Button::new(&st_label))
            .on_hover_text(
                if has_stored {
                    format!("Uses smoothing from the file (n={})", stored_n)
                } else {
                    "This file carries no stored smoothing".to_string()
                },
            );
        if stored_resp.clicked() && has_stored {
            state.set_holder_smooth(&run.id, SmoothChoice::Stored);
        }

        // None
        if ui.selectable_label(matches!(current, SmoothingMode::None), "None").clicked() {
            state.set_holder_smooth(&run.id, SmoothChoice::None);
            ui.colored_label(
                pal.warn_fg,
                "Not smoothed: noise goes straight into the corrected curve.",
            );
        }
    });

    // N control when running mean is active
    if matches!(current, SmoothingMode::Smooth(_)) {
        ui.horizontal(|ui| {
            let mut n = state.settings.smooth_n as i64;
            if ui.button("−").clicked() && n > 1 {
                n -= 2;
                if n < 1 { n = 1; }
                if n % 2 == 0 { n += 1; }
                state.set_global_smooth_n(n as usize);
            }
            ui.add(egui::DragValue::new(&mut n).range(1..=51));
            if ui.button("+").clicked() && n < 51 {
                n += 2;
                if n > 51 { n = 51; }
                if n % 2 == 0 { n += 1; }
                state.set_global_smooth_n(n as usize);
            }
        });
    }

    // Noise warning
    let noise = tx_core::holder::noise_sigma(
        &run.curve.rows.iter().map(|r| r.csusc).collect::<Vec<f32>>(),
    );
    if noise > 5.0 {
        ui.colored_label(
            pal.warn_fg,
            format!("High noise σ = {:.1} — smoothing recommended.", noise),
        );
    }

    action
}

// ── Para summary line (for multi-run overlay) ─────────────────────────────
fn para_summary_line(state: &mut TxState, run_id: &str) -> String {
    let pstate = state.para_state(run_id);
    match &pstate {
        ParaState::NeedsCorrection => "no correction".to_string(),
        ParaState::Blocked(_) => "after heating".to_string(),
        ParaState::Ready { candidates, active } => {
            if let Some(c) = candidates.get(*active) {
                format!(
                    "{} % · {:.0}…{:.0} °C",
                    c.fraction.map(|f| (f * 100.0).round() as i32).unwrap_or(0),
                    c.lo,
                    c.hi,
                )
            } else {
                "—".to_string()
            }
        }
    }
}

// ── Public helpers (export logic) ─────────────────────────────────────────

/// Per-run CSV name following lab convention: `<spec>-<piece><run>.csv`
pub fn csv_name(label: &RunLabelResult, stem_fallback: &str) -> String {
    if !label.spec.is_empty() && !label.run.is_empty() {
        format!("{}-{}{}.csv", label.spec, label.piece, label.run)
    } else {
        format!("{}.csv", stem_fallback)
    }
}

/// Generate a sources manifest text for an export group.
pub fn sources_text(
    base: &str,
    entries: &[SourceManifestEntry],
    pairing_rule: &str,
) -> String {
    let pad = |s: &str, n: usize| format!("{:<width$}", s, width = n);

    let mut lines = vec![
        format!(
            "{} - empty-holder correction (TX Studio, {})",
            base,
            chrono_now()
        ),
        format!(
            "pairing: {}",
            if pairing_rule == "nearest" { "nearest in time" } else { "latest before the run" }
        ),
        "CSUSC = TSUSC - smoothed empty holder at the same temperature (heating / cooling branches separate); NSUSC = CSUSC / max(CSUSC)"
            .to_string(),
        "-".repeat(126),
        format!(
            "{}{}{}{}{}{}{}\t{}",
            pad("run", 26),
            pad("empty holder", 22),
            pad("smoothing", 16),
            pad("run date", 12),
            pad("holder date", 12),
            pad("gap", 8),
            pad("Im", 5),
            "notes",
        ),
    ];

    for e in entries {
        let gap = match (e.run_time, e.holder_time) {
            (Some(rt), Some(ht)) => {
                let d = ((ht - rt) as f64 / DAY_MS).round() as i32;
                format!("{}d", d)
            }
            _ => "?".to_string(),
        };

        let smooth = match &e.smoothing {
            SmoothingMode::None => "none".to_string(),
            SmoothingMode::Stored => {
                if e.stored_n > 1 {
                    format!("file (mean {})", e.stored_n)
                } else {
                    "file".to_string()
                }
            }
            SmoothingMode::Smooth(n) => format!("mean {}", n),
        };

        let mut notes = Vec::new();
        if !e.auto_pairing {
            notes.push("empty holder chosen by hand".to_string());
        }
        if e.cold_count + e.warm_count > 0 {
            notes.push(format!(
                "{} pts outside T range ({} cold, {} warm), held",
                e.cold_count + e.warm_count,
                e.cold_count,
                e.warm_count,
            ));
        }
        if let Some(mean) = e.compare_mean {
            if mean < 0.1 {
                notes.push(format!("matches stored ({:.3} mean)", mean));
            } else {
                notes.push(format!("replaces stored (off by {:.2} mean)", mean));
            }
        }

        lines.push(format!(
            "{}{}{}{}{}{}{}\t{}",
            pad(&e.stem, 26),
            pad(&e.holder_stem, 22),
            pad(&smooth, 16),
            pad(&iso_date(e.run_time), 12),
            pad(&iso_date(e.holder_time), 12),
            pad(&gap, 8),
            pad(if e.has_im { "yes" } else { "-" }, 5),
            notes.join("; "),
        ));
    }

    lines.join("\r\n") + "\r\n"
}

/// A manifest entry for the sources text.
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

/// Write corrected curves + CSV into *_corr folders. Returns number of files written.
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
            "nearest", // TODO: read from settings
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
        pub h: u32,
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
