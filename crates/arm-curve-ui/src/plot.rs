//! Custom dual-panel dark-themed interactive plot using `egui::Painter`.

use arm_curve_core::linearity::{EffectiveMode, YMetric};
use egui::{
    Align2, Color32, CursorIcon, FontId, Painter, PointerButton, Pos2, Rect, Response, Sense,
    Shape, Stroke, StrokeKind, Ui, Vec2,
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ScaleMode {
    Linear,
    Log10,
    Symlog { linthresh: f64 },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum XUnit {
    MicroTesla,
    MilliTesla,
    Step,
}

impl XUnit {
    pub const ALL: [XUnit; 3] = [XUnit::MicroTesla, XUnit::MilliTesla, XUnit::Step];

    pub fn from_str_unit(s: &str) -> Self {
        match s {
            "µT" | "uT" => XUnit::MicroTesla,
            "mT" => XUnit::MilliTesla,
            "step" => XUnit::Step,
            _ => XUnit::MicroTesla,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            XUnit::MicroTesla => "µT",
            XUnit::MilliTesla => "mT",
            XUnit::Step => "step",
        }
    }

    pub fn axis_label(self) -> &'static str {
        match self {
            XUnit::MicroTesla => "DC Field [µT]",
            XUnit::MilliTesla => "AC / AF Field [mT]",
            XUnit::Step => "Step #",
        }
    }

    pub fn indicator_badge(self) -> &'static str {
        match self {
            XUnit::MicroTesla => "X-AXIS: DC FIELD [µT]",
            XUnit::MilliTesla => "X-AXIS: AC / AF FIELD [mT]",
            XUnit::Step => "X-AXIS: STEP #",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SubPlotMode {
    DeviationPct,
    ResidualPctMax,
    LocalSlope,
}

impl SubPlotMode {
    pub const ALL: [SubPlotMode; 3] = [
        SubPlotMode::DeviationPct,
        SubPlotMode::ResidualPctMax,
        SubPlotMode::LocalSlope,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SubPlotMode::DeviationPct => "Deviation % from Linear Fit",
            SubPlotMode::ResidualPctMax => "Residual (% of Mmax)",
            SubPlotMode::LocalSlope => "Local Slope dY/dX",
        }
    }
}

#[derive(Clone)]
pub struct PlottedSpecimen {
    pub name: String,
    pub color: Color32,
    pub is_active: bool,
    pub step_indices: Vec<usize>,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub err_y: Vec<f64>,
    pub is_acquisition: bool,
    pub mode: EffectiveMode,
    pub y_pred: Vec<f64>,
    pub dev_pct: Vec<f64>,
    pub res_pct_max: Vec<f64>,
    pub local_slopes: Vec<f64>,
    pub slope: f64,
    pub last_linear_x: Option<f64>,
    pub rollover_xy: Option<(f64, f64)>,
    pub sat_idx: Option<usize>,
    pub sat_target_y: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
pub struct ViewBounds {
    pub x_min: f64,
    pub x_max: f64,
    pub y_min: f64,
    pub y_max: f64,
    pub sub_y_min: f64,
    pub sub_y_max: f64,
}

pub const NRM_COLOR: Color32 = Color32::from_rgb(206, 122, 249);

#[derive(Clone, Default, PartialEq)]
pub struct NrmOverlay {
    pub residual: Option<f64>,
    pub points: Vec<(f64, f64)>,
}

struct DeferredFullscreen {
    title: String,
    specimens: Vec<PlottedSpecimen>,
    state: PlotState,
    dock_requested: bool,
    interaction: PlotInteraction,
}

pub struct PlotState {
    pub nrm: NrmOverlay,
    pub title: String,
    pub fullscreen: bool,
    pub x_unit: XUnit,
    pub y_metric: YMetric,
    pub log_y: bool,
    pub symlog_x: bool,
    pub show_linear_fit: bool,
    pub show_err_bars: bool,
    pub show_sub_panel: bool,
    pub sub_mode: SubPlotMode,
    pub dev_tol_pct: f64,
    pub box_zoom_mode: bool,
    pub selected_step: Option<(String, usize)>,
    pub bounds: Option<ViewBounds>,
    pub box_drag_start: Option<Pos2>,
    pub last_alt_readout: Option<String>,
    deferred: Option<std::sync::Arc<std::sync::Mutex<DeferredFullscreen>>>,
}

impl Default for PlotState {
    fn default() -> Self {
        Self {
            nrm: NrmOverlay::default(),
            title: String::new(),
            fullscreen: false,
            x_unit: XUnit::MicroTesla,
            y_metric: YMetric::NormalizedM,
            log_y: false,
            symlog_x: false,
            show_linear_fit: true,
            show_err_bars: true,
            show_sub_panel: true,
            sub_mode: SubPlotMode::DeviationPct,
            dev_tol_pct: 10.0,
            box_zoom_mode: false,
            selected_step: None,
            bounds: None,
            box_drag_start: None,
            last_alt_readout: None,
            deferred: None,
        }
    }
}

#[derive(Clone)]
pub struct PlotInteraction {
    pub selected_point: Option<(String, usize)>,
    pub alt_status_text: String,
}

fn forward_scale(v: f64, mode: ScaleMode) -> Option<f64> {
    if !v.is_finite() {
        return None;
    }
    match mode {
        ScaleMode::Linear => Some(v),
        ScaleMode::Log10 => (v > 0.0).then(|| v.log10()),
        ScaleMode::Symlog { linthresh } => {
            let av = v.abs();
            if av <= linthresh {
                Some(v)
            } else {
                Some(v.signum() * linthresh * (1.0 + (av / linthresh).ln()))
            }
        }
    }
}

fn inverse_scale(s: f64, mode: ScaleMode) -> f64 {
    match mode {
        ScaleMode::Linear => s,
        ScaleMode::Log10 => 10.0_f64.powf(s),
        ScaleMode::Symlog { linthresh } => {
            let asv = s.abs();
            if asv <= linthresh {
                s
            } else {
                s.signum() * linthresh * ((asv / linthresh) - 1.0).exp()
            }
        }
    }
}

fn nice_ticks(min_v: f64, max_v: f64, target_count: usize) -> Vec<f64> {
    let span = (max_v - min_v).abs();
    if !span.is_finite() || span <= 1e-18 {
        return vec![min_v];
    }
    let raw_step = span / (target_count.max(2) as f64);
    let mag = 10.0_f64.powf(raw_step.log10().floor());
    let norm = raw_step / mag;
    let nice_mult = if norm <= 1.5 {
        1.0
    } else if norm <= 3.0 {
        2.0
    } else if norm <= 7.0 {
        5.0
    } else {
        10.0
    };
    let step = nice_mult * mag;
    let start = (min_v / step).ceil() * step;
    let mut ticks = Vec::new();
    let mut cur = start;
    let mut guard = 0;
    while cur <= max_v + step * 1e-6 && guard < 32 {
        let v = if cur.abs() < step * 1e-9 { 0.0 } else { cur };
        ticks.push(v);
        cur += step;
        guard += 1;
    }
    ticks
}

fn symlog_ticks(min_x: f64, max_x: f64, linthresh: f64) -> Vec<f64> {
    let candidates = [
        -500.0, -200.0, -100.0, -50.0, -20.0, -10.0, -5.0, 0.0, 2.0, 5.0, 10.0, 20.0, 40.0, 60.0,
        100.0, 200.0, 300.0, 500.0, 1000.0, 2000.0,
    ];
    let mut out: Vec<f64> = candidates
        .into_iter()
        .filter(|&v| v >= min_x - 1e-9 && v <= max_x + 1e-9)
        .collect();
    if out.len() < 3 {
        let _ = linthresh;
        return nice_ticks(min_x, max_x, 7);
    }
    out.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    out
}

fn log10_ticks(min_s: f64, max_s: f64) -> Vec<f64> {
    let lo = min_s.floor() as i32;
    let hi = max_s.ceil() as i32;
    let mut out = Vec::new();
    for exp in lo..=hi {
        let s = exp as f64;
        if s >= min_s - 1e-6 && s <= max_s + 1e-6 {
            out.push(10.0_f64.powi(exp));
        }
    }
    if out.is_empty() {
        out.push(10.0_f64.powf(0.5 * (min_s + max_s)));
    }
    out
}

fn fmt_tick(v: f64) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    if v == 0.0 {
        return "0".into();
    }
    let a = v.abs();
    if (1e-2..1e4).contains(&a) {
        let s = format!("{v:.4}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s == "-0" { "0".into() } else { s.into() }
    } else {
        format!("{v:.2e}")
    }
}

fn fmt_sci(v: f64) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    if v == 0.0 {
        return "0.000".into();
    }
    let a = v.abs();
    if (1e-2..1e3).contains(&a) {
        let s = format!("{v:.4}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s == "-0" { "0".into() } else { s.into() }
    } else {
        format!("{v:.3e}")
    }
}

pub fn compute_auto_bounds(specimens: &[PlottedSpecimen], state: &PlotState) -> ViewBounds {
    let x_mode = x_scale_mode(state);
    let y_mode = y_scale_mode(state);

    let (mut xmin, mut xmax) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut ymin, mut ymax) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut smin, mut smax) = (f64::INFINITY, f64::NEG_INFINITY);

    for sp in specimens {
        for &xv in &sp.x {
            if let Some(sx) = forward_scale(xv, x_mode) {
                xmin = xmin.min(sx);
                xmax = xmax.max(sx);
            }
        }
        for &yv in &sp.y {
            if let Some(sy) = forward_scale(yv, y_mode) {
                ymin = ymin.min(sy);
                ymax = ymax.max(sy);
            }
        }
        if state.show_linear_fit {
            if sp.mode == EffectiveMode::DcLinearity && sp.is_acquisition {
                for &yp in &sp.y_pred {
                    if let Some(sy) = forward_scale(yp, y_mode) {
                        ymin = ymin.min(sy);
                        ymax = ymax.max(sy);
                    }
                }
            } else if matches!(sp.mode, EffectiveMode::AcSaturation | EffectiveMode::AfDemag)
                && sp.is_active
            {
                if let Some(ty) = sp.sat_target_y {
                    if let Some(sy) = forward_scale(ty, y_mode) {
                        ymin = ymin.min(sy);
                        ymax = ymax.max(sy);
                    }
                }
            }
        }
        match state.sub_mode {
            SubPlotMode::DeviationPct => {
                for &d in &sp.dev_pct {
                    if d.is_finite() {
                        smin = smin.min(d);
                        smax = smax.max(d);
                    }
                }
            }
            SubPlotMode::ResidualPctMax => {
                for &r in &sp.res_pct_max {
                    if r.is_finite() {
                        smin = smin.min(r);
                        smax = smax.max(r);
                    }
                }
            }
            SubPlotMode::LocalSlope => {
                for &slp in &sp.local_slopes {
                    if slp.is_finite() {
                        smin = smin.min(slp);
                        smax = smax.max(slp);
                    }
                }
                if sp.is_active
                    && sp.mode == EffectiveMode::DcLinearity
                    && sp.is_acquisition
                    && sp.slope.is_finite()
                {
                    smin = smin.min(sp.slope);
                    smax = smax.max(sp.slope);
                }
            }
        }
    }

    for &(x, _) in &state.nrm.points {
        if let Some(sx) = forward_scale(x, x_mode) {
            xmin = xmin.min(sx);
            xmax = xmax.max(sx);
        }
    }
    for y in state.nrm.points.iter().map(|p| p.1).chain(state.nrm.residual) {
        if let Some(sy) = forward_scale(y, y_mode) {
            ymin = ymin.min(sy);
            ymax = ymax.max(sy);
        }
    }
    if !xmin.is_finite() || !xmax.is_finite() {
        xmin = 0.0;
        xmax = 1.0;
    }
    if (xmax - xmin).abs() < 1e-12 {
        xmin -= 0.5;
        xmax += 0.5;
    }
    let xpad = (xmax - xmin) * 0.05;
    xmin -= xpad;
    xmax += xpad;

    if !ymin.is_finite() || !ymax.is_finite() {
        ymin = 0.0;
        ymax = 1.0;
    }
    if (ymax - ymin).abs() < 1e-12 {
        ymin -= 0.5;
        ymax += 0.5;
    }
    let ypad = (ymax - ymin) * 0.08;
    ymin -= ypad;
    ymax += ypad;

    if !smin.is_finite() || !smax.is_finite() {
        smin = -state.dev_tol_pct * 1.5;
        smax = state.dev_tol_pct * 1.5;
    }
    if state.sub_mode == SubPlotMode::DeviationPct {
        smin = smin.min(-state.dev_tol_pct * 1.25);
        smax = smax.max(state.dev_tol_pct * 1.25);
    } else if state.sub_mode == SubPlotMode::ResidualPctMax {
        smin = smin.min(0.0);
        smax = smax.max(0.0);
    }
    if (smax - smin).abs() < 1e-12 {
        smin -= 1.0;
        smax += 1.0;
    }
    let spad = (smax - smin) * 0.1;

    ViewBounds {
        x_min: xmin,
        x_max: xmax,
        y_min: ymin,
        y_max: ymax,
        sub_y_min: smin - spad,
        sub_y_max: smax + spad,
    }
}

fn x_scale_mode(state: &PlotState) -> ScaleMode {
    if state.symlog_x {
        ScaleMode::Symlog {
            linthresh: if state.x_unit == XUnit::MicroTesla { 10.0 } else { 5.0 },
        }
    } else {
        ScaleMode::Linear
    }
}

fn y_scale_mode(state: &PlotState) -> ScaleMode {
    if state.log_y {
        ScaleMode::Log10
    } else {
        ScaleMode::Linear
    }
}

fn to_screen(rect: Rect, sx: f64, sy: f64, xmin: f64, xmax: f64, ymin: f64, ymax: f64) -> Pos2 {
    let tx = (sx - xmin) / (xmax - xmin);
    let ty = (sy - ymin) / (ymax - ymin);
    Pos2::new(
        rect.left() + (tx as f32) * rect.width(),
        rect.bottom() - (ty as f32) * rect.height(),
    )
}

fn from_screen(rect: Rect, pos: Pos2, xmin: f64, xmax: f64, ymin: f64, ymax: f64) -> (f64, f64) {
    let tx = ((pos.x - rect.left()) / rect.width().max(1.0)) as f64;
    let ty = ((rect.bottom() - pos.y) / rect.height().max(1.0)) as f64;
    (xmin + tx * (xmax - xmin), ymin + ty * (ymax - ymin))
}

fn draw_dashed_polyline(painter: &Painter, pts: &[Pos2], stroke: Stroke) {
    if pts.len() < 2 {
        return;
    }
    for w in pts.windows(2) {
        let a = w[0];
        let b = w[1];
        let seg = b - a;
        let len = seg.length();
        if len < 1.0 {
            continue;
        }
        let dir = seg / len;
        let mut d = 0.0_f32;
        let dash = 7.0_f32;
        let gap = 5.0_f32;
        while d < len {
            let d_end = (d + dash).min(len);
            painter.line_segment([a + dir * d, a + dir * d_end], stroke);
            d += dash + gap;
        }
    }
}

pub fn render_plot(
    ui: &mut Ui,
    specimens: &[PlottedSpecimen],
    state: &mut PlotState,
) -> PlotInteraction {
    let shortcut = |ctx: &egui::Context| {
        ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::Space)
                || i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Space)
        })
    };
    if ui.rect_contains_pointer(ui.available_rect_before_wrap()) && shortcut(ui.ctx()) {
        state.fullscreen = !state.fullscreen;
    }
    if !state.fullscreen {
        state.deferred = None;
        return draw_plot(ui, specimens, state);
    }
    let title = if state.title.is_empty() {
        format!("Acquisition test  /  {}", specimens.iter().find(|s| s.is_active).map_or("", |s| &s.name))
    } else {
        state.title.clone()
    };
    let mut dock = ui.button("Return plot to pane").clicked();
    let shared = state.deferred.get_or_insert_with(|| {
        std::sync::Arc::new(std::sync::Mutex::new(DeferredFullscreen {
            title: title.clone(),
            specimens: specimens.to_vec(),
            state: PlotState {
                nrm: state.nrm.clone(),
                title: state.title.clone(),
                fullscreen: true,
                x_unit: state.x_unit,
                y_metric: state.y_metric,
                log_y: state.log_y,
                symlog_x: state.symlog_x,
                show_linear_fit: state.show_linear_fit,
                show_err_bars: state.show_err_bars,
                show_sub_panel: state.show_sub_panel,
                sub_mode: state.sub_mode,
                dev_tol_pct: state.dev_tol_pct,
                box_zoom_mode: state.box_zoom_mode,
                selected_step: state.selected_step.clone(),
                bounds: state.bounds,
                box_drag_start: state.box_drag_start,
                last_alt_readout: state.last_alt_readout.clone(),
                deferred: None,
            },
            dock_requested: false,
            interaction: PlotInteraction {
                selected_point: None,
                alt_status_text: "Alt Cursor: hold Alt over plot".to_string(),
            },
        }))
    }).clone();

    let returned = {
        let mut d = shared.lock().unwrap_or_else(|e| e.into_inner());
        if d.dock_requested {
            dock = true;
        }
        state.bounds = d.state.bounds;
        state.selected_step = d.state.selected_step.clone();
        state.box_drag_start = d.state.box_drag_start;
        state.last_alt_readout = d.state.last_alt_readout.clone();
        d.title = title.clone();
        d.specimens = specimens.to_vec();
        d.state.nrm = state.nrm.clone();
        d.state.title = state.title.clone();
        d.state.x_unit = state.x_unit;
        d.state.y_metric = state.y_metric;
        d.state.log_y = state.log_y;
        d.state.symlog_x = state.symlog_x;
        d.state.show_linear_fit = state.show_linear_fit;
        d.state.show_err_bars = state.show_err_bars;
        d.state.show_sub_panel = state.show_sub_panel;
        d.state.sub_mode = state.sub_mode;
        d.state.dev_tol_pct = state.dev_tol_pct;
        d.state.box_zoom_mode = state.box_zoom_mode;
        d.interaction.clone()
    };

    if dock {
        state.fullscreen = false;
        state.deferred = None;
        ui.ctx().request_repaint();
        return returned;
    }

    let viewport = egui::ViewportId::from_hash_of(("arm-plot", ui.scope_id()));
    let builder = egui::ViewportBuilder::default().with_title(&title).with_fullscreen(true);
    let shared_cb = shared.clone();
    ui.ctx().show_viewport_deferred(viewport, builder, move |child, _| {
        let mut d = shared_cb.lock().unwrap_or_else(|e| e.into_inner());
        let mut close_now = d.dock_requested
            || child.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape))
            || child.input_mut(|i| {
                i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::Space)
                    || i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Space)
            });
        if close_now {
            d.dock_requested = true;
            let closing_title = d.title.clone();
            child.ctx().send_viewport_cmd(egui::ViewportCommand::Visible(false));
            activate_root_on_dock(child.ctx(), &closing_title);
            return;
        }
        let DeferredFullscreen { title, specimens, state: fs_state, interaction, .. } = &mut *d;
        let out = egui::CentralPanel::default().show(child, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading(&*title);
                if ui.button("Return to pane  \u{b7}  Esc").clicked() { close_now = true; }
                if ui.button("Reset zoom").clicked() { fs_state.bounds = None; }
                if let Some(y) = fs_state.nrm.residual {
                    ui.colored_label(NRM_COLOR, format!("NRM at 200 mT   {y:.5}"));
                }
            });
            draw_plot(ui, specimens, fs_state)
        }).inner;
        let changed = out.selected_point.is_some();
        *interaction = out;
        if close_now {
            d.dock_requested = true;
            let closing_title = d.title.clone();
            child.ctx().send_viewport_cmd(egui::ViewportCommand::Visible(false));
            activate_root_on_dock(child.ctx(), &closing_title);
        } else if changed {
            child.ctx().request_repaint_of(egui::ViewportId::ROOT);
        }
    });
    returned
}

