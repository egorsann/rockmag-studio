pub mod theme;
pub mod state;
pub mod tree;
pub mod plot;
pub mod inspector;
pub mod modals;
pub mod info_icon;

use std::path::PathBuf;
use egui::{Context, Ui};

// Re-export key types for external consumers.
pub use state::{TxState, Settings, CompMode, ViewMode, ThemeMode, SmoothChoice};
pub use theme::ThemePalette;

// Wire in the module-level types used across this file.
use inspector::InspectorAction;
use modals::{ModalAction, ModalState, OverwritePrompt, ToastMsg};
use plot::{PlotAction, PlotState};
use tree::{TreeAction, TreeState};

// ---------------------------------------------------------------------------
// TxApp – top-level application state for the TX tab
// ---------------------------------------------------------------------------
pub struct TxApp {
    pub state: TxState,
    pub tree: TreeSidebarState,
    pub inspector_state: InspectorUiState,
    pub plot: PlotState,
    pub modals: ModalState,

    /// When `new_embedded` receives a `.cur`/`.clw` file path it sets this
    /// so the sidebar can auto-select after the scan completes.
    pending_select: Option<String>,

    /// Cached tidy proposals (refreshed each scan).
    tidy_cache: Vec<TidyProposal>,

    /// Running count of runs for statusbar display.
    run_count: usize,
}

// ---------------------------------------------------------------------------
// TreeSidebarState – UI state for the tree sidebar wrapper
// ---------------------------------------------------------------------------
pub struct TreeSidebarState {
    pub inner: TreeState,
}

impl Default for TreeSidebarState {
    fn default() -> Self {
        Self {
            inner: TreeState::default(),
        }
    }
}

// ---------------------------------------------------------------------------
// InspectorUiState – UI state for the inspector panel wrapper
// ---------------------------------------------------------------------------
pub struct InspectorUiState {
    pub visible: bool,
}

impl Default for InspectorUiState {
    fn default() -> Self {
        Self { visible: false }
    }
}

// ---------------------------------------------------------------------------
// TidyProposal – canonical definition lives in the `modals` module.
// ---------------------------------------------------------------------------
pub type TidyProposal = modals::TidyProposal;

// ---------------------------------------------------------------------------
// TxApp implementation
// ---------------------------------------------------------------------------
impl TxApp {
    // -----------------------------------------------------------------------
    // Construction
    // -----------------------------------------------------------------------
    pub fn new_embedded(ctx: &Context, initial_path: Option<PathBuf>) -> Self {
        let settings = state::load_settings();
        Self::new_embedded_with_settings(ctx, initial_path, settings)
    }

    pub fn new_embedded_with_settings(
        _ctx: &Context,
        initial_path: Option<PathBuf>,
        settings: Settings,
    ) -> Self {
        let mut auto_select_id: Option<String> = None;
        let root: Option<PathBuf> = if let Some(ref p) = initial_path {
            if p.is_file() {
                auto_select_id = Some(tx_core::parser::run_id(&p.to_string_lossy()));
                p.parent().map(|d| d.to_path_buf())
            } else if p.is_dir() {
                Some(p.clone())
            } else {
                None
            }
        } else {
            settings.last_root.as_ref().filter(|d| d.is_dir()).cloned()
        };

        let mut tx_state = TxState::new();
        tx_state.settings = settings;
        if let Some(root_dir) = root {
            tx_state.settings.last_root = Some(root_dir.clone());
            state::save_settings(&tx_state.settings);
            tx_state.start_scan(root_dir);
        }

        Self {
            state: tx_state,
            tree: TreeSidebarState::default(),
            inspector_state: InspectorUiState::default(),
            plot: PlotState::default(),
            modals: ModalState::default(),
            pending_select: auto_select_id,
            tidy_cache: Vec::new(),
            run_count: 0,
        }
    }

    // -----------------------------------------------------------------------
    // Theme application
    // -----------------------------------------------------------------------
    /// Global theme from the shell's Theme menu. TX keeps its own System/Light/Dark cycler in the toolbar;
    /// this sets Light or Dark for every tab at once and persists it with the TX settings.
    pub fn set_global_theme(&mut self, ctx: &Context, dark: bool) {
        let mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
        self.state.update_settings(|s| s.theme = mode);
        theme::apply_egui_theme(ctx, dark);
    }

    pub fn apply_tab_style(&self, ctx: &Context) {
        let dark = match self.state.settings.theme {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => ctx.global_style().visuals.dark_mode,
        };
        theme::apply_egui_theme(ctx, dark);
    }

    // -----------------------------------------------------------------------
    // Persistence on exit
    // -----------------------------------------------------------------------
    pub fn save_on_exit(&mut self) {
        self.state.flush_notes();
        state::save_settings(&self.state.settings);
    }

