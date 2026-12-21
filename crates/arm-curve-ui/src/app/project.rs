use super::*;
use arm_curve_core::project::{valid_prefix, Phase, Project};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Workspace {
    current: Option<Project>,
    setup: Option<Wizard>,
    message: String,
    filter: String,
    active: (String, String),
    expanded: Option<Phase>,
    inspector: Option<Phase>,
    metric: Option<YMetric>,
    show_error_bars: bool,
    show_nrm: bool,
    sidebar_open: bool,
    // Keep field edits, fits and zoom independent across specimens and phases.
    views: BTreeMap<(String, String, Phase), ArmCurveApp>,
}

impl Default for Workspace {
    fn default() -> Self {
        Self {
            current: None,
            setup: None,
            message: String::new(),
            filter: String::new(),
            active: (String::new(), String::new()),
            expanded: None,
            inspector: None,
            metric: None,
            show_error_bars: false,
            show_nrm: false,
            sidebar_open: true,
            views: BTreeMap::new(),
        }
    }
}

#[derive(Default)]
struct Wizard {
    draft: Project,
    page: usize,
    error: String,
}

impl Wizard {
    fn advance(&mut self) -> Result<(), String> {
        let p = &mut self.draft;
        match self.page {
            0 => {
                p.prefix = p.prefix.trim().to_uppercase();
                if !valid_prefix(&p.prefix) {
                    return Err("Try a prefix like ER26PB or a full ID like ER26PB002.".into());
                }
            }
            1 => {
                if !p.root.is_dir() {
                    return Err("Choose the folder that contains your tests.".into());
                }
                let candidates = [
                    p.path(),
                    p.root.join(format!("{}_ARM_dependancy.json", p.prefix)),
                    p.root.join(format!("{}_dependancy.json", p.prefix)),
                    p.root.join(format!("{}_DEPENDANCY.JSON", p.prefix)),
                ];
                if let Some(f) = candidates.iter().find(|f| f.is_file()) {
                    *p = Project::open(f)?;
                    p.discover_nrm();
                    self.page = 5;
                    return Ok(());
                }
            }
            2 => {
                if p.layout.is_empty() {
                    return Err("Pick the closest option. You can check the results next.".into());
                }
                p.scan()?;
            }
            3 => {
                p.resolve(false);
                if p.links.iter().any(|l| l.phase == Phase::Unknown) {
                    return Err("Choose a stage or Skip for each uncertain run.".into());
                }
                if p.groups().is_empty() {
                    return Err("Include at least one run.".into());
                }
                if !p.groups().values().any(|v| v.len() > 1) {
                    p.discover_nrm();
                    self.page = 5;
                    return Ok(());
                }
            }
            4 => {
                if !p.ready() {
                    return Err("Choose one file for each duplicate below.".into());
                }
            }
            5 => {}
            _ => return p.save(),
        }
        self.page += 1;
        if self.page == 5 {
            p.discover_nrm();
        }
        Ok(())
    }

    fn show(&mut self, ctx: &Context, last: &Path) -> Option<bool> {
        let mut finished = None;
        egui::Modal::new(egui::Id::unique("acquisition_setup")).show(ctx, |ui| {
            finished = self.contents(ui, last);
        });
        finished
    }

    fn contents(&mut self, ui: &mut Ui, last: &Path) -> Option<bool> {
        let ctx = ui.ctx().clone();
        let mut finished = None;
        ui.set_width(660.0_f32.min(ctx.content_rect().width() * 0.86));
        let p = &mut self.draft;
        let pal = ui_palette(ui);
        ui.spacing_mut().item_spacing.y = 6.;
        ui.colored_label(
            pal.accent,
            RichText::new(format!(
                "ARM acquisition testing   /   {} of 7",
                self.page + 1
            ))
            .strong(),
        );
        ui.add(
            egui::ProgressBar::new((self.page + 1) as f32 / 7.)
                .fill(pal.accent)
                .desired_height(4.),
        );
        ui.add_space(6.);
        match self.page {
            0 => {
                ui.heading("Which project are you working on?");
                ui.label("Enter the shared prefix to include every specimen, or use one full ID.");
                ui.add(TextEdit::singleline(&mut p.prefix).hint_text("ER26PB or ER26PB002"));
            }
            1 => {
                ui.heading("Where are your ARM tests?");
                ui.label("Pick the main folder with all your acquisition and demagnetisation runs. We’ll check its subfolders too.");
                if ui.button("Choose data folder…").clicked()
                    && std::env::var_os("ROCKMAG_HEADLESS_AUDIT").is_none()
                {
                    if let Some(dir) = rfd::FileDialog::new().set_directory(last).pick_folder() {
                        p.root = dir;
                    }
                }
                ui.label(p.root.display().to_string());
                ui.label("The project JSON lives here. Your measurements stay where they are.");
            }
            2 => {
                ui.heading("How did you save the three stages?");
                for (key, label) in [
                    (
                        "separate",
                        "I saved a separate .jr6 file for each stage on the same subspecimens.",
                    ),
                    (
                        "combined",
                        "I recorded all three stages for the same subspecimens in one .jr6 file.",
                    ),
                    ("mixed", "I used a mix, or I’m not sure."),
                ] {
                    ui.radio_value(&mut p.layout, key.into(), label);
                }
                ui.label("We’ll check the treatment tags in every file either way.");
            }
            3 => review(ui, p),
            4 => duplicates(ui, p),
            5 => nrm_page(ui, p, &mut self.error),
            _ => {
                ui.heading("Do these links look right?");
                ui.horizontal_wrapped(|ui| {
                    if ui.button("No, change NRM links").clicked() {
                        self.page = 5;
                        self.error.clear();
                    }
                    if ui.button("Change ARM stages").clicked() {
                        self.page = 3;
                        self.error.clear();
                    }
                });
                ui.label(p.path().display().to_string());
                ui.label("A dash means that stage is missing. You can rescan when the next run is ready.");
                ScrollArea::both()
                    .max_height(ctx.content_rect().height() * 0.39)
                    .show(ui, |ui| {
                        for warning in &p.warnings {
                            ui.colored_label(ui_palette(ui).warn, warning);
                        }
                        for (id, name) in specimens(p) {
                            ui.colored_label(
                                pal.accent,
                                RichText::new(format!("{id}   /   {name}")).strong(),
                            );
                            if let Some(r) = p
                                .nrm
                                .runs
                                .iter()
                                .find(|r| r.selected && r.id == id && r.specimen == name)
                            {
                                if r.points.is_empty() {
                                    ui.colored_label(
                                        pal.bad,
                                        format!("NRM unavailable    {}", r.file),
                                    );
                                } else {
                                    ui.colored_label(
                                        pal.good,
                                        format!("✓ NRM    {}   ·   {}", r.file, r.source_name),
                                    );
                                }
                            } else {
                                ui.label("NRM    Not linked");
                            }
                            for phase in Phase::ALL {
                                let file = p
                                    .links
                                    .iter()
                                    .find(|l| {
                                        l.selected
                                            && l.specimen == name
                                            && l.id == id
                                            && l.phase == phase
                                    })
                                    .map(|l| {
                                        format!(
                                            "{}   ·   steps {}–{}",
                                            l.path.display(),
                                            l.start + 1,
                                            l.end
                                        )
                                    })
                                    .unwrap_or_else(|| "—".into());
                                if file == "—" {
                                    ui.colored_label(
                                        pal.warn,
                                        format!("— {} missing", phase.label()),
                                    );
                                } else {
                                    ui.colored_label(
                                        pal.good,
                                        format!("✓ {}    {file}", phase.label()),
                                    );
                                }
                            }
                            ui.separator();
                        }
                    });
            }
        }
        if !self.error.is_empty() {
            ui.colored_label(pal.bad, &self.error);
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("Cancel").clicked() {
                finished = Some(false)
            }
            if self.page > 0 && ui.button("Back").clicked() {
                self.error.clear();
                self.page -= 1;
                if self.page == 4 && !self.draft.groups().values().any(|v| v.len() > 1) {
                    self.page = 3
                }
                if self.page == 1 {
                    let mut fresh = Project::default();
                    fresh.prefix = self.draft.prefix.clone();
                    fresh.root = self.draft.root.clone();
                    self.draft = fresh;
                }
            }
            let save = self.page == 6;
            let action = if save {
                "Yes, save & compare"
            } else if self.page == 5 {
                "Review links"
            } else if self.page == 2 {
                "Find measurements"
            } else {
                "Next"
            };
            if ui
                .add(
                    egui::Button::new(RichText::new(action).color(Color32::WHITE).strong())
                        .fill(pal.btn_primary),
                )
                .clicked()
            {
                self.error.clear();
                match self.advance() {
                    Ok(()) if save => finished = Some(true),
                    Err(e) => self.error = e,
                    _ => {}
                }
            }
        });
        finished
    }
}