#[cfg(all(target_os = "linux", not(test)))]
fn select_hyprland_root_address(clients_json: &str, pid: u32, closing_title: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(clients_json).ok()?;
    let clients = v.as_array()?;
    let mine: Vec<&serde_json::Value> = clients
        .iter()
        .filter(|c| {
            c.get("pid").and_then(|x| x.as_u64()) == Some(u64::from(pid))
                && c.get("address").and_then(|x| x.as_str()).is_some_and(|a| {
                    a.strip_prefix("0x").is_some_and(|h| !h.is_empty() && h.bytes().all(|b| b.is_ascii_hexdigit()))
                })
        })
        .collect();
    let addr = |c: &serde_json::Value| c.get("address").and_then(|x| x.as_str()).map(str::to_string);
    fn title(c: &serde_json::Value) -> &str { c.get("title").and_then(|x| x.as_str()).unwrap_or("") }
    fn init_title(c: &serde_json::Value) -> &str { c.get("initialTitle").and_then(|x| x.as_str()).unwrap_or("") }
    let focus_hist = |c: &serde_json::Value| c.get("focusHistoryID").and_then(|x| x.as_i64()).unwrap_or(0);

    mine.iter()
        .copied()
        .find(|c| init_title(c) == "RockMag Studio" || title(c).starts_with("RockMag Studio"))
        .or_else(|| {
            mine.iter().copied().find(|c| {
                title(c) != closing_title
                    && init_title(c) != closing_title
                    && !init_title(c).starts_with("AMS Studio - ")
            })
        })
        .or_else(|| mine.iter().copied().find(|c| focus_hist(c) > 0 && title(c) != closing_title))
        .and_then(addr)
}

