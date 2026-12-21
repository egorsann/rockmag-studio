use super::*;
use ams_ui::plots as chart;

const TYPES: [&str; 3] = ["AARM", "AIRM", "AMS"];
const PLANES: [&str; 3] = ["K2–K3", "K1–K3", "K1–K2"];
const DEFAULT_AXES: [[usize; 2]; 3] = [[0, 2], [2, 3], [1, 5]];

#[derive(Default)]
pub(super) struct DisplayOptions {
    pub hidden: [[bool; 3]; 3],
    pub planes: [[bool; 3]; 3],
    pub sel_only: [bool; 3],
    log: [[bool; 2]; 3],
    polar: [bool; 3],
    zoom: [chart::ZoomView; 3],
}

impl DisplayOptions {
    pub fn is_any_zoomed(&self) -> bool {
        self.zoom.iter().any(|z| z.is_zoomed())
    }
    pub fn reset_all_zooms(&mut self) {
        self.zoom.iter_mut().for_each(|z| z.reset());
    }
    pub fn reset_pane(&mut self, panel: usize) {
        self.log[panel] = [false; 2];
        self.polar[panel] = false;
        self.sel_only[panel] = false;
        self.zoom[panel].reset();
    }
    #[cfg(test)]
    pub fn set_polar_for_test(&mut self, panel: usize, on: bool) {
        self.polar[panel] = on;
    }
    #[cfg(test)]
    pub fn zoom_for_test(&mut self, panel: usize) {
        self.zoom[panel].zoom_about(0.5, 0.5, 2.0);
    }
    pub fn controls(&mut self, ui: &mut Ui) {
        for k in 0..3 {
            let on = self.hidden.iter().all(|row| !row[k]);
            let label = if on {
                RichText::new(format!("K{}", k + 1)).color(K_COL[k]).strong()
            } else {
                RichText::new(format!("K{}", k + 1)).weak()
            };
            if ui
                .selectable_label(on, label)
                .on_hover_text(
                    "Toggle this axis for all three types. Use Axes & planes for individual types.",
                )
                .clicked()
            {
                for row in &mut self.hidden {
                    row[k] = on;
                }
            }
        }
        let cfg = egui::containers::menu::MenuConfig::new()
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        egui::containers::menu::MenuButton::new("Axes & planes")
            .config(cfg)
            .ui(ui, |ui| {
                self.layers_grid(ui);
            });
    }
    pub fn layers_grid(&mut self, ui: &mut Ui) {
        egui::Grid::new("aniso_layers")
            .spacing([12., 6.])
            .show(ui, |ui| {
                ui.strong("Type");
                for k in 0..3 {
                    ui.colored_label(K_COL[k], format!("K{}", k + 1));
                }
                for name in PLANES {
                    ui.strong(name);
                }
                ui.end_row();
                for (kind, name) in TYPES.iter().enumerate() {
                    ui.label(*name);
                    for k in 0..3 {
                        let mut shown = !self.hidden[kind][k];
                        if ui
                            .checkbox(&mut shown, "")
                            .on_hover_text(format!("{name} K{}", k + 1))
                            .changed()
                        {
                            self.hidden[kind][k] = !shown;
                        }
                    }
                    for (k, plane) in PLANES.iter().enumerate() {
                        ui.checkbox(&mut self.planes[kind][k], "")
                            .on_hover_text(format!(
                                "Mean {name} {plane} plane per specimen (normal to mean K{})",
                                k + 1
                            ));
                    }
                    ui.end_row();
                }
            });
        ui.horizontal(|ui| {
            if ui.button("Reset axes and planes").clicked() {
                self.hidden = [[false; 3]; 3];
                self.planes = [[false; 3]; 3];
            }
            info_icon(
                ui,
                "Tick axes to show or hide per type, or principal planes to draw each specimen's Jelinek mean principal plane (K2–K3, K1–K3, K1–K2) per type. Press Esc or click outside this popup to close it.",
            );
        });
    }
    pub fn shows_parameter(&self, kind: usize, index: usize) -> bool {
        let k = match index {
            8..=10 => index - 8,
            11..=13 => index - 11,
            14..=19 => (index - 14) / 2,
            _ => return true,
        };
        !self.hidden[kind][k]
    }
}