fn nrm_page(ui: &mut Ui, p: &mut Project, error: &mut String) {
    let pal = ui_palette(ui);
    ui.heading("Are these the right NRM runs?");
    ui.label(
        "Choose a run for each subspecimen. To replace just one, browse for a file and select its run.",
    );
    ui.horizontal_wrapped(|ui| {
        if ui.button("Choose NRM folder…").clicked()
            && std::env::var_os("ROCKMAG_HEADLESS_AUDIT").is_none()
        {
            if let Some(dir) = rfd::FileDialog::new().set_directory(&p.root).pick_folder() {
                p.set_nrm_folder(&dir);
                p.discover_nrm();
            }
        }
        if ui.button("No, clear all NRM links").clicked() {
            for r in &mut p.nrm.runs {
                r.selected = false
            }
        }
    });
    if let Some(dir) = p.nrm_folder() {
        ui.label(dir.display().to_string());
    }
    ui.label("Only a measured 200 mT step adds a reference line. Check flagged runs before linking them.");
    let count = p.nrm.runs.iter().filter(|r| r.selected).count();
    ui.strong(format!("{count} NRM runs selected"));
    ScrollArea::vertical()
        .max_height(ui.ctx().content_rect().height() * 0.35)
        .show(ui, |ui| {
            for (id, name) in specimens(p) {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(pal.accent, RichText::new(format!("{id} / {name}")).strong());
                    if ui.button("Browse .jr6…").clicked()
                        && std::env::var_os("ROCKMAG_HEADLESS_AUDIT").is_none()
                    {
                        if let Some(path) = rfd::FileDialog::new()
                            .set_directory(p.nrm_folder().unwrap_or_else(|| p.root.clone()))
                            .add_filter("JR6", &["jr6", "JR6"])
                            .pick_file()
                        {
                            *error = p
                                .offer_nrm_file(&id, &name, &path)
                                .err()
                                .unwrap_or_default();
                        }
                    }
                    if let Some(r) = p
                        .nrm
                        .runs
                        .iter()
                        .find(|r| r.id == id && r.specimen == name && r.selected)
                    {
                        if r.points.is_empty() {
                            ui.colored_label(pal.bad, "File unavailable");
                        } else {
                            ui.colored_label(pal.good, "✓ Linked");
                        }
                    } else {
                        ui.colored_label(pal.warn, "Unlinked");
                    }
                });
                let runs: Vec<_> = p
                    .nrm
                    .runs
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.id == id && r.specimen == name)
                    .map(|(i, _)| i)
                    .collect();
                if runs.is_empty() {
                    continue;
                }
                let none = !runs.iter().any(|&i| p.nrm.runs[i].selected);
                if ui.radio(none, "None of these — leave unlinked").clicked() {
                    for &i in &runs {
                        p.nrm.runs[i].selected = false;
                    }
                }
                for &i in &runs {
                    let r = &p.nrm.runs[i];
                    let detail = if r.residual().is_some() {
                        "200 mT measured"
                    } else {
                        "No unique 200 mT step"
                    };
                    let flag = if r.flagged() {
                        "Check filename  ·  "
                    } else {
                        ""
                    };
                    let manual = if r.manual {
                        "Manual match – check ID  ·  "
                    } else {
                        ""
                    };
                    let color = if r.flagged() || r.manual || r.points.is_empty() {
                        pal.warn
                    } else if r.selected {
                        pal.good
                    } else {
                        pal.text
                    };
                    let label = RichText::new(format!(
                        "{manual}{flag}{}  ·  {}  ·  {detail}",
                        r.file, r.source_name
                    ))
                    .color(color);
                    if ui.radio(r.selected, label).clicked() {
                        for &j in &runs {
                            p.nrm.runs[j].selected = i == j
                        }
                    }
                }
            }
            for note in &p.nrm.notes {
                ui.label(note);
            }
        });
}