#[cfg(all(target_os = "linux", not(test)))]
fn focus_hyprland_root_window(closing_title: String) {
    let Some(sig) = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE") else { return };
    let pid = std::process::id();
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        use std::os::unix::net::UnixStream;
        use std::path::Path;
        use std::time::Duration;
        fn hypr_ipc(sock: &Path, cmd: &str, timeout: Option<Duration>) -> Option<String> {
            let mut s = UnixStream::connect(sock).ok()?;
            let _ = s.set_read_timeout(timeout);
            let _ = s.set_write_timeout(timeout);
            s.write_all(cmd.as_bytes()).ok()?;
            let _ = s.shutdown(std::net::Shutdown::Write);
            let mut resp = String::new();
            s.read_to_string(&mut resp).ok()?;
            Some(resp)
        }
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("/tmp"));
        let primary = runtime.join("hypr").join(&sig).join(".socket.sock");
        let fallback = std::path::PathBuf::from("/tmp/hypr").join(&sig).join(".socket.sock");
        let sock = if primary.exists() { primary } else { fallback };
        let timeout = Some(Duration::from_millis(200));
        let Some(resp) = hypr_ipc(&sock, "j/clients", timeout) else { return };
        let Some(addr) = select_hyprland_root_address(&resp, pid, &closing_title) else { return };
        let lua_cmd = format!("dispatch hl.dsp.focus({{ window = \"address:{addr}\" }})");
        let r = hypr_ipc(&sock, &lua_cmd, timeout);
        if r.as_deref().is_some_and(|s| s.starts_with("ok")) {
            let _ = hypr_ipc(&sock, "dispatch hl.dsp.window.bring_to_top()", timeout);
        } else {
            let _ = hypr_ipc(&sock, &format!("dispatch focuswindow address:{addr}"), timeout);
        }
    });
}

#[cfg(not(all(target_os = "linux", not(test))))]
fn focus_hyprland_root_window(_closing_title: String) {}

fn activate_root_on_dock(ctx: &egui::Context, closing_title: &str) {
    ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
    #[cfg(target_os = "linux")]
    ctx.send_viewport_cmd_to(
        egui::ViewportId::ROOT,
        egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Critical),
    );
    ctx.request_repaint_of(egui::ViewportId::ROOT);
    focus_hyprland_root_window(closing_title.to_string());
}