/// AMS-style card frame for the stereonet (slot 0) and the three scatter/polar panes (slots 1..=3).
pub(super) fn pane_frame(
    a: &mut Aniso,
    ui: &mut Ui,
    rect: Rect,
    slot: usize,
    title: &str,
    pal: &Pal,
    extra_header: Option<(&str, &mut bool)>,
) -> Rect {
    let visuals = ui.visuals().clone();
    let th = theme_of(pal);
    ui.painter().rect(
        rect,
        8.0,
        if th.dark { th.canvas() } else { visuals.extreme_bg_color },
        Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color),
        egui::StrokeKind::Inside,
    );
    let header = Rect::from_min_size(
        rect.min + Vec2::new(6.0, 4.0),
        Vec2::new((rect.width() - 12.0).max(40.0), 24.0),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(header)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let arrow = if a.pane_settings[slot] { "\u{25be}" } else { "\u{25b8}" };
    let arrow_resp = child.small_button(arrow).on_hover_text("Plot options");
    a.pane_arrow_rect[slot] = arrow_resp.rect;
    if arrow_resp.clicked() {
        let open = !a.pane_settings[slot];
        a.pane_settings = [false; 4];
        a.pane_settings[slot] = open;
    }
    let hover_txt = &a.pane_hover[slot];
    let label_txt = if hover_txt.is_empty() {
        RichText::new(title).weak()
    } else {
        RichText::new(hover_txt)
    };
    let reserved = if slot == 0 { 52.0 } else { 154.0 };
    child.add_sized(
        [(header.width() - reserved - 28.0).max(40.0), 18.0],
        egui::Label::new(label_txt).truncate(),
    );
    child.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let tip = if slot == 0 {
            "Left-click selects a cube; Ctrl+click toggles; Shift+click selects a range.\nDrag a rectangle to select markers (Ctrl=K1, Alt=K2, Shift=K3; hold 1=AARM, 2=AIRM, 3=AMS).\nAlt+hover labels nearest marker.\nCtrl+scroll zooms about pointer; plain scroll or middle-drag pans.\nEsc closes popovers, then clears selection, then resets zoom.\nCtrl+Shift+Space maximizes or restores this pane."
        } else {
            "Left-click selects a cube; Ctrl+click toggles; Shift+click selects a range.\nDrag a rectangle to select cubes inside it (hold Ctrl or Shift to add; hold 1=AARM, 2=AIRM, 3=AMS to filter by type).\nAlt+hover labels the nearest point.\nCtrl+scroll zooms about the pointer; scroll or middle-drag pans; Esc clears selection then resets zoom."
        };
        info_icon(ui, tip);
        if a.project.enabled {
            let is_max = a.maximized_pane == Some(slot);
            let icon = if is_max { "\u{2921}" } else { "\u{2922}" };
            let tip = if is_max {
                "Restore 4-pane grid  Ctrl+Shift+Space"
            } else {
                "Maximize pane  Ctrl+Shift+Space"
            };
            if ui.small_button(icon).on_hover_text(tip).clicked() {
                a.maximized_pane = if is_max { None } else { Some(slot) };
            }
        }
        if let Some((chk_label, val)) = extra_header {
            ui.checkbox(val, chk_label)
                .on_hover_text("Show only the selected subspecimens");
        }
    });
    if a.pane_settings[slot] {
        pane_options(a, ui.ctx(), header, slot);
    }
    Rect::from_min_max(
        egui::pos2(rect.min.x + 4.0, header.max.y + 2.0),
        egui::pos2(rect.max.x - 4.0, rect.max.y - 4.0),
    )
}