fn review(ui: &mut Ui, p: &mut Project) {
    ui.heading("Which stage does each run belong to?");
    let nested = p.data.keys().any(|f| f.components().count() > 1);
    let combined = p.links.iter().any(|l| l.start > 0);
    ui.label(format!(
        "Found {} .jr6 files {}. {}",
        p.data.len(),
        if nested {
            "across subfolders"
        } else {
            "in one folder"
        },
        if combined {
            "Some files contain several runs."
        } else {
            "Each subspecimen has one run per file."
        }
    ));
    if (combined && p.layout == "separate") || (!combined && p.layout == "combined") {
        ui.colored_label(
            ui_palette(ui).warn,
            "The tags suggest a different layout. Check the stage boundaries below.",
        );
    }
    ui.label("Repeated ARM tags suggest DC bias steps. Rising ARM tags suggest AC acquisition. AD or AF tags indicate demagnetisation. Click a run to check or split its steps.");
    ui.label("DC runs with a fixed tag use the M3Ore 8- or 11-step preset when the count matches. Other unknown fields use step numbers.");
    let mut split = None;
    ScrollArea::vertical()
        .max_height(ui.ctx().content_rect().height() * 0.44)
        .show(ui, |ui| {
            for warning in &p.warnings {
                ui.colored_label(ui_palette(ui).warn, warning);
            }
            let mut prev = PathBuf::new();
            let mut previous_specimen = String::new();
            for (i, l) in p.links.iter_mut().enumerate() {
                if prev != l.path {
                    ui.separator();
                    ui.colored_label(
                        ui_palette(ui).accent,
                        RichText::new(l.path.display().to_string()).strong(),
                    );
                    prev = l.path.clone();
                    previous_specimen.clear();
                }
                if i > 0
                    && !previous_specimen.is_empty()
                    && previous_specimen == l.specimen
                    && ui.small_button("Join with previous run").clicked()
                {
                    split = Some((i, 0))
                }
                previous_specimen = l.specimen.clone();
                ui.push_id(i, |ui| {
                    ui.horizontal(|ui| {
                        let pal = ui_palette(ui);
                        match l.phase {
                            Phase::Unknown => ui.colored_label(pal.warn, "?"),
                            Phase::Skip => ui.label("—"),
                            _ => ui.colored_label(pal.good, "✓"),
                        };
                        egui::ComboBox::from_id_salt("stage")
                            .width(162.)
                            .selected_text(l.phase.label())
                            .show_ui(ui, |ui| {
                                for phase in [Phase::Dc, Phase::Ac, Phase::Demag, Phase::Skip] {
                                    ui.selectable_value(&mut l.phase, phase, phase.label());
                                }
                            });
                        ui.collapsing(
                            format!(
                                "{}   ·   {}–{}   ·   {} → {}",
                                l.specimen,
                                l.start + 1,
                                l.end,
                                l.tags[0],
                                l.tags.last().unwrap()
                            ),
                            |ui| {
                                for (k, tag) in l.tags.iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        ui.label(format!("{}   {tag}", l.start + k + 1));
                                        if k > 0 && ui.small_button("Split here").clicked() {
                                            split = Some((i, k))
                                        }
                                    });
                                }
                            },
                        );
                    });
                });
            }
        });
    if let Some((i, k)) = split {
        if k == 0 {
            let right = p.links.remove(i);
            let left = &mut p.links[i - 1];
            left.end = right.end;
            left.tags.extend(right.tags);
            left.phase = Phase::Unknown;
            return;
        }
        let l = &mut p.links[i];
        let mut right = l.clone();
        right.tags = l.tags.split_off(k);
        l.end = l.start + k;
        right.start = l.end;
        right.phase = Phase::Unknown;
        right.selected = false;
        p.links.insert(i + 1, right);
    }
}

fn duplicates(ui: &mut Ui, p: &mut Project) {
    ui.heading("Which version should we use?");
    ui.label("Pick a bit of the filename you trust, type your own, or choose each run below.");
    ui.horizontal_wrapped(|ui| {
        let mut changed = false;
        for s in ["_use", "_corrected", "_final", "_fixed"] {
            if ui.selectable_label(p.preference == s, s).clicked() {
                p.preference = s.into();
                changed = true
            }
        }
        changed |= ui
            .add(
                TextEdit::singleline(&mut p.preference)
                    .desired_width(140.)
                    .hint_text("Custom text"),
            )
            .changed();
        if changed {
            p.resolve(true)
        }
    });
    ScrollArea::vertical()
        .max_height(ui.ctx().content_rect().height() * 0.43)
        .show(ui, |ui| {
            for ((id, s, phase), idx) in p.groups() {
                if idx.len() < 2 {
                    continue;
                }
                ui.separator();
                let pal = ui_palette(ui);
                let (color, status) = if idx.iter().filter(|&&i| p.links[i].selected).count() == 1 {
                    (pal.good, "✓")
                } else {
                    (pal.warn, "Choose a file")
                };
                ui.colored_label(
                    color,
                    RichText::new(format!("{status}   {id}   /   {s}   ·   {}", phase.label()))
                        .strong(),
                );
                for &i in &idx {
                    let l = &p.links[i];
                    if ui
                        .radio(
                            l.selected,
                            format!("{}   ·   {}–{}", l.path.display(), l.start + 1, l.end),
                        )
                        .clicked()
                    {
                        for &j in &idx {
                            p.links[j].selected = i == j
                        }
                    }
                }
            }
        });
}

fn specimens(p: &Project) -> BTreeSet<(String, String)> {
    p.links
        .iter()
        .filter(|l| l.selected)
        .map(|l| (l.id.clone(), l.specimen.clone()))
        .collect()
}

impl Workspace {
    pub(super) fn sync_volume(&mut self, prefs: &Prefs) {
        for view in self.views.values_mut() {
            view.vol_actual = prefs.vol_actual;
            view.vol_assumed = prefs.vol_assumed;
            view.vol_corr_enabled = prefs.vol_corr_enabled;
            view.recompute_analyses(true);
        }
    }

