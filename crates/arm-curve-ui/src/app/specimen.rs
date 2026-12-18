use super::ArmCurveApp;
use egui::{Context, Ui};

pub(super) struct Setup {
    manual: bool,
    kind: String,
    correct: bool,
    reference: f64,
    measured: f64,
    dimensions: bool,
    width: f64,
    height: f64,
}

fn volume(kind: &str, width: f64, height: f64) -> f64 {
    if kind == "Cylinder" {
        std::f64::consts::PI * width.powi(2) * height / 4000.0
    } else {
        width.powi(3) / 1000.0
    }
}

fn entry(ui: &mut Ui, label: &str, x: &mut f64) {
    ui.label(label);
    ui.add(
        egui::DragValue::new(x)
            .speed(0.05)
            .range(0.0..=1e6)
            .max_decimals(6),
    );
}

impl ArmCurveApp {
    pub fn edit_specimen(&mut self) {
        self.setup = Some(Setup {
            manual: true,
            kind: self.prefs.specimen_kind.clone(),
            correct: self.vol_corr_enabled,
            reference: self.vol_assumed,
            measured: self.vol_actual,
            dimensions: !self.vol_corr_enabled && self.prefs.specimen_kind != "Other",
            width: 0.0,
            height: 0.0,
        });
    }

    pub(super) fn commit_volume(&mut self, ctx: &Context) {
        self.save_prefs(ctx);
        self.recompute_analyses(true);
        self.projects.sync_volume(&self.prefs);
    }

    pub fn specimen_setup(&mut self, ui: &mut Ui, empty: bool) {
        let prompt = empty
            && self.dataset.is_none()
            && self.projects.path().is_none()
            && !self.projects.editing()
            && !self.ask_later
            && self.prefs.specimen_kind.is_empty();
        if !prompt && !self.setup.as_ref().is_some_and(|s| s.manual) {
            self.setup = None;
            return;
        }
        if self.setup.is_none() {
            self.edit_specimen();
            self.setup.as_mut().unwrap().manual = false;
        }
        let s = self.setup.as_mut().unwrap();
        let mut save = false;
        let mut cancel = false;
        egui::Panel::top("arm_specimen_setup").show(ui, |ui| {
            ui.add_space(5.);
            ui.horizontal_wrapped(|ui| {
                let pal = super::ui_palette(ui);
                ui.heading(
                    egui::RichText::new("What kind of specimens are you working with?")
                        .color(pal.accent),
                );
                for kind in ["Cube", "Cylinder", "Other"] {
                    if ui
                        .add(egui::Button::new(kind).selected(s.kind == kind))
                        .clicked()
                        && s.kind != kind
                    {
                        s.kind = kind.into();
                        s.dimensions = kind != "Other";
                        if !self.vol_corr_enabled {
                            s.measured = 0.;
                        }
                        s.width = 0.;
                        s.height = 0.;
                    }
                }
                cancel = ui
                    .button(if s.manual { "Cancel" } else { "Ask later" })
                    .clicked();
            });
            if !s.kind.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut s.correct, "Correct magnetisation for specimen volume");
                    ui.label("Leave off if the instrument already used the actual volume.");
                });
                let mut actual = s.measured;
                if s.correct {
                    ui.horizontal_wrapped(|ui| {
                        entry(ui, "Instrument volume (cm³)", &mut s.reference);
                        if s.kind != "Other" {
                            ui.checkbox(&mut s.dimensions, "Calculate from dimensions");
                        }
                        if s.dimensions {
                            let cylinder = s.kind == "Cylinder";
                            entry(
                                ui,
                                if cylinder {
                                    "Diameter (mm)"
                                } else {
                                    "Side (mm)"
                                },
                                &mut s.width,
                            );
                            if cylinder {
                                entry(ui, "Height (mm)", &mut s.height);
                            }
                            actual = volume(&s.kind, s.width, s.height);
                            ui.strong(format!("{actual:.4} cm³"));
                        } else {
                            entry(ui, "Actual volume (cm³)", &mut s.measured);
                            actual = s.measured;
                        }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    let valid = !s.correct
                        || [s.reference, actual]
                            .iter()
                            .all(|v| v.is_finite() && *v > 0.);
                    save = ui
                        .add_enabled(
                            valid,
                            egui::Button::new(
                                egui::RichText::new("Save choice").color(egui::Color32::WHITE),
                            )
                            .fill(super::ui_palette(ui).btn_primary),
                        )
                        .clicked();
                    if save && s.correct {
                        s.measured = actual;
                    }
                    ui.label(if valid {
                        "Applies to all ARM curves. Orientation still comes from your data."
                    } else {
                        "Enter positive dimensions or a measured volume."
                    });
                });
            }
            ui.add_space(5.);
        });
        if save {
            self.prefs.specimen_kind = s.kind.clone();
            self.vol_corr_enabled = s.correct;
            if s.correct {
                self.vol_actual = s.measured;
                self.vol_assumed = s.reference;
            }
            self.setup = None;
            self.commit_volume(ui.ctx());
        } else if cancel {
            self.setup = None;
            self.ask_later = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arm_curve_core::{
        linearity::{extract_xy, YMetric},
        parser::RemanenceStep,
    };

    #[test]
    fn prompt_requires_empty_arm_and_no_saved_choice() {
        let ctx = Context::default();
        let mut app = ArmCurveApp::empty(Default::default(), true, Default::default());
        let render = |app: &mut ArmCurveApp, empty| {
            let mut out = ctx.run_ui(Default::default(), |ui| app.specimen_setup(ui, empty));
            out.textures_delta.clear();
            app.setup.is_some()
        };
        assert!(!render(&mut app, false));
        assert!(render(&mut app, true));
        app.ask_later = true;
        assert!(!render(&mut app, true));
        app.ask_later = false;
        app.prefs.specimen_kind = "Cylinder".into();
        assert!(!render(&mut app, true));
        app.edit_specimen();
        assert!(render(&mut app, false));
    }

    #[test]
    fn cylinder_scales_absolute_but_preserves_normalized_curves() {
        assert_eq!(volume("Cube", 15., 0.), 3.375);
        let v = volume("Cylinder", 25., 22.);
        assert!((v - 10.79922475).abs() < 1e-7);
        let steps = [1., 2.].map(|modulus| RemanenceStep {
            modulus,
            x_field: modulus,
            ..Default::default()
        });
        let y = |metric, scale| extract_xy(&steps, metric, false, scale).1;
        assert_eq!(
            y(YMetric::NormalizedM, 1.),
            y(YMetric::NormalizedM, 10. / v)
        );
        assert_eq!(y(YMetric::RawModulus, 10. / v), vec![10. / v, 20. / v]);
    }
}