fn draw_plot(ui: &mut Ui, specimens: &[PlottedSpecimen], state: &mut PlotState) -> PlotInteraction {
    let mut out = PlotInteraction {
        selected_point: None,
        alt_status_text: "Alt Cursor: hold Alt over plot".to_string(),
    };

    if state.bounds.is_none() {
        state.bounds = Some(compute_auto_bounds(specimens, state));
    }

    let full_rect = ui.available_rect_before_wrap();
    let response: Response = ui.allocate_rect(full_rect, Sense::click_and_drag());
    if full_rect.width() < 100.0 || full_rect.height() < 100.0 {
        return out;
    }

    let plot_area = Rect::from_min_max(
        Pos2::new(full_rect.left() + 74.0, full_rect.top() + 14.0),
        Pos2::new(full_rect.right() - 16.0, full_rect.bottom() - 40.0),
    );
    let (main_rect, sub_rect) = if state.show_sub_panel {
        let total_h = plot_area.height();
        let main_h = (total_h - 14.0) * 0.69;
        let mr = Rect::from_min_max(
            plot_area.min,
            Pos2::new(plot_area.right(), plot_area.top() + main_h),
        );
        let sr = Rect::from_min_max(
            Pos2::new(plot_area.left(), mr.bottom() + 14.0),
            plot_area.max,
        );
        (mr, Some(sr))
    } else {
        (plot_area, None)
    };

    let x_mode = x_scale_mode(state);
    let y_mode = y_scale_mode(state);

    if response.double_clicked() {
        state.bounds = Some(compute_auto_bounds(specimens, state));
        state.box_drag_start = None;
    }

    let mut bounds = state.bounds.unwrap();

    let middle_drag = response.dragged_by(PointerButton::Middle);
    let primary_drag = response.dragged_by(PointerButton::Primary);

    if middle_drag || (primary_drag && !state.box_zoom_mode) {
        let delta = response.drag_delta();
        if delta != Vec2::ZERO {
            let active_rect = if let Some(sr) = sub_rect {
                if response.interact_pointer_pos().is_some_and(|p| sr.contains(p)) {
                    sr
                } else {
                    main_rect
                }
            } else {
                main_rect
            };
            let dx = (delta.x as f64 / active_rect.width().max(1.0) as f64)
                * (bounds.x_max - bounds.x_min);
            bounds.x_min -= dx;
            bounds.x_max -= dx;
            if sub_rect.is_some_and(|sr| active_rect == sr) {
                let dy = (delta.y as f64 / active_rect.height().max(1.0) as f64)
                    * (bounds.sub_y_max - bounds.sub_y_min);
                bounds.sub_y_min += dy;
                bounds.sub_y_max += dy;
            } else {
                let dy = (delta.y as f64 / active_rect.height().max(1.0) as f64)
                    * (bounds.y_max - bounds.y_min);
                bounds.y_min += dy;
                bounds.y_max += dy;
            }
        }
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    } else if primary_drag && state.box_zoom_mode {
        if state.box_drag_start.is_none() {
            state.box_drag_start = response.interact_pointer_pos();
        }
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
    } else if let Some(start_pos) = state.box_drag_start.take() {
        if let Some(end_pos) = response.interact_pointer_pos() {
            if (end_pos - start_pos).length() > 8.0 && main_rect.contains(start_pos) {
                let (x0, y0) = from_screen(
                    main_rect,
                    start_pos,
                    bounds.x_min,
                    bounds.x_max,
                    bounds.y_min,
                    bounds.y_max,
                );
                let (x1, y1) = from_screen(
                    main_rect,
                    end_pos,
                    bounds.x_min,
                    bounds.x_max,
                    bounds.y_min,
                    bounds.y_max,
                );
                bounds.x_min = x0.min(x1);
                bounds.x_max = x0.max(x1);
                bounds.y_min = y0.min(y1);
                bounds.y_max = y0.max(y1);
            }
        }
    }

    if response.hovered() {
        let (zd, scroll_y) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta.y));
        // Scale by smooth scroll magnitude so one wheel notch zooms ~10-12% total instead of
        // compounding ~15% per animation frame across multi-frame scroll smoothing.
        let factor_opt = if (zd - 1.0).abs() > 1e-4 {
            Some((1.0 / (zd as f64).powf(0.7)).clamp(0.85, 1.18))
        } else if scroll_y.abs() > 0.01 {
            Some((-scroll_y as f64 * 0.0028).exp().clamp(0.85, 1.18))
        } else {
            None
        };
        if let Some(factor) = factor_opt {
            let cursor = response.hover_pos().unwrap_or(main_rect.center());
            let in_sub = sub_rect.is_some_and(|sr| sr.contains(cursor));
            let ref_rect = if in_sub { sub_rect.unwrap() } else { main_rect };
            let (cx, cy_m) = from_screen(
                main_rect,
                cursor,
                bounds.x_min,
                bounds.x_max,
                bounds.y_min,
                bounds.y_max,
            );
            bounds.x_min = cx - (cx - bounds.x_min) * factor;
            bounds.x_max = cx + (bounds.x_max - cx) * factor;
            if in_sub {
                let (_, cy_s) = from_screen(
                    ref_rect,
                    cursor,
                    bounds.x_min,
                    bounds.x_max,
                    bounds.sub_y_min,
                    bounds.sub_y_max,
                );
                bounds.sub_y_min = cy_s - (cy_s - bounds.sub_y_min) * factor;
                bounds.sub_y_max = cy_s + (bounds.sub_y_max - cy_s) * factor;
            } else {
                bounds.y_min = cy_m - (cy_m - bounds.y_min) * factor;
                bounds.y_max = cy_m + (bounds.y_max - cy_m) * factor;
            }
        }
    }

    if response.clicked_by(PointerButton::Primary) && !state.box_zoom_mode {
        if let Some(click_pos) = response.interact_pointer_pos() {
            if main_rect.contains(click_pos) {
                let mut best: Option<(f32, String, usize)> = None;
                for sp in specimens {
                    for ((&step_idx, &xv), &yv) in sp.step_indices.iter().zip(&sp.x).zip(&sp.y) {
                        let (Some(sx), Some(sy)) =
                            (forward_scale(xv, x_mode), forward_scale(yv, y_mode))
                        else {
                            continue;
                        };
                        let p = to_screen(
                            main_rect,
                            sx,
                            sy,
                            bounds.x_min,
                            bounds.x_max,
                            bounds.y_min,
                            bounds.y_max,
                        );
                        let dist = click_pos.distance(p);
                        if dist <= 18.0 && best.as_ref().is_none_or(|b| dist < b.0) {
                            best = Some((dist, sp.name.clone(), step_idx));
                        }
                    }
                }
                if let Some((_, name, step_idx)) = best {
                    state.selected_step = Some((name.clone(), step_idx));
                    out.selected_point = Some((name, step_idx));
                }
            }
        }
    }

    state.bounds = Some(bounds);

    let painter = ui.painter_at(full_rect);
    // Canvas chrome follows the active egui theme. The dark values are byte-identical to what this file
    // used before light mode existed; the light values keep the same hues lifted onto white.
    let dark = painter.ctx().global_style().visuals.dark_mode;
    painter.rect_filled(
        full_rect,
        0.0,
        if dark { Color32::from_rgb(20, 23, 28) } else { Color32::from_rgb(246, 248, 251) },
    );
    painter.rect_filled(
        main_rect,
        0.0,
        if dark { Color32::from_rgb(24, 28, 35) } else { Color32::from_rgb(255, 255, 255) },
    );
    if let Some(sr) = sub_rect {
        painter.rect_filled(
            sr,
            0.0,
            if dark { Color32::from_rgb(24, 28, 35) } else { Color32::from_rgb(255, 255, 255) },
        );
    }

    let grid_stroke = Stroke::new(
        1.0,
        if dark {
            Color32::from_rgba_unmultiplied(38, 44, 54, 200)
        } else {
            Color32::from_rgba_unmultiplied(148, 163, 184, 110)
        },
    );
    let border_stroke = Stroke::new(
        1.0,
        if dark { Color32::from_rgb(50, 57, 70) } else { Color32::from_rgb(148, 163, 184) },
    );
    let tick_col = if dark { Color32::from_rgb(203, 213, 225) } else { Color32::from_rgb(51, 65, 85) };
    let tick_font = FontId::proportional(11.0);

    let raw_xmin = inverse_scale(bounds.x_min, x_mode);
    let raw_xmax = inverse_scale(bounds.x_max, x_mode);
    let x_ticks = match x_mode {
        ScaleMode::Linear => nice_ticks(bounds.x_min, bounds.x_max, 8),
        ScaleMode::Symlog { linthresh } => symlog_ticks(raw_xmin, raw_xmax, linthresh),
        ScaleMode::Log10 => log10_ticks(bounds.x_min, bounds.x_max),
    };

    for &tx in &x_ticks {
        let Some(sx) = forward_scale(tx, x_mode) else {
            continue;
        };
        if sx < bounds.x_min - 1e-9 || sx > bounds.x_max + 1e-9 {
            continue;
        }
        let px = to_screen(
            main_rect,
            sx,
            bounds.y_min,
            bounds.x_min,
            bounds.x_max,
            bounds.y_min,
            bounds.y_max,
        )
        .x;
        painter.line_segment(
            [Pos2::new(px, main_rect.top()), Pos2::new(px, main_rect.bottom())],
            grid_stroke,
        );
        if let Some(sr) = sub_rect {
            painter.line_segment([Pos2::new(px, sr.top()), Pos2::new(px, sr.bottom())], grid_stroke);
            painter.text(
                Pos2::new(px, sr.bottom() + 4.0),
                Align2::CENTER_TOP,
                fmt_tick(tx),
                tick_font.clone(),
                tick_col,
            );
        } else {
            painter.text(
                Pos2::new(px, main_rect.bottom() + 4.0),
                Align2::CENTER_TOP,
                fmt_tick(tx),
                tick_font.clone(),
                tick_col,
            );
        }
    }

    let y_ticks = match y_mode {
        ScaleMode::Linear => nice_ticks(bounds.y_min, bounds.y_max, 7),
        ScaleMode::Log10 => log10_ticks(bounds.y_min, bounds.y_max),
        ScaleMode::Symlog { .. } => nice_ticks(bounds.y_min, bounds.y_max, 7),
    };
    for &ty in &y_ticks {
        let Some(sy) = forward_scale(ty, y_mode) else {
            continue;
        };
        if sy < bounds.y_min - 1e-9 || sy > bounds.y_max + 1e-9 {
            continue;
        }
        let py = to_screen(
            main_rect,
            bounds.x_min,
            sy,
            bounds.x_min,
            bounds.x_max,
            bounds.y_min,
            bounds.y_max,
        )
        .y;
        painter.line_segment(
            [Pos2::new(main_rect.left(), py), Pos2::new(main_rect.right(), py)],
            grid_stroke,
        );
        painter.text(
            Pos2::new(main_rect.left() - 6.0, py),
            Align2::RIGHT_CENTER,
            fmt_tick(ty),
            tick_font.clone(),
            tick_col,
        );
    }

    if let Some(sr) = sub_rect {
        let sub_ticks = nice_ticks(bounds.sub_y_min, bounds.sub_y_max, 4);
        for &ty in &sub_ticks {
            if ty < bounds.sub_y_min - 1e-9 || ty > bounds.sub_y_max + 1e-9 {
                continue;
            }
            let py = to_screen(
                sr,
                bounds.x_min,
                ty,
                bounds.x_min,
                bounds.x_max,
                bounds.sub_y_min,
                bounds.sub_y_max,
            )
            .y;
            painter.line_segment([Pos2::new(sr.left(), py), Pos2::new(sr.right(), py)], grid_stroke);
            painter.text(
                Pos2::new(sr.left() - 6.0, py),
                Align2::RIGHT_CENTER,
                fmt_tick(ty),
                tick_font.clone(),
                tick_col,
            );
        }

        let sub_painter = painter.with_clip_rect(sr);
        match state.sub_mode {
            SubPlotMode::DeviationPct => {
                let py_top = to_screen(
                    sr,
                    bounds.x_min,
                    state.dev_tol_pct,
                    bounds.x_min,
                    bounds.x_max,
                    bounds.sub_y_min,
                    bounds.sub_y_max,
                )
                .y;
                let py_bot = to_screen(
                    sr,
                    bounds.x_min,
                    -state.dev_tol_pct,
                    bounds.x_min,
                    bounds.x_max,
                    bounds.sub_y_min,
                    bounds.sub_y_max,
                )
                .y;
                let band_rect = Rect::from_min_max(
                    Pos2::new(sr.left(), py_top.min(py_bot)),
                    Pos2::new(sr.right(), py_top.max(py_bot)),
                );
                sub_painter.rect_filled(
                    band_rect,
                    0.0,
                    Color32::from_rgba_unmultiplied(16, 185, 129, 26),
                );
                let tol_stroke = Stroke::new(1.0, Color32::from_rgb(52, 211, 153));
                sub_painter.line_segment(
                    [Pos2::new(sr.left(), py_top), Pos2::new(sr.right(), py_top)],
                    tol_stroke,
                );
                sub_painter.line_segment(
                    [Pos2::new(sr.left(), py_bot), Pos2::new(sr.right(), py_bot)],
                    tol_stroke,
                );

                let py_zero = to_screen(
                    sr,
                    bounds.x_min,
                    0.0,
                    bounds.x_min,
                    bounds.x_max,
                    bounds.sub_y_min,
                    bounds.sub_y_max,
                )
                .y;
                sub_painter.line_segment(
                    [Pos2::new(sr.left(), py_zero), Pos2::new(sr.right(), py_zero)],
                    Stroke::new(1.0, Color32::from_rgb(107, 114, 128)),
                );
            }
            SubPlotMode::ResidualPctMax => {
                let py_zero = to_screen(
                    sr,
                    bounds.x_min,
                    0.0,
                    bounds.x_min,
                    bounds.x_max,
                    bounds.sub_y_min,
                    bounds.sub_y_max,
                )
                .y;
                sub_painter.line_segment(
                    [Pos2::new(sr.left(), py_zero), Pos2::new(sr.right(), py_zero)],
                    Stroke::new(1.0, Color32::from_rgb(107, 114, 128)),
                );
            }
            SubPlotMode::LocalSlope => {
                if let Some(act) = specimens
                    .iter()
                    .find(|s| s.is_active && s.mode == EffectiveMode::DcLinearity && s.is_acquisition && s.slope > 0.0)
                {
                    let py_slp = to_screen(
                        sr,
                        bounds.x_min,
                        act.slope,
                        bounds.x_min,
                        bounds.x_max,
                        bounds.sub_y_min,
                        bounds.sub_y_max,
                    )
                    .y;
                    draw_dashed_polyline(
                        &sub_painter,
                        &[Pos2::new(sr.left(), py_slp), Pos2::new(sr.right(), py_slp)],
                        Stroke::new(1.2, Color32::from_rgb(52, 211, 153)),
                    );
                }
            }
        }
    }

    let main_painter = painter.with_clip_rect(main_rect);
    let mut legend_items: Vec<(String, Color32)> = Vec::new();

    // Active regime shading (DC Linear, AC Plateau, or AF Wiped)
    if state.show_linear_fit {
        if let Some(act) = specimens.iter().find(|s| s.is_active) {
            match act.mode {
                EffectiveMode::DcLinearity if act.is_acquisition => {
                    if let (Some(x0), Some(lim_x)) = (act.x.first().copied(), act.last_linear_x) {
                        if let (Some(sx0), Some(sx1)) =
                            (forward_scale(x0, x_mode), forward_scale(lim_x, x_mode))
                        {
                            let p0 = to_screen(
                                main_rect,
                                sx0,
                                bounds.y_min,
                                bounds.x_min,
                                bounds.x_max,
                                bounds.y_min,
                                bounds.y_max,
                            );
                            let p1 = to_screen(
                                main_rect,
                                sx1,
                                bounds.y_max,
                                bounds.x_min,
                                bounds.x_max,
                                bounds.y_min,
                                bounds.y_max,
                            );
                            let span_rect = Rect::from_min_max(
                                Pos2::new(p0.x.min(p1.x), main_rect.top()),
                                Pos2::new(p0.x.max(p1.x), main_rect.bottom()),
                            );
                            main_painter.rect_filled(
                                span_rect,
                                0.0,
                                Color32::from_rgba_unmultiplied(16, 185, 129, 24),
                            );
                        }
                    }
                }
                EffectiveMode::AcSaturation | EffectiveMode::AfDemag => {
                    if let Some(si) = act.sat_idx {
                        if let (Some(&x_sat), Some(&x_end)) = (act.x.get(si), act.x.last()) {
                            if let (Some(sx0), Some(sx1)) =
                                (forward_scale(x_sat, x_mode), forward_scale(x_end, x_mode))
                            {
                                let p0 = to_screen(
                                    main_rect,
                                    sx0,
                                    bounds.y_min,
                                    bounds.x_min,
                                    bounds.x_max,
                                    bounds.y_min,
                                    bounds.y_max,
                                );
                                let p1 = to_screen(
                                    main_rect,
                                    sx1,
                                    bounds.y_max,
                                    bounds.x_min,
                                    bounds.x_max,
                                    bounds.y_min,
                                    bounds.y_max,
                                );
                                let span_rect = Rect::from_min_max(
                                    Pos2::new(p0.x.min(p1.x), main_rect.top()),
                                    Pos2::new(p0.x.max(p1.x), main_rect.bottom()),
                                );
                                main_painter.rect_filled(
                                    span_rect,
                                    0.0,
                                    Color32::from_rgba_unmultiplied(16, 185, 129, 24),
                                );
                            }
                        }
                    }
                    if let Some(ty) = act.sat_target_y {
                        if let Some(sy) = forward_scale(ty, y_mode) {
                            let py = to_screen(
                                main_rect,
                                bounds.x_min,
                                sy,
                                bounds.x_min,
                                bounds.x_max,
                                bounds.y_min,
                                bounds.y_max,
                            )
                            .y;
                            draw_dashed_polyline(
                                &main_painter,
                                &[
                                    Pos2::new(main_rect.left(), py),
                                    Pos2::new(main_rect.right(), py),
                                ],
                                Stroke::new(1.3, Color32::from_rgba_unmultiplied(52, 211, 153, 200)),
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // References never participate in ARM fits, point selection or CSV export.
    let screen = |x, y| Some(to_screen(main_rect, forward_scale(x, x_mode)?,
        forward_scale(y, y_mode)?, bounds.x_min, bounds.x_max, bounds.y_min, bounds.y_max));
    if let Some(p) = state.nrm.residual.and_then(|y| screen(0.0, y)) {
        draw_dashed_polyline(&main_painter, &[Pos2::new(main_rect.left(), p.y),
            Pos2::new(main_rect.right(), p.y)], Stroke::new(1.6, NRM_COLOR));
    }
    let nrm: Vec<_> = state.nrm.points.iter().filter_map(|&(x,y)| screen(x,y)).collect();
    for pair in nrm.windows(2) {
        main_painter.line_segment([pair[0], pair[1]], Stroke::new(1.7, NRM_COLOR));
    }
    for point in nrm {
        main_painter.circle_stroke(point, 3.2, Stroke::new(1.5, NRM_COLOR));
    }

    for sp in specimens {
        let lw = if sp.is_active { 2.4 } else { 1.5 };
        let alpha = if sp.is_active { 255 } else { 195 };
        let col = Color32::from_rgba_unmultiplied(sp.color.r(), sp.color.g(), sp.color.b(), alpha);
        legend_items.push((sp.name.clone(), col));

        if state.show_linear_fit
            && sp.mode == EffectiveMode::DcLinearity
            && sp.is_acquisition
            && sp.x.len() == sp.y_pred.len()
        {
            let fit_pts: Vec<Pos2> = sp
                .x
                .iter()
                .zip(&sp.y_pred)
                .filter_map(|(&xv, &yp)| {
                    let sx = forward_scale(xv, x_mode)?;
                    let sy = forward_scale(yp, y_mode)?;
                    Some(to_screen(
                        main_rect,
                        sx,
                        sy,
                        bounds.x_min,
                        bounds.x_max,
                        bounds.y_min,
                        bounds.y_max,
                    ))
                })
                .collect();
            let fit_col =
                Color32::from_rgba_unmultiplied(sp.color.r(), sp.color.g(), sp.color.b(), 155);
            draw_dashed_polyline(&main_painter, &fit_pts, Stroke::new(1.3, fit_col));
        }

        if state.show_err_bars {
            let err_col =
                Color32::from_rgba_unmultiplied(sp.color.r(), sp.color.g(), sp.color.b(), 130);
            for ((&xv, &yv), &ev) in sp.x.iter().zip(&sp.y).zip(&sp.err_y) {
                if !ev.is_finite() || ev <= 0.0 {
                    continue;
                }
                let Some(sx) = forward_scale(xv, x_mode) else {
                    continue;
                };
                let Some(sy_hi) = forward_scale(yv + ev, y_mode) else {
                    continue;
                };
                let Some(sy_lo) = forward_scale(yv - ev, y_mode) else {
                    continue;
                };
                let p_hi = to_screen(
                    main_rect,
                    sx,
                    sy_hi,
                    bounds.x_min,
                    bounds.x_max,
                    bounds.y_min,
                    bounds.y_max,
                );
                let p_lo = to_screen(
                    main_rect,
                    sx,
                    sy_lo,
                    bounds.x_min,
                    bounds.x_max,
                    bounds.y_min,
                    bounds.y_max,
                );
                main_painter.line_segment([p_hi, p_lo], Stroke::new(1.0, err_col));
                main_painter.line_segment(
                    [Pos2::new(p_hi.x - 3.0, p_hi.y), Pos2::new(p_hi.x + 3.0, p_hi.y)],
                    Stroke::new(1.0, err_col),
                );
                main_painter.line_segment(
                    [Pos2::new(p_lo.x - 3.0, p_lo.y), Pos2::new(p_lo.x + 3.0, p_lo.y)],
                    Stroke::new(1.0, err_col),
                );
            }
        }

        let mut pts = Vec::new();
        let mut pt_meta = Vec::new();
        for ((&step_idx, &xv), &yv) in sp.step_indices.iter().zip(&sp.x).zip(&sp.y) {
            if let (Some(sx), Some(sy)) = (forward_scale(xv, x_mode), forward_scale(yv, y_mode)) {
                pts.push(to_screen(
                    main_rect,
                    sx,
                    sy,
                    bounds.x_min,
                    bounds.x_max,
                    bounds.y_min,
                    bounds.y_max,
                ));
                pt_meta.push(step_idx);
            }
        }
        if pts.len() >= 2 {
            main_painter.add(Shape::line(pts.clone(), Stroke::new(lw, col)));
        }
        let rad = if sp.is_active { 4.2 } else { 3.2 };
        for (p, step_idx) in pts.iter().zip(pt_meta) {
            main_painter.circle_filled(*p, rad, col);
            if sp.is_active
                && state
                    .selected_step
                    .as_ref()
                    .is_some_and(|(n, idx)| n == &sp.name && *idx == step_idx)
            {
                main_painter.circle_stroke(*p, 8.0, Stroke::new(2.2, Color32::WHITE));
            }
        }

        if state.show_linear_fit && sp.is_active {
            if sp.mode == EffectiveMode::DcLinearity {
                if let Some((rx, ry)) = sp.rollover_xy {
                    if let (Some(sx), Some(sy)) =
                        (forward_scale(rx, x_mode), forward_scale(ry, y_mode))
                    {
                        let rp = to_screen(
                            main_rect,
                            sx,
                            sy,
                            bounds.x_min,
                            bounds.x_max,
                            bounds.y_min,
                            bounds.y_max,
                        );
                        main_painter.circle_stroke(
                            rp,
                            7.5,
                            Stroke::new(2.0, Color32::from_rgb(248, 113, 113)),
                        );
                    }
                }
            } else if sp.mode == EffectiveMode::AcSaturation {
                if let Some(si) = sp.sat_idx {
                    if let (Some(&rx), Some(&ry)) = (sp.x.get(si), sp.y.get(si)) {
                        if let (Some(sx), Some(sy)) =
                            (forward_scale(rx, x_mode), forward_scale(ry, y_mode))
                        {
                            let rp = to_screen(
                                main_rect,
                                sx,
                                sy,
                                bounds.x_min,
                                bounds.x_max,
                                bounds.y_min,
                                bounds.y_max,
                            );
                            main_painter.circle_stroke(
                                rp,
                                7.5,
                                Stroke::new(2.0, Color32::from_rgb(52, 211, 153)),
                            );
                        }
                    }
                }
            }
        }

        if let Some(sr) = sub_rect {
            let sub_painter = painter.with_clip_rect(sr);
            let sub_vals = match state.sub_mode {
                SubPlotMode::DeviationPct => &sp.dev_pct,
                SubPlotMode::ResidualPctMax => &sp.res_pct_max,
                SubPlotMode::LocalSlope => &sp.local_slopes,
            };
            let sub_pts: Vec<Pos2> = sp
                .x
                .iter()
                .zip(sub_vals)
                .filter_map(|(&xv, &sv)| {
                    if !sv.is_finite() {
                        return None;
                    }
                    let sx = forward_scale(xv, x_mode)?;
                    Some(to_screen(
                        sr,
                        sx,
                        sv,
                        bounds.x_min,
                        bounds.x_max,
                        bounds.sub_y_min,
                        bounds.sub_y_max,
                    ))
                })
                .collect();
            if sub_pts.len() >= 2 {
                sub_painter.add(Shape::line(
                    sub_pts.clone(),
                    Stroke::new(if sp.is_active { 1.9 } else { 1.3 }, col),
                ));
            }
            for p in sub_pts {
                sub_painter.circle_filled(p, 3.0, col);
            }
        }
    }

    if let (Some(start), Some(curr)) = (state.box_drag_start, response.interact_pointer_pos()) {
        let box_rect = Rect::from_two_pos(start, curr).intersect(main_rect);
        main_painter.rect_filled(
            box_rect,
            0.0,
            Color32::from_rgba_unmultiplied(56, 189, 248, 35),
        );
        main_painter.rect_stroke(
            box_rect,
            0.0,
            Stroke::new(1.5, Color32::from_rgb(56, 189, 248)),
            StrokeKind::Inside,
        );
    }

    painter.rect_stroke(main_rect, 0.0, border_stroke, StrokeKind::Inside);
    if let Some(sr) = sub_rect {
        painter.rect_stroke(sr, 0.0, border_stroke, StrokeKind::Inside);
    }

    let bottom_ref = sub_rect.unwrap_or(main_rect);
    painter.text(
        Pos2::new(bottom_ref.center().x, bottom_ref.bottom() + 22.0),
        Align2::CENTER_TOP,
        state.x_unit.axis_label(),
        FontId::proportional(12.0),
        tick_col,
    );
    painter.text(
        Pos2::new(full_rect.left() + 8.0, main_rect.top() + 2.0),
        Align2::LEFT_TOP,
        state.y_metric.label(),
        FontId::proportional(11.0),
        if dark { Color32::from_rgb(147, 197, 253) } else { Color32::from_rgb(30, 64, 175) },
    );
    if let Some(sr) = sub_rect {
        let sub_title = match state.sub_mode {
            SubPlotMode::DeviationPct => "Dev %".to_string(),
            SubPlotMode::ResidualPctMax => "Res %Mmax".to_string(),
            SubPlotMode::LocalSlope => format!("dY/dX [/{}]", state.x_unit.label()),
        };
        painter.text(
            Pos2::new(full_rect.left() + 8.0, sr.top() + 2.0),
            Align2::LEFT_TOP,
            sub_title,
            FontId::proportional(10.5),
            if dark { Color32::from_rgb(148, 163, 184) } else { Color32::from_rgb(71, 85, 105) },
        );
    }

    let badge_text = state.x_unit.indicator_badge();
    let (badge_fg, badge_bg) = match state.x_unit {
        XUnit::MicroTesla => (
            Color32::from_rgb(56, 189, 248),
            if dark {
                Color32::from_rgba_unmultiplied(15, 23, 42, 225)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 230)
            },
        ),
        XUnit::MilliTesla => (
            Color32::from_rgb(245, 158, 11),
            if dark {
                Color32::from_rgba_unmultiplied(15, 23, 42, 225)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 230)
            },
        ),
        XUnit::Step => (
            Color32::from_rgb(167, 139, 250),
            if dark {
                Color32::from_rgba_unmultiplied(15, 23, 42, 225)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 230)
            },
        ),
    };
    let badge_font = FontId::proportional(11.5);
    let galley = painter.layout_no_wrap(badge_text.to_string(), badge_font, badge_fg);
    let badge_size = galley.size() + Vec2::new(16.0, 8.0);
    let badge_rect = Rect::from_min_size(
        Pos2::new(main_rect.right() - badge_size.x - 10.0, main_rect.top() + 10.0),
        badge_size,
    );
    if badge_rect.left() > full_rect.left() + 152.0 {
        painter.rect_filled(badge_rect, 5.0, badge_bg);
        painter.rect_stroke(badge_rect, 5.0, Stroke::new(1.2, badge_fg), StrokeKind::Inside);
        painter.galley(badge_rect.min + Vec2::new(8.0, 4.0), galley, badge_fg);
    }

    if !legend_items.is_empty() && (legend_items.len() > 1 || main_rect.width() > 430.0) {
        let row_h = 16.0_f32;
        let max_rows = legend_items.len().min(8);
        let leg_w = 155.0_f32;
        let leg_h = (max_rows as f32) * row_h + 10.0;
        let leg_rect = Rect::from_min_size(
            Pos2::new(main_rect.left() + 10.0, main_rect.top() + 10.0),
            Vec2::new(leg_w, leg_h),
        );
        painter.rect_filled(
            leg_rect,
            5.0,
            if dark {
                Color32::from_rgba_unmultiplied(18, 21, 26, 215)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 235)
            },
        );
        painter.rect_stroke(
            leg_rect,
            5.0,
            Stroke::new(
                1.0,
                if dark { Color32::from_rgb(43, 49, 60) } else { Color32::from_rgb(203, 213, 225) },
            ),
            StrokeKind::Inside,
        );
        for (idx, (name, col)) in legend_items.iter().take(max_rows).enumerate() {
            let y = leg_rect.top() + 13.0 + (idx as f32) * row_h;
            painter.line_segment(
                [Pos2::new(leg_rect.left() + 8.0, y), Pos2::new(leg_rect.left() + 24.0, y)],
                Stroke::new(2.2, *col),
            );
            painter.circle_filled(Pos2::new(leg_rect.left() + 16.0, y), 3.0, *col);
            painter.text(
                Pos2::new(leg_rect.left() + 30.0, y),
                Align2::LEFT_CENTER,
                name,
                FontId::proportional(11.0),
                if dark { Color32::from_rgb(229, 231, 235) } else { Color32::from_rgb(31, 41, 55) },
            );
        }
    }

    let alt_held = ui.input(|i| i.modifiers.alt);
    if alt_held {
        if let Some(hover_pos) = response.hover_pos() {
            if main_rect.contains(hover_pos) || sub_rect.is_some_and(|sr| sr.contains(hover_pos)) {
                let (sx_cur, _) = from_screen(
                    main_rect,
                    hover_pos,
                    bounds.x_min,
                    bounds.x_max,
                    bounds.y_min,
                    bounds.y_max,
                );
                let x_data = inverse_scale(sx_cur, x_mode);
                let cross_col = Color32::from_rgba_unmultiplied(56, 189, 248, 235);
                painter.line_segment(
                    [
                        Pos2::new(hover_pos.x, main_rect.top()),
                        Pos2::new(hover_pos.x, main_rect.bottom()),
                    ],
                    Stroke::new(1.4, cross_col),
                );
                if let Some(sr) = sub_rect {
                    painter.line_segment(
                        [Pos2::new(hover_pos.x, sr.top()), Pos2::new(hover_pos.x, sr.bottom())],
                        Stroke::new(1.4, cross_col),
                    );
                }

                let mut interp_line = String::new();
                if let Some(act) = specimens.iter().find(|s| s.is_active) {
                    if let Some(yi) = interp_y(&act.x, &act.y, x_data) {
                        interp_line = format!("\n{}: {}", act.name, fmt_sci(yi));
                    }
                }
                let readout = format!("X = {:.2} {}{}", x_data, state.x_unit.label(), interp_line);
                out.alt_status_text = format!(
                    "Alt Cursor: X = {:.3} {}{}",
                    x_data,
                    state.x_unit.label(),
                    interp_line.replace('\n', " | ")
                );

                let font = FontId::proportional(11.5);
                let fg = Color32::from_rgb(248, 250, 252);
                let g = painter.layout_no_wrap(readout, font, fg);
                let bsize = g.size() + Vec2::new(14.0, 10.0);
                let place_left = hover_pos.x > main_rect.left() + main_rect.width() * 0.72;
                let bx = if place_left {
                    hover_pos.x - bsize.x - 10.0
                } else {
                    hover_pos.x + 10.0
                };
                let by = hover_pos
                    .y
                    .clamp(main_rect.top() + 8.0, main_rect.bottom() - bsize.y - 8.0);
                let r = Rect::from_min_size(Pos2::new(bx, by), bsize);
                painter.rect_filled(r, 5.0, Color32::from_rgba_unmultiplied(15, 23, 42, 235));
                painter.rect_stroke(r, 5.0, Stroke::new(1.2, cross_col), StrokeKind::Inside);
                painter.galley(r.min + Vec2::new(7.0, 5.0), g, fg);
            }
        }
    }

    out
}

fn interp_y(xs: &[f64], ys: &[f64], x: f64) -> Option<f64> {
    if xs.len() < 2 || ys.len() != xs.len() {
        return None;
    }
    if x < xs[0] || x > xs[xs.len() - 1] {
        return None;
    }
    for i in 1..xs.len() {
        if x <= xs[i] {
            let dx = xs[i] - xs[i - 1];
            if dx.abs() <= 1e-12 {
                return Some(ys[i]);
            }
            let t = (x - xs[i - 1]) / dx;
            return Some(ys[i - 1] + t * (ys[i] - ys[i - 1]));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_specimen(x: Vec<f64>, y: Vec<f64>, y_pred: Vec<f64>) -> PlottedSpecimen {
        PlottedSpecimen {
            name: "test".into(),
            color: Color32::WHITE,
            is_active: true,
            step_indices: (0..x.len()).collect(),
            x,
            y,
            err_y: Vec::new(),
            is_acquisition: true,
            mode: EffectiveMode::DcLinearity,
            y_pred,
            dev_pct: Vec::new(),
            res_pct_max: Vec::new(),
            local_slopes: Vec::new(),
            slope: 1.0,
            last_linear_x: None,
            rollover_xy: None,
            sat_idx: None,
            sat_target_y: None,
        }
    }

    #[test]
    fn scale_roundtrip_linear_log10_and_symlog() {
        assert!(forward_scale(0.0, ScaleMode::Log10).is_none());
        assert!(forward_scale(-1.0, ScaleMode::Log10).is_none());
        assert!(forward_scale(f64::NAN, ScaleMode::Linear).is_none());
        assert!(forward_scale(f64::INFINITY, ScaleMode::Linear).is_none());

        for v in [-250.0, -85.0, 0.0, 3.5, 250.0] {
            let s = forward_scale(v, ScaleMode::Linear).unwrap();
            assert!((inverse_scale(s, ScaleMode::Linear) - v).abs() < 1e-9);
        }
        for v in [1.0, 10.0, 100.0, 250.0] {
            let s = forward_scale(v, ScaleMode::Log10).unwrap();
            assert!((inverse_scale(s, ScaleMode::Log10) - v).abs() < 1e-9);
        }
        let symlog = ScaleMode::Symlog { linthresh: 10.0 };
        for v in [-250.0, -85.0, -9.9, 0.0, 9.9, 250.0] {
            let s = forward_scale(v, symlog).unwrap();
            assert!((inverse_scale(s, symlog) - v).abs() < 1e-9);
        }
    }

    #[test]
    fn nice_ticks_covers_range_and_handles_zero_span() {
        let ticks = nice_ticks(0.0, 100.0, 5);
        assert!(ticks.len() >= 2);
        assert!(ticks.windows(2).all(|w| w[1] > w[0]));

        let neg_ticks = nice_ticks(-50.0, 50.0, 4);
        assert!(neg_ticks.windows(2).all(|w| w[1] > w[0]));

        assert_eq!(nice_ticks(42.0, 42.0, 5), vec![42.0]);
    }

    #[test]
    fn compute_auto_bounds_empty_and_active_linear_fit() {
        let state = PlotState::default();
        let vb = compute_auto_bounds(&[], &state);
        assert!(vb.x_max > vb.x_min);
        assert!(vb.y_max > vb.y_min);
        assert!(vb.sub_y_min < 0.0 && vb.sub_y_max > 0.0);
        assert!((vb.sub_y_min + vb.sub_y_max).abs() < 1e-9);

        let spec = make_specimen(vec![0.0, 100.0], vec![0.0, 1.0], vec![0.0, 5.0]);
        let vb_fit = compute_auto_bounds(&[spec], &state);
        assert!(vb_fit.y_max > 5.0, "expected linear-fit y_pred=5.0 inside y bounds: {vb_fit:?}");
    }

    #[test]
    fn fullscreen_plot_uses_deferred_viewport_and_docks_on_ctrl_shift_space_and_escape() {
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        let spec = make_specimen(vec![0.0, 50.0, 100.0], vec![0.0, 0.5, 1.0], vec![0.0, 0.5, 1.0]);

        for (key, mods) in [
            (egui::Key::Space, egui::Modifiers::CTRL | egui::Modifiers::SHIFT),
            (egui::Key::Escape, egui::Modifiers::NONE),
        ] {
            let mut state = PlotState { fullscreen: true, ..Default::default() };
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1200.0, 800.0))),
                    time: Some(0.1),
                    ..Default::default()
                },
                |ui| {
                    render_plot(ui, std::slice::from_ref(&spec), &mut state);
                },
            );
            out.textures_delta.clear();
            let (vid, cb) = out
                .viewport_output
                .iter()
                .find_map(|(id, v)| v.viewport_ui_cb.clone().map(|cb| (*id, cb)))
                .expect("fullscreen plot must register a deferred viewport");
            let mut child_out = ctx.run_ui(
                egui::RawInput {
                    viewport_id: vid,
                    viewports: [
                        (egui::ViewportId::ROOT, egui::ViewportInfo::default()),
                        (vid, egui::ViewportInfo::default()),
                    ]
                    .into_iter()
                    .collect(),
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1200.0, 800.0))),
                    time: Some(0.2),
                    events: vec![egui::Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed: true,
                        repeat: false,
                        modifiers: mods,
                    }],
                    ..Default::default()
                },
                |ui| cb(ui),
            );
            child_out.textures_delta.clear();
            assert!(
                child_out.viewport_output.get(&vid).is_some_and(|v| v.commands.contains(&egui::ViewportCommand::Visible(false))),
                "fullscreen viewport must hide immediately on {key:?}"
            );
            assert!(
                child_out.viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|v| v.commands.contains(&egui::ViewportCommand::Focus)),
                "ROOT must be focused when docking fullscreen plot on {key:?}"
            );
            #[cfg(target_os = "linux")]
            assert!(
                child_out.viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|v| {
                    v.commands.contains(&egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Critical))
                }),
                "ROOT must request attention (xdg_activation_v1) on Linux when docking fullscreen plot on {key:?}"
            );
            let mut next_out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1200.0, 800.0))),
                    time: Some(0.3),
                    ..Default::default()
                },
                |ui| {
                    render_plot(ui, std::slice::from_ref(&spec), &mut state);
                },
            );
            next_out.textures_delta.clear();
            assert!(!state.fullscreen, "fullscreen must clear on next ROOT frame after {key:?}");
        }
    }
}