    pub(super) fn editing(&self) -> bool {
        self.setup.is_some()
    }
    pub(super) fn path(&self) -> Option<PathBuf> {
        self.current.as_ref().map(Project::path)
    }
    pub(super) fn sig(&self) -> (Option<PathBuf>, usize) {
        (
            self.path(),
            self.current
                .as_ref()
                .map_or(0, |p| p.links.len() + p.nrm.runs.len()),
        )
    }
    pub(super) fn linked_files(&self) -> Vec<(String, &'static str, PathBuf)> {
        let mut out = Vec::new();
        let Some(p) = &self.current else { return out };
        for link in &p.links {
            let tag = match link.phase {
                Phase::Dc => "DC aq",
                Phase::Ac => "AC aq",
                Phase::Demag => "AC demag",
                Phase::Unknown => "ARM",
                Phase::Skip => continue,
            };
            let abs = if link.path.is_absolute() {
                link.path.clone()
            } else {
                p.root.join(&link.path)
            };
            if abs.is_file() {
                out.push((link.id.to_ascii_uppercase(), tag, abs));
            }
        }
        if let Some(nrm_dir) = p.nrm_folder() {
            for run in &p.nrm.runs {
                let abs = nrm_dir.join(&run.file);
                if abs.is_file() {
                    out.push((run.id.to_ascii_uppercase(), "NRM", abs));
                }
            }
        }
        out
    }
    pub(super) fn nrm_scan_dir(&self) -> Option<(String, PathBuf)> {
        let p = self.current.as_ref()?;
        let parent = p.root.parent().unwrap_or(&p.root);
        let dir = p.nrm_folder().filter(|d| d.is_dir()).or_else(|| {
            [
                p.root.join("NRM"),
                p.root.join("core_samples_NRM"),
                parent.join("core_samples_NRM"),
                parent.join("NRM"),
            ]
            .into_iter()
            .find(|d| d.is_dir())
        })?;
        Some((p.prefix.to_ascii_uppercase(), dir))
    }
    pub(super) fn open(&mut self, path: &Path) {
        match Project::open(path) {
            Ok(p) => self.activate(p),
            Err(e) => self.message = e,
        }
    }
    pub(super) fn step(&mut self, delta: isize) -> bool {
        let Some(p) = &self.current else { return false };
        let rows: Vec<_> = specimens(p)
            .into_iter()
            .filter(|(id, s)| {
                format!("{id} {s}")
                    .to_lowercase()
                    .contains(&self.filter.to_lowercase())
            })
            .collect();
        let pos = rows.iter().position(|r| r == &self.active);
        if let Some(row) = rows.get(
            pos.map_or(0, |i| i.saturating_add_signed(delta))
                .min(rows.len().saturating_sub(1)),
        ) {
            self.active = row.clone()
        }
        true
    }
    fn activate(&mut self, p: Project) {
        self.message.clear();
        self.show_nrm = false;
        self.filter.clear();
        self.views.clear();
        self.expanded = None;
        self.inspector = None;
        if !specimens(&p).contains(&self.active) {
            self.active = specimens(&p).into_iter().next().unwrap_or_default()
        }
        self.current = Some(p);
    }
    /// Compact `Project ▾` dropdown replacing the sprawling top button bar.
    pub(super) fn project_menu(&mut self, ui: &mut Ui, last: &Path) {
        let cfg = egui::containers::menu::MenuConfig::new()
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        egui::containers::menu::MenuButton::new("Project")
            .config(cfg)
            .ui(ui, |ui| {
                if ui.button("New acquisition project…").clicked() {
                    self.setup = Some(Wizard::default());
                    ui.close();
                }
                if ui.button("Open project…").clicked()
                    && std::env::var_os("ROCKMAG_HEADLESS_AUDIT").is_none()
                {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_directory(last)
                        .add_filter("Acquisition project", &["json", "JSON"])
                        .pick_file()
                    {
                        self.open(&path);
                    }
                    ui.close();
                }
                if let Some(p) = self.current.clone() {
                    ui.separator();
                    if ui.button("Link NRM…").clicked() {
                        let mut draft = p.clone();
                        draft.discover_nrm();
                        self.setup = Some(Wizard {
                            draft,
                            page: 5,
                            error: String::new(),
                        });
                        ui.close();
                    }
                    if ui.button("Manage / rescan…").clicked() {
                        let mut draft = p.clone();
                        match draft.scan() {
                            Ok(()) => {
                                self.setup = Some(Wizard {
                                    draft,
                                    page: 3,
                                    error: String::new(),
                                })
                            }
                            Err(e) => self.message = e,
                        }
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Single file view").clicked() {
                        self.current = None;
                        self.views.clear();
                        ui.close();
                    }
                }
            });
    }

    pub(super) fn show_setup(&mut self, ctx: &Context, last: &Path) {
        if let Some(w) = &mut self.setup {
            if let Some(save) = w.show(ctx, last) {
                let draft = self.setup.take().unwrap().draft;
                if save {
                    self.activate(draft)
                }
            }
        }
    }

    pub(super) fn ui(&mut self, ui: &mut Ui, last: &Path, prefs: &Prefs) -> bool {
        let ctx = ui.ctx().clone();
        self.show_setup(&ctx, last);
        let Some(p) = self.current.clone() else { return false };
        let all_rows: Vec<_> = specimens(&p).into_iter().collect();
        let mut rows = all_rows.clone();
        if self.setup.is_none()
            && !ctx.egui_wants_keyboard_input()
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.inspector = None;
        }
        let metric = self.metric.get_or_insert(YMetric::NormalizedM);
        let nrm = p.nrm.runs.iter().find(|r| {
            r.selected
                && r.id == self.active.0
                && r.specimen == self.active.1
                && !r.points.is_empty()
        });
        let comparable = matches!(*metric, YMetric::NormalizedM | YMetric::RawModulus);
        let active_linked_count = p
            .links
            .iter()
            .filter(|l| l.selected && l.id == self.active.0 && l.specimen == self.active.1)
            .count();