fn pane_options(a: &mut Aniso, ctx: &egui::Context, header: Rect, slot: usize) {
    let screen = ctx.content_rect();
    let w = if slot == 0 { 360.0 } else { 320.0f32.min(screen.width() - 16.0) };
    let arrow = a.pane_arrow_rect[slot];
    let x = (arrow.min.x - 8.0)
        .min(screen.max.x - w - 8.0)
        .max(screen.min.x + 8.0);
    let below_y = header.max.y + 6.0;
    let h_est = 250.0;
    let py = if below_y + h_est <= screen.max.y - 8.0 {
        below_y
    } else {
        (header.min.y - h_est - 6.0).max(screen.min.y + 8.0)
    };
    let mut close = false;
    let area = egui::Area::new(egui::Id::unique(("aniso-pane-options", slot)))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(x, py))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(w - 16.0);
                ui.horizontal(|ui| {
                    ui.label("Symbol size");
                    ui.add(
                        egui::DragValue::new(&mut a.marker_size)
                            .range(2.0..=12.0)
                            .speed(0.2)
                            .max_decimals(1),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Close").clicked() {
                            close = true;
                        }
                    });
                });
                ui.separator();
                if slot == 0 {
                    a.display.layers_grid(ui);
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut a.show_caption, "Caption");
                        ui.checkbox(&mut a.show_legend, "Legend");
                    });
                    if ui.button("Reset stereonet defaults").clicked() {
                        a.marker_size = 4.5;
                        a.show_caption = true;
                        a.show_legend = true;
                        a.display.hidden = [[false; 3]; 3];
                        a.display.planes = [[false; 3]; 3];
                    }
                } else {
                    let panel = slot - 1;
                    let axes_arr = a.plot_axes.get_or_insert(DEFAULT_AXES);
                    let old = axes_arr[panel];
                    ui.horizontal(|ui| {
                        ui.label("X axis");
                        egui::ComboBox::from_id_salt(("aniso_opt_x", panel))
                            .width(190.0)
                            .selected_text(ARM_PARAMETERS[axes_arr[panel][0]])
                            .show_ui(ui, |ui| {
                                for (i, name) in ARM_PARAMETERS.iter().enumerate() {
                                    ui.selectable_value(&mut axes_arr[panel][0], i, *name);
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        ui.label("Y axis");
                        egui::ComboBox::from_id_salt(("aniso_opt_y", panel))
                            .width(190.0)
                            .selected_text(ARM_PARAMETERS[axes_arr[panel][1]])
                            .show_ui(ui, |ui| {
                                for (i, name) in ARM_PARAMETERS.iter().enumerate() {
                                    ui.selectable_value(&mut axes_arr[panel][1], i, *name);
                                }
                            });
                    });
                    if old != axes_arr[panel] {
                        for axis in 0..2 {
                            if old[axis] != axes_arr[panel][axis] {
                                a.display.log[panel][axis] = false;
                            }
                        }
                        a.display.zoom[panel].reset();
                    }
                    ui.checkbox(&mut a.display.sel_only[panel], "Selection only");
                    if ui.button("Reset pane to default").clicked() {
                        axes_arr[panel] = DEFAULT_AXES[panel];
                        a.display.reset_pane(panel);
                    }
                }
            });
        });
    if close
        || (!egui::Popup::is_any_open(ctx)
            && ctx.input(|i| i.pointer.any_pressed())
            && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| {
                !area.response.rect.contains(p) && !arrow.contains(p)
            }))
    {
        a.pane_settings[slot] = false;
    }
}

// Draw just the lower semicircle, from one horizontal intersection to the other.
pub(super) fn plane(p: &egui::Painter, net: &plots::Net, pole: V3, color: Color32, strong: bool) {
    let n = unit(pole);
    let line = unit(cross(n, [0., 0., 1.]));
    let stroke = Stroke::new(
        if strong { 1.8 } else { 1. },
        color.gamma_multiply(if strong { 0.92 } else { 0.52 }),
    );
    if n[2].abs() > 1. - 1e-12 {
        p.circle_stroke(net.c, net.r, stroke);
        return;
    }
    let down = lower(cross(n, line));
    let points = (0..=120)
        .map(|i| {
            let (s, c) = (std::f64::consts::PI * i as f64 / 120.).sin_cos();
            net.pos(add(scale(line, c), scale(down, s))).0
        })
        .collect();
    p.add(egui::Shape::line(points, stroke));
}