    /// A file or folder the shell routed here because it was dropped on another tab: scan its folder, and select the
    /// run of a dropped `.cur`/`.clw` once the scan lands.
    pub fn open_dropped(&mut self, p: PathBuf) {
        if p.is_dir() {
            self.state.start_scan(p.clone());
            self.state.update_settings(|s| s.last_root = Some(p));
        } else if is_curve_ext(&p) {
            self.pending_select = Some(tx_core::parser::run_id(&p.to_string_lossy()));
            if let Some(d) = p.parent() {
                let d = d.to_path_buf();
                self.state.start_scan(d.clone());
                self.state.update_settings(|s| s.last_root = Some(d));
            }
        }
    }

    // -----------------------------------------------------------------------
    // Main UI entry point — renders the full TX Studio interface inside `ui`
    // -----------------------------------------------------------------------
    pub fn ui_tab(&mut self, ui: &mut Ui) {
        self.run_ui_guarded(ui, Self::frame_body);
    }

    fn run_ui_guarded(&mut self, ui: &mut Ui, render: impl FnOnce(&mut Self, &mut Ui)) {
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render(self, ui)));
        if let Err(payload) = res {
            let msg = payload
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| payload.downcast_ref::<String>().map(|s| s.as_str()))
                .unwrap_or("unexpected error");
            // Reset transient drag/modal/link state so the next frame cannot re-trigger the panic.
            self.plot.drag_start = None;
            self.plot.drag_end = None;
            self.plot.drag_mode = None;
            self.plot.annotation_trigger = None;
            self.state.pending_link = None;
            self.modals.overwrite_confirm = None;
            self.modals.mark_editor = None;
            let text = format!("Recovered from rendering error: {msg}");
            self.state.status_message = text.clone();
            self.modals.toast = Some(ToastMsg {
                text,
                expires: std::time::Instant::now() + std::time::Duration::from_secs(8),
                action_label: None,
            });
        }
    }

    fn frame_body(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();

        // ── 0. Poll background scan results ───────────────────────────────
        if self.state.poll_scan() {
            self.tidy_cache = modals::collect_tidy_proposals(&self.state);
            self.run_count = self.state.visible_ids.len();
            if !self.tidy_cache.is_empty() {
                self.modals.toast = Some(ToastMsg {
                    text: format!("Tidy proposals (n={})", self.tidy_cache.len()),
                    expires: std::time::Instant::now()
                        + std::time::Duration::from_secs(5),
                    action_label: Some("Tidy".into()),
                });
            }
            // Invalidate any cached tree data.
            self.tree.inner.cached_tree = None;

            // Auto-select if we arrived from a .cur/.clw file path.
            if let Some(target) = self.pending_select.take() {
                if self.state.runs.contains_key(&target) {
                    self.state.select_one(&target);
                } else if let Some(found) = self
                    .state
                    .runs
                    .values()
                    .find(|r| r.stem.eq_ignore_ascii_case(&target))
                    .map(|r| r.id.clone())
                {
                    self.state.select_one(&found);
                }
            }
        }

        // ── 1. Keyboard shortcuts (global, but skip when typing) ──────────
        let wants_input = ctx.egui_wants_keyboard_input();
        if !wants_input {
            // Ctrl+O – open folder
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::O)) {
                self.open_folder_dialog();
            }
            // Ctrl+F – focus search in sidebar
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
                self.tree.inner.search_focus = true;
                let focus_id = ui.scope_id().with("tree_search");
                ctx.memory_mut(|m| m.request_focus(focus_id));
            }
            // Ctrl+Shift+E – export all runs
            if ctx.input_mut(|i| {
                i.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::E,
                )
            }) {
                self.export_all_runs();
            }
            // F5 – rescan
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F5)) {
                self.rescan_root();
            }
            // Shift+W – Both components (check Shift before bare W so egui logical matching doesn't swallow Shift+W)
            if ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::SHIFT, egui::Key::W)
            }) {
                self.state.update_settings(|s| s.comp_mode = CompMode::Both);
            } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::W)) {
                // W – toggle In / Out-of-phase
                self.cycle_comp_mode(false);
            }
            // Q / E – prev / next run
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Q)) {
                self.nav_run(-1);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::E)) {
                self.nav_run(1);
            }
            // Escape – reset zoom / close modal
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.handle_escape();
            }

            // Tree keyboard navigation (arrows, J/K, Ctrl+A, …). Key
            // consumption is handled inside; nothing further to dispatch.
            let _consumed = tree::handle_tree_keys(
                &ctx,
                &mut self.state,
                &mut self.tree.inner,
            );
        }

        // ── 2. Resolve current palette for child widgets ──────────────────
        let dark_flag = match self.state.settings.theme {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => ctx.global_style().visuals.dark_mode,
        };
        if ctx.global_style().visuals.dark_mode != dark_flag {
            theme::apply_egui_theme(&ctx, dark_flag);
        }
        let pal = theme::palette(dark_flag);

        // ── Menu bar: the chrome slot AMS/ARM/ARM Curve already show, so flipping tabs never pops a
        // row in or out. File actions call the same methods as the toolbar buttons.
        egui::Panel::top("tx_menu_bar").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if ui.button("Open Folder ...   (Ctrl+O)").clicked() { self.open_folder_dialog(); }
                    if ui.button("Rescan current folder   (F5)").clicked() { self.rescan_root(); }
                    if ui.button("Export all corrected curves   (Ctrl+Shift+E)").clicked() { self.export_all_runs(); }
                });
                ui.menu_button("View", |ui| {
                    let cur = self.state.settings.comp_mode;
                    for (m, name) in [
                        (CompMode::In, "In-phase"),
                        (CompMode::Out, "Out-of-phase"),
                        (CompMode::Both, "Both"),
                    ] {
                        if ui.selectable_label(cur == m, name).clicked() {
                            self.state.update_settings(|s| s.comp_mode = m);
                        }
                    }
                });
                        // About / shortcuts tooltip
                ui.menu_button("Help", |ui| {
                    crate::info_icon::shortcut_rows(ui);
                });

            });
        });

        // ── 3. Toolbar panel (top) ────────────────────────────────────────
        egui::Panel::top("tx_toolbar")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // Open folder button
                    if ui.button("📂 Open Folder").on_hover_text("Open a root folder (Ctrl+O)").clicked() {
                        self.open_folder_dialog();
                    }

                    ui.separator();

                    // Breadcrumb (... > parent > leaf)
                    if let Some(root) = self.state.root.clone() {
                        let parts: Vec<String> = root
                            .components()
                            .filter_map(|c| {
                                let s = c.as_os_str().to_string_lossy();
                                if s == "/" || s.is_empty() { None } else { Some(s.into_owned()) }
                            })
                            .collect();
                        let shown = if parts.len() > 2 {
                            format!("… › {} › {}", parts[parts.len() - 2], parts[parts.len() - 1])
                        } else {
                            root.display().to_string()
                        };
                        if ui
                            .button(egui::RichText::new(&shown).color(pal.text_muted))
                            .on_hover_text(format!("{}\nClick to reveal folder", root.display()))
                            .clicked()
                        {
                            open_in_file_manager(&root);
                        }
                    } else {
                        ui.colored_label(pal.text_dim, "No folder open");
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {

                        // Tidy button (only when proposals exist)
                        if !self.tidy_cache.is_empty() {
                            if ui
                                .button(format!("🧹 Tidy up (n={})", self.tidy_cache.len()))
                                .clicked()
                            {
                                self.modals.tidy_open = true;
                                self.modals.tidy_current = 0;
                                if let Some(ref _root) = self.state.root {
                                    // Convert cached proposals into real ones.
                                    self.modals.tidy_queue =
                                        modals::collect_tidy_proposals(&self.state);
                                }
                            }
                        }

                        // Theme switcher
                        let theme_label = match self.state.settings.theme {
                            ThemeMode::System => "🖥 System",
                            ThemeMode::Light => "☀ Light",
                            ThemeMode::Dark => "🌙 Dark",
                        };
                        if ui.button(theme_label).clicked() {
                            let next = match self.state.settings.theme {
                                ThemeMode::System => ThemeMode::Light,
                                ThemeMode::Light => ThemeMode::Dark,
                                ThemeMode::Dark => ThemeMode::System,
                            };
                            self.state.update_settings(|s| s.theme = next);
                        }

                        // Export all
                        if ui
                            .button("💾 Export All (Ctrl+Shift+E)")
                            .on_hover_text("Export all corrected curves")
                            .clicked()
                        {
                            self.export_all_runs();
                        }
                    });
                });
            });

        // ── 4. Status bar panel (bottom) ──────────────────────────────────
        egui::Panel::bottom("tx_statusbar")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if self.state.loading {
                        ui.spinner();
                    }
                    ui.colored_label(pal.text_muted, &self.state.status_message);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let dry_n = self.state.dry_runs().len();
                        let run_n = self.state.runs.values().filter(|r| !r.is_dry_run).count();
                        ui.colored_label(
                            pal.text_dim,
                            format!("runs (n={}) · empty holders (n={})", run_n, dry_n),
                        );
                        ui.separator();
                        ui.colored_label(
                            pal.text_dim,
                            "Right-drag zoom · drag pan · Ctrl+wheel zoom \
                             · dbl-click / Esc reset · hover Po, Mag… \
                             · Alt crosshair · Alt+click mark · Q/E · W",
                        );
                    });
                });
            });

        // ── 5. Left sidebar (tree) ────────────────────────────────────────
        let sw = self.state.settings.sidebar_width.clamp(180.0, 420.0);
        let side_resp = egui::Panel::left("tx_sidebar")
            .resizable(true)
            .default_size(sw)
            .min_size(180.0)
            .max_size(480.0)
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width());
                let root_ref = self.state.root.clone();
                let action = tree::draw_sidebar(
                    ui,
                    &mut self.state,
                    &mut self.tree.inner,
                    &pal,
                    root_ref.as_deref(),
                );
                self.dispatch_tree_action(action);
            });
        self.state.settings.sidebar_width = side_resp.response.rect.width().clamp(180.0, 480.0);

        // ── 6. Right inspector panel ──────────────────────────────────────
        let selected = self.state.selected_ids.clone();
        if !selected.is_empty() && self.state.root.is_some() {
            self.inspector_state.visible = true;
            let mut insp_action = InspectorAction::None;
            egui::Panel::right("tx_inspector")
                .resizable(true)
                .default_size(340.0)
                .min_size(260.0)
                .max_size(520.0)
                .show(ui, |ui| {
                    ui.set_max_width(ui.available_width());
                    insp_action = inspector::render_inspector(
                        &ctx,
                        ui,
                        &mut self.state,
                    );
                });
            self.dispatch_inspector_action(insp_action);
        } else {
            self.inspector_state.visible = false;
        }

        // ── 7. Central viewer panel ───────────────────────────────────────
        egui::CentralPanel::default()
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width());
                if self.state.root.is_none() {
                    self.render_empty_state(ui);
                } else {
                    self.render_run_viewer(ui, &pal);
                }

                // Drag-and-drop support: open a folder dropped onto the window.
                let dropped = ctx.input(|i| i.raw.dropped_files.clone());
                if !dropped.is_empty() {
                    for f in &dropped {
                        let p = f.path().to_path_buf();
                        if p.is_dir() || is_curve_ext(&p) {
                            let open_path = if p.is_file() {
                                p.parent().map(|d| d.to_path_buf())
                                    .unwrap_or_else(|| PathBuf::from("."))
                            } else {
                                p.clone()
                            };
                            self.state.start_scan(open_path.clone());
                            self.state.update_settings(|s| s.last_root = Some(open_path));
                            break;
                        }
                    }
                }
            });

        // ── 8. Modals overlay ─────────────────────────────────────────────
        let m_action = modals::draw_modals(
            &ctx,
            &mut self.state,
            &mut self.modals,
            &pal,
        );
        self.dispatch_modal_action(m_action);
    }

    // -----------------------------------------------------------------------
    // Empty-state card (no folder open)
    // -----------------------------------------------------------------------
    fn render_empty_state(&mut self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(80.0);
            ui.heading("RockMag Studio — TX Tab");
            ui.separator();
            ui.label("Open a folder of runs to begin.");
            ui.add_space(12.0);
            if ui.button("📂 Open Folder…").clicked() {
                self.open_folder_dialog();
            }
            ui.add_space(8.0);
            ui.colored_label(
                ui.visuals().text_color(),
                "Tip: drag and drop a folder or .cur file onto the window.",
            );
        });
    }

    // -----------------------------------------------------------------------
    // Run viewer (header + controls + plot)
    // -----------------------------------------------------------------------
    fn render_run_viewer(&mut self, ui: &mut Ui, pal: &ThemePalette) {
        let selected_ids = self.state.selected_ids.clone();

        // ── Header ────────────────────────────────────────────────────────
        if selected_ids.len() > 1 {
            ui.horizontal(|ui| {
                ui.strong(format!("{} runs overlaid", selected_ids.len()));
                ui.colored_label(pal.text_dim, format!("(n={})", selected_ids.len()));
            });
        } else if let Some(run_id) = selected_ids.first() {
            if let Some(run) = self.state.runs.get(run_id.as_str()).cloned() {
                ui.horizontal_wrapped(|ui| {
                    let spec_title = if !run.label.piece.is_empty() {
                        format!("{}-{} · {}", run.label.spec, run.label.piece, run.label.run)
                    } else {
                        run.stem.clone()
                    };
                    ui.strong(egui::RichText::new(spec_title).size(15.0).color(pal.text));

                    if run.is_dry_run {
                        theme::badge(ui, "empty holder", pal.pill_empty_bg, pal.pill_empty_fg);
                    } else if run.kind_label == "LT" {
                        theme::badge(ui, "low-T cryostat", pal.pill_lt_bg, pal.pill_lt_fg);
                    } else {
                        theme::badge(ui, "high-T furnace", pal.pill_ht_bg, pal.pill_ht_fg);
                    }

                    if let Some(date_ms) = run.timestamp_ms {
                        ui.colored_label(pal.text_muted, crate::state::fmt_datetime_nice(date_ms));
                    }

                    ui.colored_label(pal.text_dim, format!("(n={} pts)", run.curve.rows.len()));

                    if !run.is_dry_run {
                        if let Some((dry, _)) = self.state.pair_dry(run_id) {
                            let hstem = std::path::Path::new(&dry.main_path)
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or("holder");
                            ui.colored_label(
                                pal.text_dim,
                                format!("· corrected with {}", hstem),
                            );
                        }
                    }

                    if let Some(ref rec) = run.record_entry {
                        if let Some(f) = rec.field {
                            ui.colored_label(pal.text_dim, format!("· {:.0} A/m", f));
                        }
                        if let Some(freq) = rec.freq {
                            ui.colored_label(pal.text_dim, format!("· {:.0} Hz", freq));
                        }
                    }
                });
            }
        }

        ui.separator();

        // ── Control bar ───────────────────────────────────────────────────
        let mut plot_needs_redraw = false;
        let has_any_im = selected_ids
            .iter()
            .any(|id| self.state.runs.get(id).and_then(|r| r.curve_im.as_ref()).is_some());

        ui.horizontal_wrapped(|ui| {
            let cur_vm = self.state.settings.view_mode;
            ui.colored_label(pal.text_dim, "View");
            egui::Frame::new()
                .fill(pal.panel_alt)
                .stroke(egui::Stroke::new(1.0, pal.border))
                .corner_radius(egui::CornerRadius::same(5))
                .inner_margin(egui::Margin::symmetric(3, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (label, mode) in &[
                            ("Corrected", ViewMode::Corrected),
                            ("Raw vs holder", ViewMode::Raw),
                            ("Normalized", ViewMode::Norm),
                            ("1/χ", ViewMode::Inverse),
                        ] {
                            let active = cur_vm == *mode;
                            let btn = egui::Button::new(
                                egui::RichText::new(*label)
                                    .size(11.5)
                                    .color(if active { pal.text } else { pal.text_muted }),
                            )
                            .fill(if active { pal.panel } else { egui::Color32::TRANSPARENT })
                            .stroke(if active {
                                egui::Stroke::new(1.0, pal.border_strong)
                            } else {
                                egui::Stroke::NONE
                            })
                            .corner_radius(egui::CornerRadius::same(4))
                            .min_size(egui::vec2(0.0, 24.0));
                            if ui.add(btn).clicked() {
                                let m = *mode;
                                self.state.update_settings(|s| s.view_mode = m);
                                self.plot.y_range = None;
                                plot_needs_redraw = true;
                            }
                        }
                    });
                });

            ui.add_space(6.0);

            let cur_cm = self.state.settings.comp_mode;
            ui.colored_label(pal.text_dim, "Component");
            egui::Frame::new()
                .fill(pal.panel_alt)
                .stroke(egui::Stroke::new(1.0, pal.border))
                .corner_radius(egui::CornerRadius::same(5))
                .inner_margin(egui::Margin::symmetric(3, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (label, mode) in &[
                            ("In-phase", CompMode::In),
                            ("Out-of-phase", CompMode::Out),
                            ("Both", CompMode::Both),
                        ] {
                            let active = cur_cm == *mode;
                            let is_out_btn = *mode != CompMode::In;
                            // Legacy TX Studio rule (styles.css #segComp button.on[data-c="out"]): while the
                            // imaginary component is what's on screen, outline that button in red so it isn't
                            // read as in-phase by mistake. "Both" keeps its plain active treatment.
                            let out_showing = active && *mode == CompMode::Out;
                            let fg = if out_showing {
                                pal.bad
                            } else if active && is_out_btn {
                                pal.out_phase_color
                            } else if active {
                                pal.text
                            } else if is_out_btn && !has_any_im {
                                pal.text_dim
                            } else {
                                pal.text_muted
                            };
                            let btn = egui::Button::new(egui::RichText::new(*label).size(11.5).color(fg))
                                .fill(if active { pal.panel } else { egui::Color32::TRANSPARENT })
                                .stroke(if out_showing {
                                    egui::Stroke::new(1.5, pal.bad)
                                } else if active {
                                    egui::Stroke::new(1.0, if is_out_btn { pal.out_phase_color } else { pal.border_strong })
                                } else {
                                    egui::Stroke::NONE
                                })
                                .corner_radius(egui::CornerRadius::same(4))
                                .min_size(egui::vec2(0.0, 24.0));
                            if ui.add(btn).clicked() {
                                let m = *mode;
                                self.state.update_settings(|s| s.comp_mode = m);
                                self.plot.y_range = None;
                                if m != CompMode::In && !has_any_im && !selected_ids.is_empty() {
                                    self.state.status_message =
                                        "No out-of-phase (_Im) file found for selected run.".into();
                                }
                                plot_needs_redraw = true;
                            }
                        }
                    });
                });

            if ui.button("PNG").on_hover_text("Export plot as PNG").clicked() {
                self.export_plot_png_dialog();
            }
        });

        ui.horizontal_wrapped(|ui| {
            let s = &self.state.settings;
            let toggles: [(&str, bool, egui::Color32, fn(&mut Settings)); 7] = [
                ("Heating / warming", s.show_heating, pal.heat_red, |st| st.show_heating = !st.show_heating),
                ("Cooling", s.show_cooling, pal.cool_color, |st| st.show_cooling = !st.show_cooling),
                ("Points", s.show_markers, pal.text_muted, |st| st.show_markers = !st.show_markers),
                ("Paramagnetic", s.para_enabled, pal.para_purple, |st| st.para_enabled = !st.para_enabled),
                ("Transitions", s.show_refs, pal.ref_line, |st| st.show_refs = !st.show_refs),
                ("Stored correction", s.use_stored_smoothing, pal.holder_color, |st| st.use_stored_smoothing = !st.use_stored_smoothing),
                ("Model", s.model_enabled, pal.model_olive, |st| st.model_enabled = !st.model_enabled),
            ];
            for (label, active, swatch_col, field_fn) in toggles {
                let chip = egui::Frame::new()
                    .fill(if active { pal.panel_alt } else { egui::Color32::TRANSPARENT })
                    .stroke(egui::Stroke::new(1.0, if active { pal.border_strong } else { pal.border }))
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::symmetric(9, 4));
                let r = chip.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let (sr, _) = ui.allocate_exact_size(egui::vec2(10.0, 4.0), egui::Sense::hover());
                        let col = if active { swatch_col } else { pal.text_dim };
                        ui.painter().line_segment(
                            [sr.left_center(), sr.right_center()],
                            egui::Stroke::new(2.0, col),
                        );
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(label)
                                    .color(if active { pal.text } else { pal.text_dim }),
                            )
                            .selectable(false),
                        );
                    });
                });
                let chip_resp = ui
                    .interact(
                        r.response.rect,
                        ui.scope_id().with(("tx_chip", label)),
                        egui::Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if chip_resp.clicked() {
                    self.state.update_settings(field_fn);
                    plot_needs_redraw = true;
                }
            }
        });

        ui.separator();

        // ── Plot area ─────────────────────────────────────────────────────
        let plot_action = plot::draw_plot(
            ui,
            &mut self.state,
            &mut self.plot,
            &selected_ids,
        );
        match plot_action {
            PlotAction::None | PlotAction::Zoomed | PlotAction::ZoomToTemp(_) => {}
            PlotAction::SelectPoints(lo, hi) => {
                self.plot.x_range = Some([lo, hi]);
                self.plot.y_range = None;
            }
            PlotAction::AltClickedPoint { run_id, comp, idx, temp, .. } => {
                let comp_str = match comp {
                    CompMode::Out => "out",
                    _ => "in",
                };
                self.modals.open_mark_editor(&run_id, comp_str, idx as i32, temp, None, None);
            }
            PlotAction::LinkPlaced { run_id, idx, temp } => {
                if let Some(pending) = self.state.pending_link.take() {
                    let target_rid = if pending.run_id.is_empty() { run_id } else { pending.run_id };
                    let comp_str = match self.state.settings.comp_mode {
                        CompMode::Out => "out",
                        _ => "in",
                    };
                    let link_entry = crate::state::LinkEntry {
                        stem: pending.item_text.clone(),
                        i: Some(idx as i32),
                        comp: Some(comp_str.to_string()),
                        t: Some(temp),
                    };
                    self.state.set_link(&target_rid, &pending.item_text, Some(link_entry));
                    self.state.status_message = format!("Linked note to {:.1} °C", temp);
                }
            }
            PlotAction::MarkMoved { run_id, mark_id, ax, ay } => {
                self.state.move_mark(&run_id, &mark_id, ax as f64, ay as f64);
            }
            PlotAction::DismissHop(id) => {
                self.plot.dismissed_hops.insert(id.clone());
                let parts: Vec<&str> = id.split(':').collect();
                if parts.len() >= 3 {
                    let rid = parts[0];
                    let mineral = parts[parts.len() - 1];
                    let mut cur = self.state.ack_of(rid, "hop").unwrap_or_default();
                    if !cur.contains(mineral) {
                        if !cur.is_empty() {
                            cur.push(',');
                        }
                        cur.push_str(mineral);
                        self.state.set_ack(rid, "hop", Some(&cur));
                    }
                }
            }
        }

        let _ = plot_needs_redraw;
    }

    // -----------------------------------------------------------------------
    // Folder open dialog
    // -----------------------------------------------------------------------
    fn open_folder_dialog(&mut self) {
        if std::env::var_os("ROCKMAG_HEADLESS_AUDIT").is_some() {
            return; // headless audit: no native window over anyone's desktop
        }
        if let Some(dir) = rfd::FileDialog::new()
            .set_title("Open root folder of runs")
            .pick_folder()
        {
            self.state.start_scan(dir.clone());
            self.state.update_settings(|s| s.last_root = Some(dir));
        }
    }

    // -----------------------------------------------------------------------
    // Export all corrected curves to *_corr subfolders
    // -----------------------------------------------------------------------
    fn export_all_runs(&mut self) {
        let ids: Vec<String> = self.state.visible_ids.clone();
        if ids.is_empty() {
            return;
        }
        self.modals.overwrite_confirm = None; // reset
        self.export_confirmed(ids);
    }

    fn export_confirmed(&mut self, run_ids: Vec<String>) {
        let approved = self.state.approved_paths.clone();
        match inspector::export_runs_to_corr(&mut self.state, &run_ids, &approved) {
            Ok(n) => {
                self.state.status_message =
                    format!("Exported {} run(s), {} file(s).", run_ids.len(), n);
            }
            Err(e) => {
                self.state.status_message = format!("Export failed: {}", e);
            }
        }
    }

    // -----------------------------------------------------------------------
    // PNG export dialog (save location)
    // -----------------------------------------------------------------------
    fn export_plot_png_dialog(&mut self) {
        if std::env::var_os("ROCKMAG_HEADLESS_AUDIT").is_some() {
            return; // headless audit: no native window over anyone's desktop
        }
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Save plot as PNG")
            .add_filter("PNG", &["png"])
            .save_file()
        {
            let dark = match self.state.settings.theme {
                ThemeMode::Dark => true,
                ThemeMode::Light => false,
                ThemeMode::System => false, // best guess without ctx
            };
            let _ = plot::export_plot_png(
                &mut self.state,
                &self.plot,
                &path,
                dark,
            );
        }
    }

    // -----------------------------------------------------------------------
    // Rescan root folder
    // -----------------------------------------------------------------------
    fn rescan_root(&mut self) {
        if let Some(ref root) = self.state.root.clone() {
            self.state.start_scan(root.clone());
            self.tree.inner.cached_tree = None;
        }
    }

    // -----------------------------------------------------------------------
    // Cycle component mode (In ↔ Out toggle via W key)
    // -----------------------------------------------------------------------
    fn cycle_comp_mode(&mut self, _shift: bool) {
        let next = match self.state.settings.comp_mode {
            CompMode::In => CompMode::Out,
            CompMode::Out => CompMode::In,
            CompMode::Both => CompMode::In,
        };
        self.state.update_settings(|s| s.comp_mode = next);
    }

    // -----------------------------------------------------------------------
    // Navigate prev / next run in the visible list
    // -----------------------------------------------------------------------
    fn nav_run(&mut self, delta: isize) {
        let ids = &self.state.visible_ids;
        if ids.is_empty() {
            return;
        }
        let cur_pos = if let Some(ref sel) = self.state.selected_ids.first() {
            ids.iter().position(|id| id == *sel).unwrap_or(0) as isize
        } else {
            0
        };
        let new_pos = (cur_pos + delta).clamp(0, ids.len() as isize - 1) as usize;
        if let Some(id) = ids.get(new_pos).cloned() {
            self.state.select_one(&id);
        }
    }

    // -----------------------------------------------------------------------
    // Escape key handler
    // -----------------------------------------------------------------------
    fn handle_escape(&mut self) {
        // Close any open modal first.
        if self.modals.tidy_open {
            self.modals.tidy_open = false;
            return;
        }
        if let Some(ref _prompt) = self.modals.overwrite_confirm {
            self.modals.overwrite_confirm = None;
            return;
        }
        if let Some(ref _prompt) = self.modals.mark_editor {
            self.modals.mark_editor = None;
            return;
        }
        if self.state.pending_link.is_some() {
            self.state.pending_link = None;
            return;
        }
        self.plot.reset_zoom();
        self.state.marked_temp = None;
    }

    // -----------------------------------------------------------------------
    // Tree action dispatch
    // -----------------------------------------------------------------------
    fn dispatch_tree_action(&mut self, action: TreeAction) {
        match action {
            TreeAction::None => {}
            TreeAction::Rescan => self.rescan_root(),
            TreeAction::ExportRun(run_id) => {
                self.export_confirmed(vec![run_id]);
            }
            TreeAction::OpenRoot(path) => {
                self.state.start_scan(path.clone());
                self.state.update_settings(|s| s.last_root = Some(path));
            }
            TreeAction::ExportFolder(folder) => {
                let ids: Vec<String> = self
                    .state
                    .runs
                    .values()
                    .filter(|r| !r.is_dry_run && PathBuf::from(&r.dir).starts_with(&folder))
                    .map(|r| r.id.clone())
                    .collect();
                if !ids.is_empty() {
                    self.export_confirmed(ids);
                }
            }
            TreeAction::OpenPath(path) => {
                if path.is_dir() || is_curve_ext(&path) {
                    let open = if path.is_file() {
                        path.parent().map(|d| d.to_path_buf())
                            .unwrap_or_else(|| PathBuf::from("."))
                    } else {
                        path
                    };
                    self.state.start_scan(open.clone());
                    self.state.update_settings(|s| s.last_root = Some(open));
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Inspector action dispatch
    // -----------------------------------------------------------------------
    fn dispatch_inspector_action(&mut self, action: InspectorAction) {
        match action {
            InspectorAction::None => {}
            InspectorAction::SelectRun(id) => {
                self.state.select_one(&id);
            }
            InspectorAction::JumpToRange(lo, hi) => {
                self.state.jump_to_range = Some([lo, hi]);
                self.plot.x_range = Some([lo, hi]);
                self.plot.y_range = None;
            }
            InspectorAction::JumpToTemp(t) => {
                self.state.jump_to_temp = Some(t);
                self.state.marked_temp = Some(t);
                self.state.flash_temp = Some((t, std::time::Instant::now()));
                self.plot.x_range = Some([t - 40.0, t + 40.0]);
                self.plot.y_range = None;
            }
            InspectorAction::StartLink(stem) => {
                let rid = self.state.selected_ids.first().cloned().unwrap_or_default();
                self.state.pending_link = Some(crate::state::PendingLink {
                    run_id: rid,
                    item_text: stem.clone(),
                });
                self.state.status_message = format!("Click a curve point to link '{}' · Esc cancels", stem);
            }
            InspectorAction::OpenFolder(path) => {
                if let Some(parent) = path.parent() {
                    open_in_file_manager(parent);
                }
            }
            InspectorAction::ExportRuns { run_ids, confirmed } => {
                if confirmed {
                    self.export_confirmed(run_ids);
                } else {
                    // Prompt for overwrite confirmation.
                    let paths: Vec<PathBuf> = run_ids.iter().filter_map(|id| {
                        self.state.runs.get(id.as_str()).map(|r| {
                            PathBuf::from(&r.dir)
                        })
                    }).collect();
                    self.modals.overwrite_confirm = Some(OverwritePrompt {
                        title: "Overwrite existing files?".into(),
                        body: format!("{} file(s) already exist.", paths.len()),
                        paths,
                        run_ids,
                    });
                }
            }
            InspectorAction::ConfirmOverwrite { run_ids, .. } => {
                self.export_confirmed(run_ids);
            }
        }
    }

    // -----------------------------------------------------------------------
    // Modal action dispatch
    // -----------------------------------------------------------------------
    fn dispatch_modal_action(&mut self, action: ModalAction) {
        match action {
            ModalAction::None => {}
            ModalAction::RescanTree => self.rescan_root(),
            ModalAction::ConfirmedExport { run_ids } => {
                self.export_confirmed(run_ids);
            }
            ModalAction::NotesUpdated => {
                self.state.flush_notes();
            }
        }
    }

    // -----------------------------------------------------------------------
    // Run count (updated externally or in ui_tab)
    // -----------------------------------------------------------------------
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

#[allow(dead_code)]
fn path_stem(p: &std::path::Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Opens `path` in the system file manager: `xdg-open` on Linux and macOS, `explorer` on Windows (where
/// `xdg-open` does not exist and the old call silently did nothing).
fn open_in_file_manager(path: &std::path::Path) {
    // headless audit runs must not throw file-manager windows over the user's desktop
    if std::env::var_os("ROCKMAG_HEADLESS_AUDIT").is_some() {
        return;
    }
    #[cfg(target_os = "windows")]
    let prog = "explorer";
    #[cfg(not(target_os = "windows"))]
    let prog = "xdg-open";
    let _ = std::process::Command::new(prog).arg(path).spawn();
}

fn is_curve_ext(p: &std::path::Path) -> bool {
    matches!(
        p.extension().and_then(|e| e.to_str()),
        Some("cur") | Some("clw") | Some("CUR") | Some("CLW")
    )
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests {
    use super::*;

    /// Verify that `new_embedded` produces sane defaults when called without
    /// an initial path.
    #[test]
    fn new_embedded_defaults() {
        let ctx = egui::Context::default();
        let app = TxApp::new_embedded_with_settings(&ctx, None, Settings::default());

        // No root should be set (no folder opened).
        assert!(app.state.root.is_none());
        // Default theme is System.
        assert_eq!(
            app.state.settings.theme,
            ThemeMode::System
        );
        // No selected runs.
        assert!(app.state.selected_ids.is_empty());
        // Tree should not have search focused initially.
        assert!(!app.tree.inner.search_focus);
    }

    /// Verify that `apply_tab_style` correctly resolves the dark/light flag
    /// from each `ThemeMode` variant without panicking.
    #[test]
    fn theme_resolution() {
        let ctx = egui::Context::default();
        let mut app = TxApp::new_embedded_with_settings(&ctx, None, Settings::default());

        // Force System mode (should fall through to context default).
        app.state.update_settings(|s| s.theme = ThemeMode::System);
        app.apply_tab_style(&ctx);

        // Force Light.
        app.state.update_settings(|s| s.theme = ThemeMode::Light);
        app.apply_tab_style(&ctx);

        // Force Dark.
        app.state.update_settings(|s| s.theme = ThemeMode::Dark);
        app.apply_tab_style(&ctx);

        // All three should complete without panic – that is the assertion.
    }

    #[test]
    fn ui_tab_recovers_from_panic_and_resets_transient_state() {
        let ctx = egui::Context::default();
        let mut app = TxApp::new_embedded_with_settings(&ctx, None, Settings::default());
        app.plot.drag_start = Some(egui::pos2(10.0, 20.0));
        app.plot.drag_mode = Some(crate::plot::DragMode::Pan);
        app.state.pending_link = Some(crate::state::PendingLink {
            run_id: "r1".into(),
            item_text: "magnetite".into(),
        });

        let input = egui::RawInput::default();
        let mut out = ctx.run_ui(input, |ui| {
            app.run_ui_guarded(ui, |_, _| panic!("synthetic malformed curve panic"));
        });
        out.textures_delta.clear();

        assert!(app.plot.drag_start.is_none());
        assert!(app.plot.drag_mode.is_none());
        assert!(app.state.pending_link.is_none());
        assert!(app.state.status_message.contains("synthetic malformed curve panic"));
        assert!(app.modals.toast.as_ref().is_some_and(|t| t.text.contains("synthetic malformed curve panic")));
    }
}