        // ---- Top toolbar (AMS / TX / Anisotropy blueprint) ----
        let filter_low = self.filter.to_lowercase();
        rows.retain(|(id, s)| format!("{id} {s}").to_lowercase().contains(&filter_low));
        egui::Panel::top("arm_acq_toolbar")
            .show_separator_line(true)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let pos = rows.iter().position(|r| r == &self.active);
                    if ui.button("◀ Prev").on_hover_text("Previous specimen (Q)").clicked()
                        || (self.setup.is_none()
                            && !ctx.egui_wants_keyboard_input()
                            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Q)))
                    {
                        if let Some(row) = rows.get(pos.unwrap_or(1).saturating_sub(1)) {
                            self.active = row.clone()
                        }
                    }
                    if ui.button("Next ▶").on_hover_text("Next specimen (E)").clicked()
                        || (self.setup.is_none()
                            && !ctx.egui_wants_keyboard_input()
                            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::E)))
                    {
                        if let Some(row) = rows.get(pos.map_or(0, |v| v + 1)) {
                            self.active = row.clone()
                        }
                    }
                    ui.strong(format!("{} / {}", self.active.0, self.active.1));
                    ui.separator();
                    ui.selectable_value(&mut self.expanded, None, "All three")
                        .on_hover_text("Show DC acquisition, AC acquisition, and AF demag side by side");
                    for phase in Phase::ALL {
                        ui.selectable_value(&mut self.expanded, Some(phase), phase.label());
                    }
                    ui.separator();
                    egui::ComboBox::from_id_salt("project_metric")
                        .selected_text(metric.label())
                        .show_ui(ui, |ui| {
                            for candidate in YMetric::ALL {
                                ui.selectable_value(metric, candidate, candidate.label());
                            }
                        });
                    ui.checkbox(&mut self.show_error_bars, "Error bars")
                        .on_hover_text("Show precision error bars from companion .txt files");
                    if self.expanded.is_none_or(|ph| ph == Phase::Demag) {
                        ui.separator();
                        let nrm_tip = match (nrm, comparable) {
                            (None, _) => "No NRM linked for this subspecimen".to_string(),
                            (Some(_), false) => "Choose normalised or raw |M| to compare NRM".to_string(),
                            (Some(run), true) => format!("Overlay NRM curve from {}", run.file),
                        };
                        ui.add_enabled(
                            nrm.is_some() && comparable,
                            egui::Checkbox::new(&mut self.show_nrm, "NRM"),
                        )
                        .on_hover_text(nrm_tip);
                        if let Some(run) = nrm.filter(|_| comparable) {
                            let lbl = if *metric == YMetric::NormalizedM {
                                "NRM/ARM"
                            } else {
                                "NRM |M|"
                            };
                            crate::app::pill_badge(
                                ui,
                                lbl,
                                crate::plot::NRM_COLOR.gamma_multiply(0.22),
                                crate::plot::NRM_COLOR,
                            );
                            let _ = run;
                        }
                    }
                    if *metric != YMetric::NormalizedM && prefs.vol_corr_enabled {
                        ui.small(format!(
                            "Vol {}→{} cm³",
                            prefs.vol_assumed, prefs.vol_actual
                        ));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        crate::app::info_tip(
                            ui,
                            "Use Q / E (or Prev / Next) to step between specimens.\nHover any plot and press Ctrl+Shift+Space to pop it out fullscreen; Esc closes the inspector.\nNRM overlays require normalised or raw |M| and a linked NRM run in mT units.",
                        );
                        if !p.warnings.is_empty() {
                            let cfg = egui::containers::menu::MenuConfig::new()
                                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
                            egui::containers::menu::MenuButton::new(
                                RichText::new(format!("Warnings (n={})", p.warnings.len()))
                                    .color(ui_palette(ui).warn),
                            )
                            .config(cfg)
                            .ui(ui, |ui| {
                                ui.set_max_width(420.0);
                                ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                                    for w in &p.warnings {
                                        ui.label(w);
                                    }
                                });
                            });
                        }
                    });
                });
            });

        // ---- Bottom status bar (AMS / TX blueprint) ----
        let metric_val = *metric;
        egui::Panel::bottom("curve_project_status_bar").show(ui, |ui| {
            let pal = ui_palette(ui);
            let dark = ui.visuals().dark_mode;
            let (stg_bg, stg_fg) = match active_linked_count {
                3 => if dark {
                    (Color32::from_rgb(0x19, 0x3d, 0x28), Color32::from_rgb(0x86, 0xef, 0xac))
                } else {
                    (Color32::from_rgb(0xdc, 0xfc, 0xe7), Color32::from_rgb(0x16, 0x65, 0x34))
                },
                1..=2 => if dark {
                    (Color32::from_rgb(0x47, 0x30, 0x16), Color32::from_rgb(0xfd, 0xba, 0x74))
                } else {
                    (Color32::from_rgb(0xff, 0xed, 0xd5), Color32::from_rgb(0x9a, 0x34, 0x12))
                },
                _ => if dark {
                    (Color32::from_rgb(0x28, 0x2d, 0x36), Color32::from_rgb(0xc8, 0xcd, 0xd6))
                } else {
                    (Color32::from_rgb(0xe5, 0xe7, 0xeb), Color32::from_rgb(0x37, 0x41, 0x51))
                },
            };
            let alt_txt = Phase::ALL
                .iter()
                .find_map(|ph| {
                    self.views
                        .get(&(self.active.0.clone(), self.active.1.clone(), *ph))
                        .and_then(|v| v.plot_state.last_alt_readout.clone())
                })
                .unwrap_or_else(|| "Alt Cursor: hold Alt over plot".to_string());
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), 24.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.strong(&p.prefix)
                        .on_hover_text(p.path().display().to_string());
                    ui.separator();
                    ui.label(format!("{} / {}", self.active.0, self.active.1));
                    crate::app::pill_badge(
                        ui,
                        &format!("Stages {active_linked_count}/3"),
                        stg_bg,
                        stg_fg,
                    );
                    if let Some(run) = nrm {
                        ui.colored_label(crate::plot::NRM_COLOR, "NRM linked")
                            .on_hover_text(&run.file);
                    }
                    if !self.message.is_empty() {
                        ui.separator();
                        ui.colored_label(pal.bad, &self.message);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.colored_label(pal.accent, RichText::new(alt_txt).strong().small());
                        ui.separator();
                        ui.colored_label(
                            pal.muted,
                            RichText::new(format!("Specimens (n={})", all_rows.len())).small(),
                        );
                    });
                },
            );
        });

        // ---- Collapsible left specimen sidebar ----
        if !self.sidebar_open {
            crate::app::collapsed_strip(
                ui,
                "acquisition_specimens_strip",
                "Show specimens list",
                "S\np\ne\nc\ns",
                &mut self.sidebar_open,
            );
        } else {
            egui::Panel::left("acquisition_specimens")
                .resizable(true)
                .default_size(205.0)
                .min_size(165.0)
                .max_size(340.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        self.project_menu(ui, last);
                        ui.add(
                            egui::Label::new(RichText::new(&p.prefix).strong().small()).truncate(),
                        )
                        .on_hover_text(p.path().display().to_string());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("«").on_hover_text("Hide specimens list").clicked() {
                                self.sidebar_open = false;
                            }
                        });
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.strong(format!("Specimens (n={})", rows.len()));
                        crate::app::info_tip(
                            ui,
                            "All linked specimens in this acquisition project. Badges show linked stage count (DC / AC / Demag out of 3).\nClick a specimen to view its curves; use Q / E to step.",
                        );
                    });
                    ui.horizontal(|ui| {
                        let clear_w = if self.filter.is_empty() { 0.0 } else { 22.0 };
                        let w = (ui.available_width() - clear_w).max(40.0);
                        ui.add(
                            TextEdit::singleline(&mut self.filter)
                                .hint_text("Filter by ID or name")
                                .desired_width(w),
                        );
                        if !self.filter.is_empty()
                            && ui.small_button("×").on_hover_text("Clear filter").clicked()
                        {
                            self.filter.clear();
                        }
                    });
                    ui.separator();
                    let dark = ui.visuals().dark_mode;
                    ScrollArea::vertical().show(ui, |ui| {
                        let mut last_id = "";
                        for row in &rows {
                            if row.0 != last_id {
                                ui.add_space(3.0);
                                ui.strong(&row.0);
                                last_id = &row.0;
                            }
                            let count = p
                                .links
                                .iter()
                                .filter(|l| l.selected && l.id == row.0 && l.specimen == row.1)
                                .count();
                            let active = *row == self.active;
                            let w = ui.available_width().max(40.0);
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(w, 22.0), egui::Sense::click());
                            let bg = if active {
                                ui.visuals().selection.bg_fill
                            } else if resp.hovered() {
                                ui.visuals().widgets.hovered.weak_bg_fill
                            } else {
                                Color32::TRANSPARENT
                            };
                            if bg != Color32::TRANSPARENT {
                                ui.painter().rect_filled(rect, 3.0, bg);
                            }
                            if active {
                                let bar = egui::Rect::from_min_max(
                                    rect.min,
                                    egui::pos2(rect.min.x + 3.0, rect.max.y),
                                );
                                ui.painter().rect_filled(bar, 1.5, ui.visuals().selection.stroke.color);
                            }
                            let (pbg, pfg) = match count {
                                3 => if dark {
                                    (Color32::from_rgb(0x19, 0x3d, 0x28), Color32::from_rgb(0x86, 0xef, 0xac))
                                } else {
                                    (Color32::from_rgb(0xdc, 0xfc, 0xe7), Color32::from_rgb(0x16, 0x65, 0x34))
                                },
                                1..=2 => if dark {
                                    (Color32::from_rgb(0x47, 0x30, 0x16), Color32::from_rgb(0xfd, 0xba, 0x74))
                                } else {
                                    (Color32::from_rgb(0xff, 0xed, 0xd5), Color32::from_rgb(0x9a, 0x34, 0x12))
                                },
                                _ => if dark {
                                    (Color32::from_rgb(0x28, 0x2d, 0x36), Color32::from_rgb(0xc8, 0xcd, 0xd6))
                                } else {
                                    (Color32::from_rgb(0xe5, 0xe7, 0xeb), Color32::from_rgb(0x37, 0x41, 0x51))
                                },
                            };
                            let inner = rect.shrink2(Vec2::new(6.0, 1.0));
                            let mut child = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(inner)
                                    .layout(Layout::left_to_right(Align::Center)),
                            );
                            let mut lbl = RichText::new(&row.1).size(11.5);
                            if active {
                                lbl = lbl.strong().color(ui.visuals().strong_text_color());
                            }
                            let name_w = (child.available_width() - 36.0).max(20.0);
                            child.add_sized(
                                [name_w, 18.0],
                                egui::Label::new(lbl).truncate().selectable(false),
                            );
                            child.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                crate::app::pill_badge(ui, &format!("{count}/3"), pbg, pfg);
                            });
                            if resp
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(format!("{} / {} — {count}/3 stages linked", row.0, row.1))
                                .clicked()
                            {
                                self.active = row.clone()
                            }
                        }
                    });
                });
        }

        // ---- Central plot cards ----
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.inner_margin(6.0).fill(ui.visuals().panel_fill))
            .show(ui, |ui| {
                let vis = ui.visuals().clone();
                let phases = self
                    .expanded
                    .map_or_else(|| Phase::ALL.to_vec(), |ph| vec![ph]);
                ui.columns(phases.len(), |cols| {
                    for (&phase, col) in phases.iter().zip(cols) {
                        col.push_id(phase.label(), |ui| {
                            egui::Frame::new()
                                .fill(vis.extreme_bg_color)
                                .stroke(Stroke::new(1.0, vis.widgets.noninteractive.bg_stroke.color))
                                .corner_radius(egui::CornerRadius::same(8))
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    let Some(link) = p.links.iter().find(|l| {
                                        l.selected
                                            && l.phase == phase
                                            && l.id == self.active.0
                                            && l.specimen == self.active.1
                                    }) else {
                                        ui.strong(phase.label());
                                        ui.separator();
                                        ui.weak("No run linked");
                                        return;
                                    };
                                    let key = (link.id.clone(), link.specimen.clone(), phase);
                                    if !self.views.contains_key(&key) {
                                        let Some((steps, unit, note)) = p.curve(link) else {
                                            ui.strong(phase.label());
                                            ui.separator();
                                            ui.colored_label(
                                                ui_palette(ui).bad,
                                                "Source changed or missing. Rescan to check the link.",
                                            );
                                            return;
                                        };
                                        let mut app =
                                            ArmCurveApp::empty(prefs.clone(), true, p.root.clone());
                                        let name = link.specimen.clone();
                                        app.dataset = Some(Dataset {
                                            source_path: p.root.join(&link.path),
                                            companion_txt: p.data[&link.path].companion_txt.clone(),
                                            specimen_order: vec![name.clone()],
                                            specimens: HashMap::from([(name.clone(), steps)]),
                                            x_source_note: note.into(),
                                            suggested_x_unit: unit.into(),
                                        });
                                        app.specimen_colors
                                            .insert(name.clone(), SPECIMEN_COLORS[phase as usize]);
                                        app.checked_specimens.insert(name.clone());
                                        app.active_specimen = Some(name);
                                        app.analysis_mode = match phase {
                                            Phase::Dc => AnalysisMode::DcLinearity,
                                            Phase::Ac => AnalysisMode::AcSaturation,
                                            _ => AnalysisMode::AfDemag,
                                        };
                                        app.plot_state.x_unit = XUnit::from_str_unit(unit);
                                        app.plot_state.show_sub_panel = false;
                                        app.sync_x_textbox_and_drafts();
                                        app.recompute_analyses(true);
                                        self.views.insert(key.clone(), app);
                                    }
                                    let app = self.views.get_mut(&key).unwrap();
                                    if app.plot_state.y_metric != metric_val
                                        || app.plot_state.show_err_bars != self.show_error_bars
                                    {
                                        app.plot_state.y_metric = metric_val;
                                        app.plot_state.show_err_bars = self.show_error_bars;
                                        app.recompute_analyses(true);
                                    }
                                    let x_note = app.dataset.as_ref().unwrap().x_source_note.clone();
                                    let fname = link
                                        .path
                                        .file_name()
                                        .unwrap_or_default()
                                        .to_string_lossy()
                                        .to_string();
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        ui.strong(phase.label());
                                        if !x_note.is_empty() {
                                            crate::app::info_tip(ui, &x_note);
                                        }
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if ui.small_button("Reset").on_hover_text("Reset zoom").clicked() {
                                                app.plot_state.bounds = None
                                            }
                                            if ui.small_button("Step data & fit").clicked() {
                                                self.inspector = Some(phase)
                                            }
                                        });
                                    });
                                    ui.add(
                                        egui::Label::new(RichText::new(fname).small().weak().monospace())
                                            .truncate(),
                                    )
                                    .on_hover_text(p.root.join(&link.path).display().to_string());
                                    ui.separator();
                                    app.plot_state.title = format!(
                                        "{} / {}  ·  {}",
                                        link.id,
                                        link.specimen,
                                        phase.label()
                                    );
                                    if phase == Phase::Demag {
                                        let mut overlay = crate::plot::NrmOverlay::default();
                                        if let Some(run) = nrm.filter(|_| {
                                            comparable && app.plot_state.x_unit == XUnit::MilliTesla
                                        }) {
                                            let volume = app.volume_scale();
                                            let peak = app.dataset.as_ref().unwrap().specimens
                                                [&link.specimen]
                                                .iter()
                                                .map(|s| s.modulus * volume)
                                                .fold(0., f64::max);
                                            let norm =
                                                (metric_val == YMetric::NormalizedM).then_some(peak);
                                            if let Some((residual, points)) = run.scaled(volume, norm) {
                                                overlay.residual = residual;
                                                if self.show_nrm {
                                                    overlay.points = points
                                                }
                                            }
                                        }
                                        if app.plot_state.nrm != overlay {
                                            app.plot_state.nrm = overlay;
                                            app.plot_state.bounds = None;
                                        }
                                    }
                                    let plotted = app.build_plotted_specimens();
                                    if phase == Phase::Demag {
                                        if let Some(run) = nrm.filter(|_| comparable) {
                                            let label = match app.plot_state.nrm.residual {
                                                Some(y) if metric_val == YMetric::NormalizedM => {
                                                    format!("NRM at 200 mT   {:.2}% of ARM max", 100. * y)
                                                }
                                                Some(y) => format!("NRM at 200 mT   {y:.4e} A/m"),
                                                None => "No 200 mT reference available".to_string(),
                                            };
                                            ui.colored_label(crate::plot::NRM_COLOR, label)
                                                .on_hover_text(&run.file);
                                        }
                                    }
                                    let result = render_plot(ui, &plotted, &mut app.plot_state);
                                    app.plot_state.last_alt_readout = Some(result.alt_status_text);
                                    if let Some((_, idx)) = result.selected_point {
                                        app.selected_step_idx = Some(idx);
                                        self.inspector = Some(phase)
                                    }
                                });
                        });
                    }
                });
            });
        if let Some(phase) = self.inspector {
            if let Some(app) = self
                .views
                .get_mut(&(self.active.0.clone(), self.active.1.clone(), phase))
                .filter(|_| self.expanded.is_none_or(|ph| ph == phase))
            {
                app.inspector_open = true;
                app.inspector(
                    &ctx,
                    &format!(
                        "Step data & fit   ·   {}   /   {}   ·   {}",
                        self.active.0,
                        self.active.1,
                        phase.label()
                    ),
                );
                if !app.inspector_open {
                    self.inspector = None
                }
            } else {
                self.inspector = None
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn reject_from_review_and_leave_only_one_subspecimen_unlinked() {
        let mut wizard = Wizard::default();
        wizard.page = 6;
        let p = &mut wizard.draft;
        p.prefix = "AB12CD".into();
        for specimen in ["A11", "A23"] {
            p.links.push(arm_curve_core::project::Link {
                id: "AB12CD001".into(),
                specimen: specimen.into(),
                path: "test.jr6".into(),
                start: 0,
                end: 1,
                phase: Phase::Demag,
                selected: true,
                tags: vec!["AD0".into()],
            });
            p.nrm.runs.push(arm_curve_core::nrm::Run {
                manual: false,
                id: "AB12CD001".into(),
                specimen: specimen.into(),
                source_name: specimen.into(),
                file: "AB12CD001_NRM.jr6".into(),
                selected: true,
                points: vec![(200., 0.1)],
            });
        }
        let ctx = Context::default();
        let click = |wizard: &mut Wizard, label: &str| {
            let mut pos = None;
            for frame in 0..5 {
                let mut input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(1280., 850.),
                    )),
                    ..Default::default()
                };
                if frame >= 3 {
                    let pos = pos.expect(label);
                    input.events.push(egui::Event::PointerMoved(pos));
                    input.events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: frame == 3,
                        modifiers: Modifiers::NONE,
                    });
                }
                let mut out = ctx.run_ui(input, |ui| {
                    assert_eq!(wizard.show(ui.ctx(), Path::new(".")), None);
                });
                out.textures_delta.clear();
                for shape in out.shapes {
                    if let egui::Shape::Text(t) = shape.shape {
                        if t.galley.job.text == label {
                            pos = Some(t.pos + t.galley.size() * 0.5);
                            break;
                        }
                    }
                }
            }
        };
        click(&mut wizard, "No, change NRM links");
        assert_eq!(wizard.page, 5);
        click(&mut wizard, "None of these — leave unlinked");
        assert!(!wizard.draft.nrm.runs[0].selected);
        assert!(wizard.draft.nrm.runs[1].selected);
        click(&mut wizard, "No, clear all NRM links");
        assert!(wizard.draft.nrm.runs.iter().all(|r| !r.selected));
        click(&mut wizard, "Review links");
        assert_eq!(wizard.page, 6);
        assert!(wizard.draft.links.iter().all(|l| l.selected));
    }

    #[test]
    fn compare_three_curves_and_inspect_without_switching_files() {
        let root = std::env::temp_dir().join(format!("rockmag_compare_{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let _ = fs::remove_file(root.join("AB12CD_ARM_rockmag_dependancy.json"));
        let mut data = String::new();
        for tag in [
            "ARM180", "ARM180", "ARM180", "ARM0", "ARM10", "ARM20", "AD0", "AD10", "AD20",
        ] {
            data += &format!("C23       {tag:<8}  0.01  0.00  0.30  -2\n");
        }
        for id in ["AB12CD001", "AB12CD002"] {
            fs::write(root.join(format!("{id}.jr6")), &data).unwrap();
        }
        let mut w = Wizard::default();
        w.draft.prefix = "ab12cd".into();
        w.advance().unwrap();
        w.draft.root = root.clone();
        w.advance().unwrap();
        w.draft.layout = "combined".into();
        w.advance().unwrap();
        w.advance().unwrap();
        assert_eq!(w.page, 5);
        w.advance().unwrap();
        w.advance().unwrap();
        let mut app = ArmCurveApp::empty(Prefs::default(), true, root.clone());
        // Keep this render test independent of the user's preferences.
        app.prefs.last_file = Some(w.draft.path());
        app.projects
            .activate(Project::open(&w.draft.path()).unwrap());
        let ctx = Context::default();
        for selected in [None, Some(Phase::Dc), Some(Phase::Demag)] {
            app.projects.inspector = selected;
            for _ in 0..2 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            Vec2::new(1400., 850.),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        app.ui_subtab(ui);
                    },
                );
                output.textures_delta.clear();
            }
            assert_eq!(app.projects.views.len(), 3);
            assert_eq!(app.projects.inspector, selected);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn project_mode_renders_collapsible_sidebar_toolbar_and_statusbar() {
        let root = std::env::temp_dir().join(format!("rockmag_ui_align_{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let mut data = String::new();
        for tag in ["ARM180", "ARM0", "ARM10", "AD0", "AD10"] {
            data += &format!("C23       {tag:<8}  0.01  0.00  0.30  -2\n");
        }
        fs::write(root.join("AB12CD001.jr6"), &data).unwrap();
        let mut w = Wizard::default();
        w.draft.prefix = "AB12CD".into();
        w.advance().unwrap();
        w.draft.root = root.clone();
        w.advance().unwrap();
        w.draft.layout = "combined".into();
        w.advance().unwrap();
        w.advance().unwrap();
        w.advance().unwrap();
        w.advance().unwrap();

        let mut app = ArmCurveApp::empty(Prefs::default(), true, root.clone());
        app.projects.activate(Project::open(&w.draft.path()).unwrap());
        let ctx = Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1400.0, 850.0));

        for dark in [true, false] {
            if dark {
                apply_dark_style(&ctx);
            } else {
                apply_light_style(&ctx);
            }
            app.projects.sidebar_open = true;
            let mut texts = Vec::new();
            for _ in 0..2 {
                let mut output = ctx.run_ui(
                    egui::RawInput { screen_rect: Some(screen), ..Default::default() },
                    |ui| { app.ui_subtab(ui); },
                );
                output.textures_delta.clear();
                texts = output.shapes.iter().filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
                    _ => None,
                }).collect();
            }
            assert!(texts.iter().any(|t| t == "Project"), "sidebar must render Project menu");
            assert!(texts.iter().any(|t| t.starts_with("Specimens (n=")), "sidebar must render count header");
            assert!(texts.iter().any(|t| t.starts_with("Stages ")), "bottom status bar must render stages pill");

            app.projects.sidebar_open = false;
            let mut out_c = ctx.run_ui(
                egui::RawInput { screen_rect: Some(screen), ..Default::default() },
                |ui| { app.ui_subtab(ui); },
            );
            out_c.textures_delta.clear();
            let texts_c: Vec<String> = out_c.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
                _ => None,
            }).collect();
            assert!(texts_c.iter().any(|t| t.contains('»')), "collapsed specimens strip must show expand button");
        }
        // Single-file mode exposes toolbar curve views and Project menu.
        app.projects.current = None;
        let mut out_sf = ctx.run_ui(
            egui::RawInput { screen_rect: Some(screen), ..Default::default() },
            |ui| { app.ui_subtab(ui); },
        );
        out_sf.textures_delta.clear();
        let texts_sf: Vec<String> = out_sf.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
            _ => None,
        }).collect();
        for label in ["Project", "DC acquisition", "AC acquisition", "Demag curve"] {
            assert!(texts_sf.iter().any(|t| t == label), "single-file toolbar missing {label}");
        }
    }
}