fn can_log(index: usize) -> bool {
    !matches!(index, 3 | 14..=19)
}
fn coordinate(value: f64, log: bool) -> f64 {
    if log {
        value.log10()
    } else {
        value
    }
}
fn bounds(values: impl Iterator<Item = f64>, index: usize, log: bool) -> (f64, f64) {
    if index == 3 {
        return (-1., 1.);
    }
    let (lo, hi) = values
        .map(|v| coordinate(v, log))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(v), hi.max(v))
        });
    let pad = if hi > lo {
        (hi - lo) * 0.08
    } else if log {
        0.1
    } else if hi == 0. {
        0.5
    } else {
        hi.abs() * 0.05
    };
    (lo - pad, hi + pad)
}

pub(super) fn project_scatter(a: &mut Aniso, ui: &mut Ui, rect: Rect, panel: usize, pal: &Pal) {
    let mut axes = a.plot_axes.get_or_insert(DEFAULT_AXES)[panel];
    let title = format!("{} vs {}", ARM_PARAMETERS[axes[1]], ARM_PARAMETERS[axes[0]]);
    let mut sel_only = a.display.sel_only[panel];
    let body = pane_frame(
        a,
        ui,
        rect,
        panel + 1,
        &title,
        pal,
        Some(("Selection only", &mut sel_only)),
    );
    a.display.sel_only[panel] = sel_only;
    // Re-read in case the pane options popover changed the axes this frame.
    axes = a.plot_axes.get_or_insert(DEFAULT_AXES)[panel];

    let colors = if pal.dark {
        [
            Color32::from_rgb(255, 148, 97),
            Color32::from_rgb(85, 199, 245),
            Color32::from_rgb(199, 153, 255),
        ]
    } else {
        [
            Color32::from_rgb(196, 74, 27),
            Color32::from_rgb(0, 116, 170),
            Color32::from_rgb(130, 70, 180),
        ]
    };
    let th = theme_of(pal);
    let mut points = project_plot_points(a, axes);
    if sel_only {
        points.retain(|p| p.4);
    }
    let marker_size = a.marker_size;
    let options = &mut a.display;
    let log = &mut options.log[panel];
    let polar = &mut options.polar[panel];
    let old = axes;
    let mut controls_top = body.top();
    ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            for (axis, label) in ["X", "Y"].iter().enumerate() {
                egui::ComboBox::from_id_salt(("aniso_axis", panel, axis))
                    .width(38.)
                    .selected_text(*label)
                    .show_ui(ui, |ui| {
                        for (i, name) in ARM_PARAMETERS.iter().enumerate() {
                            ui.selectable_value(&mut axes[axis], i, *name);
                        }
                    })
                    .response
                    .on_hover_text(ARM_PARAMETERS[axes[axis]]);
                if old[axis] != axes[axis] {
                    log[axis] = false;
                    options.zoom[panel].reset();
                }
                if can_log(axes[axis]) {
                    ui.checkbox(&mut log[axis], format!("Log {label}"))
                        .on_hover_text("Base 10. Only positive values can be plotted.");
                }
            }
            if matches!(axes, [1 | 2, 3]) {
                ui.checkbox(polar, "Polar");
            } else {
                *polar = false;
            }
        });
        controls_top = ui.cursor().top();
    });
    if old != axes {
        a.plot_axes.as_mut().unwrap()[panel] = axes;
        ui.ctx().request_repaint();
        return;
    }
    let n = points.len();
    points.retain(|p| (!log[0] || p.2 > 0.) && (!log[1] || p.3 > 0.) && (!*polar || p.2 >= 1.));
    let outer = Rect::from_min_max(
        egui::pos2(body.left() + 4., controls_top + 18.),
        body.right_bottom() - Vec2::new(6., 2.),
    );
    if outer.width() < 150. || outer.height() < 85. {
        return;
    }
    let painter = ui.painter_at(body);
    let mut left = body.left() + 8.;
    for (kind, name) in TYPES.iter().enumerate() {
        if !points.iter().any(|p| p.5 == kind) {
            continue;
        }
        let pos = egui::pos2(left, outer.top() - 10.);
        painter.circle(pos, 3.8, colors[kind], Stroke::new(0.8, pal.fg));
        plots::text(
            &painter,
            pos + Vec2::new(9., 0.),
            Align2::LEFT_CENTER,
            *name,
            11.5,
            pal.fg,
        );
        left += 62.;
    }
    if n > points.len() {
        plots::text(
            &painter,
            outer.right_top() - Vec2::new(0., 10.),
            Align2::RIGHT_CENTER,
            format!("Outside scale (n={})", n - points.len()),
            11.,
            pal.weak,
        );
    }
    if points.is_empty() {
        plots::text(
            &painter,
            outer.center(),
            Align2::CENTER_CENTER,
            "No data for these axes and visible types",
            12.,
            pal.weak,
        );
        return;
    }
    points.sort_by_key(|p| p.4);
    let (resp, clip_rect, positions): (egui::Response, Rect, Vec<egui::Pos2>) = if *polar {
        let max = points.iter().map(|p| p.2).fold(1., f64::max);
        let (resp, _, pos) = chart::polar_axes(
            ui,
            outer,
            max,
            ARM_PARAMETERS[axes[0]],
            log[0],
            &th,
            "arm_polar",
            &mut options.zoom[panel],
        );
        (resp, outer, points.iter().map(|p| pos(p.3, p.2)).collect())
    } else {
        let x0 = bounds(points.iter().map(|p| p.2), axes[0], log[0]);
        let y0 = bounds(points.iter().map(|p| p.3), axes[1], log[1]);
        // Reserve a separate gutter for the rotated title and small decimal values.
        let mut axes_rect = outer;
        axes_rect.min.x += 18.;
        let plot0 = chart::plot_rect(axes_rect, log[1]);
        let resp = ui.interact(
            outer,
            ui.scope_id().with(("scatter", panel)),
            Sense::click_and_drag(),
        );
        chart::handle_zoom(ui, &resp, plot0, &mut options.zoom[panel]);
        let (x, y) = options.zoom[panel].apply(x0, y0);
        let frame = chart::draw_axes(
            ui,
            axes_rect,
            x,
            y,
            ARM_PARAMETERS[axes[0]],
            "",
            &th,
            log[0],
            log[1],
        );
        let font = egui::FontId::proportional(12.5);
        let label = painter.layout_no_wrap(ARM_PARAMETERS[axes[1]].to_owned(), font, pal.fg);
        let origin = egui::pos2(outer.left(), frame.plot.center().y + label.size().x / 2.);
        painter.add(
            egui::epaint::TextShape::new(origin, label, pal.fg)
                .with_angle(-std::f32::consts::FRAC_PI_2),
        );
        if axes[1] == 3 {
            let clip = ui.painter_at(frame.plot);
            clip.line_segment(
                [frame.to_screen(x.0, 0.), frame.to_screen(x.1, 0.)],
                Stroke::new(1.2, pal.weak),
            );
        }
        (
            resp,
            frame.plot,
            points
                .iter()
                .map(|p| frame.to_screen(coordinate(p.2, log[0]), coordinate(p.3, log[1])))
                .collect(),
        )
    };
    let (live, done) = if resp.dragged_by(egui::PointerButton::Middle) {
        (None, None)
    } else {
        chart::band(ui, &resp, "band")
    };
    let mods = ui.input(|i| i.modifiers);
    let type_keys = type_key_filter(ui);
    if options.zoom[panel].is_zoomed() {
        let z = 1.0 / (options.zoom[panel].x.1 - options.zoom[panel].x.0).min(options.zoom[panel].y.1 - options.zoom[panel].y.0);
        painter.text(
            egui::pos2(body.right() - 6., body.bottom() - 4.),
            Align2::RIGHT_BOTTOM,
            format!("zoom \u{d7}{z:.1}   Esc resets"),
            egui::FontId::proportional(11.0),
            pal.weak,
        );
    }
    let mut closest: Option<(&(String, String, f64, f64, bool, usize), egui::Pos2)> = None;
    let mut distance = 11.;
    let marks = ui.painter_at(clip_rect);
    let mut inside: Vec<(String, String)> = Vec::new();
    for (point, q) in points.iter().zip(positions) {
        let r = if point.4 { marker_size + 0.8 } else { (marker_size - 0.5).max(2.5) };
        if point.4 {
            marks.circle_stroke(
                q,
                r + 2.,
                Stroke::new(
                    2.,
                    if pal.dark {
                        SEL_YELLOW
                    } else {
                        Color32::from_rgb(235, 143, 0)
                    },
                ),
            );
        }
        marks.circle(
            q,
            r,
            colors[point.5],
            Stroke::new(0.9, Color32::from_gray(38)),
        );
        if let Some(b) = done {
            if type_keys.is_none_or(|tk| tk[point.5]) && b.contains(q) {
                let key = (point.0.clone(), point.1.clone());
                if !inside.contains(&key) {
                    inside.push(key);
                }
            }
        }
        if let Some(pointer) = resp.hover_pos() {
            let d = pointer.distance(q);
            if d <= distance {
                distance = d;
                closest = Some((point, q));
            }
        }
    }
    if let Some(l) = live {
        chart::paint_band(ui, clip_rect, l, &th);
    }
    if done.is_some() {
        let additive = mods.ctrl || mods.command || mods.shift;
        a.project.apply_band_cubes(inside, additive);
    }
    if let Some(((core, name, x, y, _, kind), q)) = closest {
        a.pane_hover_next[panel + 1] = format!(
            "{core} / {name} \u{b7} {}   {} = {x:.4}   {} = {y:.4}",
            TYPES[*kind], ARM_PARAMETERS[axes[0]], ARM_PARAMETERS[axes[1]]
        );
        if mods.alt {
            chart::label_box(
                &marks,
                clip_rect,
                q,
                format!("{core} / {name} \u{b7} {}", TYPES[*kind]),
                &th,
            );
        } else {
            let clicked = resp.clicked();
            resp.on_hover_text(format!(
                "{core} / {name} \u{b7} {}\n{}: {x:.6}\n{}: {y:.6}",
                TYPES[*kind], ARM_PARAMETERS[axes[0]], ARM_PARAMETERS[axes[1]]
            ));
            if clicked {
                a.project.select_cube_in_core(core, name, mods);
            }
            return;
        }
        if resp.clicked() {
            a.project.select_cube_in_core(core, name, mods);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_and_angular_axes_stay_linear() {
        assert_eq!(bounds([0.3, 0.6].into_iter(), 3, false), (-1., 1.));
        assert!(!can_log(3));
        assert!((14..20).all(|p| !can_log(p)));
        assert_eq!(coordinate(0.001, true), -3.);
        let (lo, hi) = bounds([0.001].into_iter(), 0, true);
        assert!(lo < -3. && hi > -3.);
    }

    #[test]
    fn anisotropy_page_paints_cartesian_and_polar_labels() {
        use crate::aniso_project::{Kind, Link, Project};
        let dir = std::env::temp_dir().join(format!("arm-pane-{}", std::process::id()));
        arm_core::demo::write_all(&dir).unwrap();
        let links = vec![Link {
            core: "ONE".into(),
            kind: Kind::Aarm,
            path: dir.join("demo_AIRM.jr6"),
        }];
        let mut a = Aniso::default();
        a.project
            .activate(Project::load(dir.join("test.json"), links, [12, 0, 12, 90]).unwrap());
        let mut prefs = Prefs::default();
        a.sync_project(&prefs);
        a.display.planes[0][2] = true;
        let ctx = egui::Context::default();
        for polar in [false, true] {
            a.display.polar[1] = polar;
            a.display.log[1][0] = polar;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280., 850.),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                page(
                    &mut a,
                    ui,
                    &mut prefs,
                    &Pal::new(true),
                    &mut plots::NetView::default(),
                );
            });
            out.textures_delta.clear();
            let labels: Vec<_> = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.text()),
                    _ => None,
                })
                .collect();
            for label in [
                "K1",
                "K2",
                "K3",
                "Axes & planes",
                "Mean remanence (A/m)",
                "Log X",
                "Log Y",
                "Polar",
                if polar {
                    "T angle, Pj radius (log)"
                } else {
                    "T"
                },
            ] {
                assert!(labels.contains(&label), "missing {label} in {labels:?}");
            }
        }
    }
}
