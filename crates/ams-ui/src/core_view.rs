//! The core viewer: the cube photos of a drill core on the layout of the AMS dashboard's cube map
//! (`hyperspectral_dashboard_row_dependancy.py`: `_cube_layout`, `_cube_y`, `cube_photo_mosaic`). The cubes sit by slice
//! along the core, the rows follow the letters (A at the bottom), and a slice cut with fewer cubes can be centred on the
//! core axis. Everything is kept in memory: the photos are decoded into textures, no file is written.

use crate::util::SafeClamp;
use crate::plots::{band, label_box, paint_band, PlotOut, Theme};
use ams_core::core::slice_of;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, TextureHandle, Ui, Vec2};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

/// Gap between two cubes, as a fraction of a cube (`CUBE_GAP` of the dashboard).
const CUBE_GAP: f32 = 0.16;

/// The slices centred on the core axis read from the dashboard notebook (`CUBE_POSITIONS`), by specimen id.
static DASH_CENTRED: std::sync::Mutex<Vec<(String, Vec<u32>)>> = std::sync::Mutex::new(Vec::new());

/// Remembers the dashboard's `CUBE_POSITIONS` (called when the cubes are laid out; an empty list keeps the old one).
pub fn set_dashboard_positions(list: Vec<(String, Vec<u32>)>) {
    if !list.is_empty() {
        if let Ok(mut g) = DASH_CENTRED.lock() {
            *g = list;
        }
    }
}

/// The three digits that end a specimen id (`ER26PB002` and `DC26AB002` are the same specimen, named before and after).
fn spec_number(id: &str) -> Option<&str> {
    let digits = id.len().checked_sub(3).filter(|_| id.is_char_boundary(id.len().saturating_sub(3)))?;
    Some(&id[digits..]).filter(|d| d.chars().all(|c| c.is_ascii_digit()))
}

/// Slices that are centred on the core axis, per specimen (`CUBE_POSITIONS` of the dashboard notebook, read from it
/// when it is found; else the values below): a slice with fewer cubes than the usual layout. A specimen is found by its
/// id, whichever name it has (`ER26PB002` or `DC26AB002`).
pub fn centred_slices(specimen: &str) -> Vec<u32> {
    if let Ok(g) = DASH_CENTRED.lock() {
        let hit = g.iter().find(|(k, _)| k.eq_ignore_ascii_case(specimen)).or_else(|| g.iter().find(|(k, _)| spec_number(k).is_some() && spec_number(k) == spec_number(specimen)));
        if let Some((_, v)) = hit {
            return v.clone();
        }
    }
    match spec_number(specimen) {
        Some("002") => vec![0, 1, 2, 3, 4, 5, 24],
        Some("012") => vec![0, 1, 75, 76, 77],
        _ => vec![],
    }
}

/// Single cubes that lie turned in the tray photo, in degrees anticlockwise (`CUBE_PHOTO_ROTATE` of the dashboard).
pub fn photo_turn(specimen: &str, letter: char, slice: u32) -> i32 {
    match (specimen, letter, slice) {
        ("DC26AB013", 'C', 1) => 180,
        _ => 0,
    }
}

/// One cube on the core: where it sits, the records of the open file it belongs to and its photo.
#[derive(Clone, Debug)]
pub struct Cube {
    pub slice: u32,
    pub letter: char,
    /// Row position (0 = the A row; the cube centre is `y + 0.5`).
    pub y: f32,
    /// Indices of the records of the open file with this name (empty for a cube that has a photo only).
    pub recs: Vec<usize>,
    pub photo: Option<PathBuf>,
}

impl Cube {
    pub fn name(&self) -> String {
        format!("{}{}", self.letter, self.slice)
    }
}

/// The cubes of the layout: `names` are the record names of the open file, `photos` the crops found.
/// A cube is every (slice, letter) of the records plus every crop inside the slice range of the records (the physical
/// layout also needs the cubes that were not measured).
pub fn build(specimen: &str, names: &[String], photos: &BTreeMap<(u32, char), PathBuf>) -> Vec<Cube> {
    let mut recs: BTreeMap<(u32, char), Vec<usize>> = BTreeMap::new();
    for (i, n) in names.iter().enumerate() {
        if let Some(sl) = slice_of(n) {
            let l = n.trim().chars().next().unwrap_or('A');
            recs.entry((sl, l)).or_default().push(i);
        }
    }
    let (lo, hi) = match (recs.keys().map(|k| k.0).min(), recs.keys().map(|k| k.0).max()) {
        (Some(a), Some(b)) => (a, b),
        _ => (photos.keys().map(|k| k.0).min().unwrap_or(0), photos.keys().map(|k| k.0).max().unwrap_or(0)),
    };
    let mut keys: HashSet<(u32, char)> = recs.keys().copied().collect();
    keys.extend(photos.keys().filter(|k| k.0 >= lo && k.0 <= hi).copied());
    let mut keys: Vec<(u32, char)> = keys.into_iter().collect();
    keys.sort();
    let ys = layout_rows(&keys, &centred_slices(specimen));
    keys.iter()
        .zip(ys)
        .map(|(&(slice, letter), y)| Cube { slice, letter, y, recs: recs.get(&(slice, letter)).cloned().unwrap_or_default(), photo: photos.get(&(slice, letter)).cloned() })
        .collect()
}

/// `_cube_layout` + `_cube_y` of the dashboard: the row of every cube.
/// The usual A-C layout of the specimen (the most common letter set per slice) gets the first rows and its middle is
/// the core axis; other A-C letters follow, then D.
pub fn layout_rows(cubes: &[(u32, char)], centred: &[u32]) -> Vec<f32> {
    let letters: Vec<char> = "ABCD".chars().filter(|l| cubes.iter().any(|c| c.1 == *l)).collect();
    if letters.is_empty() {
        return vec![0.0; cubes.len()];
    }
    let mut per: BTreeMap<u32, String> = BTreeMap::new();
    for (sl, lt) in cubes {
        if matches!(lt, 'A'..='C') {
            per.entry(*sl).or_default().push(*lt);
        }
    }
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for v in per.values() {
        let mut c: Vec<char> = v.chars().collect();
        c.sort();
        *counts.entry(c.into_iter().collect()).or_default() += 1;
    }
    // the most common set, the smallest one when tied (like pandas' mode)
    let dominant: Vec<char> = counts.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map(|(k, _)| k.chars().collect()).unwrap_or_else(|| letters.iter().copied().filter(|l| *l != 'D').collect());
    let mut order: Vec<char> = dominant.clone();
    order.extend(letters.iter().copied().filter(|l| !dominant.contains(l) && *l != 'D'));
    if letters.contains(&'D') {
        order.push('D');
    }
    let row_of = |l: char| order.iter().position(|o| *o == l).unwrap_or(0) as f32;
    let axis = match (dominant.first(), dominant.last()) {
        (Some(a), Some(b)) => (row_of(*a) + row_of(*b)) / 2.0,
        _ => 0.0,
    };
    let mut at: BTreeMap<u32, Vec<char>> = BTreeMap::new();
    for (sl, lt) in cubes {
        at.entry(*sl).or_default().push(*lt);
    }
    cubes
        .iter()
        .map(|(sl, lt)| {
            if centred.contains(sl) && *lt != 'D' {
                let mut here: Vec<char> = at[sl].iter().copied().filter(|l| *l != 'D').collect();
                here.sort();
                let k = here.iter().position(|l| l == lt).unwrap_or(0) as f32;
                axis + k - (here.len() as f32 - 1.0) / 2.0
            } else {
                row_of(*lt)
            }
        })
        .collect()
}

/// Pan and zoom of the viewer (Ctrl + scroll zooms about the pointer, scroll or middle-drag pans, Esc resets).
#[derive(Clone, Copy, PartialEq)]
pub struct View {
    pub zoom: f32,
    pub off: Vec2,
}

impl Default for View {
    fn default() -> Self {
        View { zoom: 1.0, off: Vec2::ZERO }
    }
}

impl View {
    pub const MAX: f32 = 40.0;
    pub fn is_zoomed(&self) -> bool {
        self.zoom > 1.0001 || self.off.length() > 0.5
    }
    pub fn reset(&mut self) {
        *self = View::default();
    }
}

/// Zooms and pans so that `area` (screen coordinates, as drawn at the current zoom and offset) fills the pane, with a
/// margin of 30 % of its size plus one cube around it, so a small area does not zoom in too far.
fn zoom_to_area(view: &mut View, area: Rect, inner: Rect, u: f32) {
    let wide = area.expand2(Vec2::new(0.3 * area.width() + u, 0.3 * area.height() + u));
    let k = (inner.width() / wide.width()).min(inner.height() / wide.height());
    let new = (view.zoom * k).clamp(1.0, View::MAX);
    let k = new / view.zoom;
    let centre = inner.center() + view.off;
    // the middle of the area goes to the middle of the pane
    view.off = -(wide.center() - centre) * k;
    view.zoom = new;
}

/// What the cubes show instead of the photos: a hyperspectral parameter (the colours of the faces of every cube, its scale and
/// how the dashboard draws the cubes).
pub struct HyperDraw<'a> {
    pub faces: &'a HashMap<(u32, char), crate::hyper::Faces>,
    pub row: &'a crate::hyper::RowDef,
    pub look: &'a crate::hyper::Look,
}

/// One cube's AMS direction data for the 4 direction layers (bird's-eye K1/K3 and geographic K1/K3).
#[derive(Clone, Debug)]
pub struct DirCube {
    /// Deviation of the reference axis (K1 or K3) from the background mean, degrees 0..90 (NaN if undefined).
    pub dev: f64,
    /// Principal axis (dec, inc) in degrees for [K1, K2, K3] in the layer's frame.
    pub dec_inc: [(f64, f64); 3],
    /// Whether [K1, K2, K3] pass their F-tests (overall F + F12/F23).
    pub resolved: [bool; 3],
    /// Optional great-circle points in unit-net coordinates for geographic vein planes.
    pub planes: Vec<Vec<(f32, f32)>>,
}

/// Layer data for the 4 extra direction layers (`cm_dir_spec_bev`, `cm_dir_spec_bev_k3`, `cm_dir_geo`, `cm_dir_geo_k3`).
pub struct DirDraw {
    pub label: String,
    pub is_k3: bool,
    pub d_scale: f32,
    pub mean_dec_inc: Option<(f64, f64)>,
    pub cubes: HashMap<(u32, char), DirCube>,
}

/// Rock magnetic parameter colouring for the core viewer (value and colour per cube).
pub struct ParamDraw {
    pub label: String,
    pub lo: f64,
    pub hi: f64,
    pub palette: u8,
    pub d_scale: f32,
    pub cubes: HashMap<(u32, char), (f64, Color32)>,
}

fn fmt_param_val(v: f64) -> String {
    if !v.is_finite() {
        return "-".into();
    }
    if v != 0.0 && (v.abs() < 0.01 || v.abs() >= 10000.0) {
        format!("{v:.2E}")
    } else {
        format!("{v:.3}").trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn paint_param_cube(p: &egui::Painter, r: Rect, entry: Option<&(f64, Color32)>, th: &Theme) {
    let fill = match entry {
        Some(&(_, col)) => col,
        None => if th.dark { Color32::from_gray(50) } else { Color32::from_gray(232) },
    };
    p.rect_filled(r, 0.0, fill);
    p.rect_stroke(r, 0.0, Stroke::new(0.4, Color32::from_gray(120)), egui::StrokeKind::Inside);
}

/// Specimen frame re-viewed like the core photo (`BEV_RIGHT = +z`, `BEV_UP = -x`, `BEV_IN = +y`).
pub fn specimen_bev(dec: f64, inc: f64) -> (f64, f64) {
    let (d, i) = (dec.to_radians(), inc.to_radians());
    let (vx, vy, vz) = (i.cos() * d.cos(), i.cos() * d.sin(), i.sin());
    let (mut n2, mut e2, mut d2) = (-vx, vz, vy);
    if d2 < -1e-9 {
        n2 = -n2;
        e2 = -e2;
        d2 = -d2;
    }
    (e2.atan2(n2).to_degrees().rem_euclid(360.0), d2.clamp(0.0, 1.0).asin().to_degrees())
}

fn dir_fill(dev: f64, is_k3: bool, resolved: bool) -> Color32 {
    if !dev.is_finite() {
        return Color32::from_gray(225);
    }
    let t = 0.05 + 0.95 * (dev / 90.0).clamp(0.0, 1.0);
    let g = if is_k3 { colorous::PURPLE_BLUE } else { colorous::YELLOW_ORANGE_BROWN };
    let c = g.eval_continuous(t);
    let a = if resolved { 255 } else { 72 };
    Color32::from_rgba_unmultiplied(c.r, c.g, c.b, a)
}

fn paint_dir_cube(p: &egui::Painter, r: Rect, dc: Option<&DirCube>, dir: &DirDraw, th: &Theme) {
    let Some(dc) = dc else {
        p.rect_filled(r, 0.0, if th.dark { Color32::from_gray(50) } else { Color32::from_gray(232) });
        p.rect_stroke(r, 0.0, Stroke::new(0.4, Color32::from_gray(120)), egui::StrokeKind::Inside);
        return;
    };
    let ref_idx = if dir.is_k3 { 2 } else { 0 };
    let ref_ok = dc.resolved[ref_idx];
    p.rect_filled(r, 0.0, dir_fill(dc.dev, dir.is_k3, ref_ok));
    let outline = if ref_ok { Color32::from_gray(85) } else { Color32::from_rgb(205, 55, 55) };
    p.rect_stroke(r, 0.0, Stroke::new(if ref_ok { 0.5 } else { 0.9 }, outline), egui::StrokeKind::Inside);

    let rad = 0.40 * r.width().min(r.height());
    if rad < 3.0 {
        return;
    }
    let ctr = r.center();
    p.circle_filled(ctr, rad, Color32::from_rgba_unmultiplied(255, 255, 255, 230));
    p.circle_stroke(ctr, rad, Stroke::new(0.5, Color32::BLACK));

    for gc in &dc.planes {
        if gc.len() >= 2 {
            let pts: Vec<Pos2> = gc.iter().map(|&(gx, gy)| Pos2::new(ctr.x + gx * rad, ctr.y - gy * rad)).collect();
            p.add(egui::Shape::line(pts, Stroke::new(0.6, Color32::from_rgba_unmultiplied(60, 60, 60, 95))));
        }
    }

    // Deviation arrow from reference mean to cube axis
    if ref_ok && dc.dev.is_finite() && dc.dev > 0.0 {
        if let Some((md, mi)) = dir.mean_dec_inc {
            let (ad, ai) = dc.dec_inc[ref_idx];
            if ad.is_finite() && ai.is_finite() {
                let to_v = |d: f64, i: f64| {
                    let (dr, ir) = (d.to_radians(), i.to_radians());
                    [ir.cos() * dr.sin(), ir.cos() * dr.cos(), ir.sin()]
                };
                let vm = to_v(md, mi);
                let va = to_v(ad, ai);
                let dot = vm[0] * va[0] + vm[1] * va[1] + vm[2] * va[2];
                let ms = if dot >= 0.0 { vm } else { [-vm[0], -vm[1], -vm[2]] };
                let minc = ms[2].clamp(-1.0, 1.0).asin().to_degrees();
                let r0 = (2.0_f64).sqrt() * ((90.0 - minc) * 0.5).to_radians().sin();
                let rm = r0.min(1.0);
                let mdec = ms[0].atan2(ms[1]);
                let (sx, sy) = (rm * mdec.sin(), rm * mdec.cos());
                let (ex, ey) = ams_core::density::project(ad, ai);
                let len = (ex - sx).hypot(ey - sy);
                let gap = 1.2 * (0.085 / 0.40);
                if len > gap * 1.2 {
                    let alpha = (0.35 * (dc.dev / 90.0).min(1.0) * 255.0).round() as u8;
                    let col = Color32::from_rgba_unmultiplied(0, 0, 0, alpha.max(25));
                    let pts: Vec<Pos2> = if dir.is_k3 {
                        let r1 = ex.hypot(ey);
                        let th1 = ex.atan2(ey);
                        let dth = (th1 - mdec + std::f64::consts::PI).rem_euclid(2.0 * std::f64::consts::PI) - std::f64::consts::PI;
                        (0..32)
                            .filter_map(|k| {
                                let t = k as f64 / 31.0;
                                let rr = (r0 + t * (r1 - r0)).min(1.0);
                                let th = mdec + t * dth;
                                let (px, py) = (rr * th.sin(), rr * th.cos());
                                ((px - ex).hypot(py - ey) > gap).then(|| Pos2::new(ctr.x + px as f32 * rad, ctr.y - py as f32 * rad))
                            })
                            .collect()
                    } else {
                        let f = (len - gap) / len;
                        vec![
                            Pos2::new(ctr.x + sx as f32 * rad, ctr.y - sy as f32 * rad),
                            Pos2::new(ctr.x + (sx + (ex - sx) * f) as f32 * rad, ctr.y - (sy + (ey - sy) * f) as f32 * rad),
                        ]
                    };
                    if pts.len() >= 2 {
                        p.add(egui::Shape::line(pts, Stroke::new(0.8, col)));
                    }
                }
            }
        }
    }

    let a = (0.085 * r.width().min(r.height())).max(1.5);
    // K3 (blue circle), K2 (green triangle), K1 (red square, on top)
    for kax in [2usize, 1, 0] {
        let (dec, inc) = dc.dec_inc[kax];
        if !(dec.is_finite() && inc.is_finite()) {
            continue;
        }
        let (px, py) = ams_core::density::project(dec, inc);
        let pos = Pos2::new(ctr.x + px as f32 * rad, ctr.y - py as f32 * rad);
        let alpha = if dc.resolved[kax] { 255 } else { 64 };
        match kax {
            0 => {
                p.rect_filled(Rect::from_center_size(pos, Vec2::splat(2.0 * a)), 0.0, Color32::from_rgba_unmultiplied(210, 35, 35, alpha));
            }
            1 => {
                let tri = vec![
                    Pos2::new(pos.x - a, pos.y + a),
                    Pos2::new(pos.x + a, pos.y + a),
                    Pos2::new(pos.x, pos.y - a),
                ];
                p.add(egui::Shape::convex_polygon(tri, Color32::from_rgba_unmultiplied(30, 155, 50, alpha), Stroke::NONE));
            }
            _ => {
                p.circle_filled(pos, a * 0.9, Color32::from_rgba_unmultiplied(35, 80, 210, alpha));
            }
        }
    }
}

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

fn face_text(f: &crate::hyper::Face) -> String {
    match f {
        crate::hyper::Face::Value(v, _) => format!("{v:.3}"),
        crate::hyper::Face::NoTrough => "no trough".into(),
        crate::hyper::Face::NotMeasured => "-".into(),
    }
}

/// A cube drawn like the dashboard's cube map: the bottom face as the fill and the faces BK (right), FRONT (left), L
/// (bottom) and R (top) as strips along the edges; grey where a face was measured without a trough, white where it was not
/// measured.
fn paint_faces(p: &egui::Painter, r: Rect, faces: Option<&crate::hyper::Faces>, look: &crate::hyper::Look) {
    use crate::hyper::Face;
    let colour = |f: &Face| match f {
        Face::Value(_, c) => Some(rgb(*c)),
        Face::NoTrough => Some(rgb(look.no_trough)),
        Face::NotMeasured => None,
    };
    let none = [Face::NotMeasured; 5];
    let f = faces.unwrap_or(&none);
    p.rect_filled(r, 0.0, colour(&f[0]).unwrap_or(rgb(look.not_measured)));
    let (ex, ey) = (r.width() * look.edge, r.height() * look.edge);
    let strips = [
        (1, Rect::from_min_max(Pos2::new(r.max.x - ex, r.min.y), r.max)),
        (2, Rect::from_min_max(r.min, Pos2::new(r.min.x + ex, r.max.y))),
        (3, Rect::from_min_max(Pos2::new(r.min.x, r.max.y - ey), r.max)),
        (4, Rect::from_min_max(r.min, Pos2::new(r.max.x, r.min.y + ey))),
    ];
    for (k, sr) in strips {
        if let Some(c) = colour(&f[k]) {
            p.rect_filled(sr, 0.0, c);
        }
    }
    p.rect_stroke(r, 0.0, Stroke::new(0.6, rgb(look.outline)), egui::StrokeKind::Inside);
}

/// The vertical offset of the cubes from the middle of the pane, kept so that a gap never shows at one edge while the
/// other edge cuts cubes off: the cubes stay centred while they fit, and when they are taller than the pane (zoomed in)
/// they may overhang by no more than they really do. Shrinking the pane therefore takes the free space away first and only
/// then starts to hide cubes. (Sideways the old, looser limit stays.)
fn clamp_off_y(off_y: f32, content_h: f32, pane_h: f32) -> f32 {
    let room = ((content_h - pane_h) / 2.0).max(0.0);
    off_y.clamp_safe(-room, room)
}

/// Draws the viewer inside `rect` and returns what the pointer did (click, rubber band, hover text).
/// The cubes (indices into `cubes`) that `draw` would show in `rect` with `view`, and the side of one cube in points.
/// Same maths as `draw` (the export decodes just these photos, at the size they are drawn at).
pub fn cubes_in_view(rect: Rect, cubes: &[Cube], view: &View) -> (f32, Vec<usize>) {
    if cubes.is_empty() {
        return (0.0, vec![]);
    }
    let (smin, smax) = (cubes.iter().map(|c| c.slice).min().unwrap_or(0), cubes.iter().map(|c| c.slice).max().unwrap_or(0));
    let (ylo, yhi) = (cubes.iter().map(|c| c.y).fold(f32::MAX, f32::min), cubes.iter().map(|c| c.y).fold(f32::MIN, f32::max) + 1.0);
    let (n_sl, rows) = ((smax - smin + 1) as f32, yhi - ylo);
    let inner = Rect::from_min_max(Pos2::new(rect.min.x + 22.0, rect.min.y + 4.0), Pos2::new(rect.max.x - 4.0, rect.max.y - 16.0));
    let base = (inner.width() / n_sl).min(inner.height() / rows).max(3.0);
    let u = base * view.zoom;
    let (cw, ch) = (n_sl * u, rows * u);
    let mut off = view.off;
    off.x = off.x.clamp_safe(-(cw / 2.0 + inner.width() / 2.0 - 20.0), cw / 2.0 + inner.width() / 2.0 - 20.0);
    off.y = clamp_off_y(off.y, ch, inner.height());
    let (x0, y0) = (inner.center().x + off.x - cw / 2.0, inner.center().y + off.y - ch / 2.0);
    let side = u * (1.0 - CUBE_GAP);
    let seen = cubes
        .iter()
        .enumerate()
        .filter(|(_, c)| Rect::from_center_size(Pos2::new(x0 + (c.slice - smin) as f32 * u + u / 2.0, y0 + (yhi - c.y - 0.5) * u), Vec2::splat(side)).intersects(inner))
        .map(|(i, _)| i)
        .collect();
    (side, seen)
}

/// `textures` hold the decoded photos; `selected` / `active` are per record of the open file.
pub fn draw(ui: &mut Ui, rect: Rect, cubes: &[Cube], textures: &HashMap<(u32, char), TextureHandle>, selected: &[bool], active: &[bool], view: &mut View, th: &Theme, specimen: &str, hy: Option<&HyperDraw>, dir: Option<&DirDraw>, param: Option<&ParamDraw>) -> PlotOut {
    let pa = ui.painter_at(rect);
    pa.rect_filled(rect, 2.0, th.canvas());
    let mut out = PlotOut::default();
    if cubes.is_empty() {
        pa.text(rect.center(), Align2::CENTER_CENTER, "No cubes to show", FontId::proportional(13.0), th.faint());
        return out;
    }
    let (smin, smax) = (cubes.iter().map(|c| c.slice).min().unwrap_or(0), cubes.iter().map(|c| c.slice).max().unwrap_or(0));
    let (ylo, yhi) = (cubes.iter().map(|c| c.y).fold(f32::MAX, f32::min), cubes.iter().map(|c| c.y).fold(f32::MIN, f32::max) + 1.0);
    let (n_sl, rows) = ((smax - smin + 1) as f32, yhi - ylo);
    let inner = Rect::from_min_max(Pos2::new(rect.min.x + 22.0, rect.min.y + 4.0), Pos2::new(rect.max.x - 4.0, rect.max.y - 16.0));
    let base = (inner.width() / n_sl).min(inner.height() / rows).max(3.0);

    let resp = ui.interact(rect, ui.scope_id().with("core-viewer"), Sense::click_and_drag());
    let mods = ui.input(|i| i.modifiers);
    // zoom about the pointer (Ctrl + scroll or a pinch); plain scroll pans when zoomed; middle-drag pans at any zoom level
    let hovered = resp.hovered() || ui.rect_contains_pointer(rect);
    if hovered {
        let hover_pos = resp
            .hover_pos()
            .or_else(|| ui.input(|i| i.pointer.hover_pos()))
            .filter(|p| rect.contains(*p));
        if let Some(h) = hover_pos {
            let scroll = ui.input(|i| i.smooth_scroll_delta);
            if let Some(factor) = crate::plots::ctrl_scroll_zoom_factor(ui) {
                let new = (view.zoom * factor).clamp(1.0, View::MAX);
                let k = new / view.zoom;
                let c_old = inner.center() + view.off;
                view.off = (h - (h - c_old) * k) - inner.center();
                view.zoom = new;
            } else if scroll != Vec2::ZERO && !(mods.ctrl || mods.command) && view.zoom > 1.0 {
                // scrolling moves along the core (the long direction first)
                view.off += Vec2::new(scroll.x + scroll.y, 0.0);
            }
        }
    }
    let mid_pan = resp.dragged_by(egui::PointerButton::Middle)
        || (resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.middle_down()));
    if mid_pan {
        let d = if resp.dragged_by(egui::PointerButton::Middle) {
            resp.drag_delta()
        } else {
            ui.input(|i| i.pointer.delta())
        };
        if d != Vec2::ZERO {
            view.off += d;
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    let u = base * view.zoom;
    let (cw, ch) = (n_sl * u, rows * u);
    // keep the core from being pushed out of the pane
    view.off.x = view.off.x.clamp_safe(-(cw / 2.0 + inner.width() / 2.0 - 20.0), cw / 2.0 + inner.width() / 2.0 - 20.0);
    view.off.y = clamp_off_y(view.off.y, ch, inner.height());
    let (x0, y0) = (inner.center().x + view.off.x - cw / 2.0, inner.center().y + view.off.y - ch / 2.0);
    let side = u * (1.0 - CUBE_GAP);
    let cube_rect = |c: &Cube| Rect::from_center_size(Pos2::new(x0 + (c.slice - smin) as f32 * u + u / 2.0, y0 + (yhi - c.y - 0.5) * u), Vec2::splat(side));

    let (live, done) = if resp.dragged_by(egui::PointerButton::Middle) { (None, None) } else { band(ui, &resp, "cband") };
    // Ctrl + drag an area: zoom into it (with room around it) instead of selecting
    let mut done = done;
    if let Some(b) = done {
        if mods.ctrl || mods.command {
            zoom_to_area(view, b, inner, u);
            ui.ctx().request_repaint();
            done = None;
        }
    }
    let clip = ui.painter_at(inner);
    let hover = resp.hover_pos().filter(|p| inner.contains(*p));
    let mut hot: Option<usize> = None;
    let mut picked: Vec<usize> = vec![];
    for (ci, c) in cubes.iter().enumerate() {
        let r = cube_rect(c);
        if !r.intersects(inner) {
            continue;
        }
        let sel = c.recs.iter().any(|&i| selected.get(i).copied().unwrap_or(false));
        let act = c.recs.is_empty() || c.recs.iter().any(|&i| active.get(i).copied().unwrap_or(true));
        if let Some(d) = dir {
            let k = if c.letter == 'D' { d.d_scale } else { 1.0 };
            let rr = Rect::from_center_size(r.center(), r.size() * k);
            paint_dir_cube(&clip, rr, d.cubes.get(&(c.slice, c.letter)), d, th);
        } else if let Some(pm) = param {
            let k = if c.letter == 'D' { pm.d_scale } else { 1.0 };
            let rr = Rect::from_center_size(r.center(), r.size() * k);
            paint_param_cube(&clip, rr, pm.cubes.get(&(c.slice, c.letter)), th);
        } else if let Some(h) = hy {
            // the cubes of the dashboard's cube map: a D cube smaller, about its own centre
            let k = if c.letter == 'D' { h.look.d_scale } else { 1.0 };
            let rr = Rect::from_center_size(r.center(), r.size() * k);
            paint_faces(&clip, rr, h.faces.get(&(c.slice, c.letter)), h.look);
        } else {
        match textures.get(&(c.slice, c.letter)) {
            Some(t) => {
                let tint = if act { Color32::WHITE } else { Color32::from_gray(90) };
                clip.image(t.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tint);
            }
            None => {
                // the placeholder of a photo that is loading or missing
                clip.rect_filled(r, 2.0, if th.dark { Color32::from_gray(44) } else { Color32::from_gray(228) });
                if c.photo.is_none() && side > 26.0 {
                    clip.text(r.center(), Align2::CENTER_CENTER, "no photo", FontId::proportional(10.0), th.faint());
                }
            }
        }
        }
        if !c.recs.is_empty() && side > 20.0 {
            // on colour faces the letter is dark or light as the colour needs; on a photo it is white
            let ink = if let Some(d) = dir {
                match d.cubes.get(&(c.slice, c.letter)) {
                    Some(dc) if dc.dev.is_finite() && dc.dev > 45.0 && dc.resolved[if d.is_k3 { 2 } else { 0 }] => Color32::from_rgba_unmultiplied(255, 255, 255, 220),
                    _ => Color32::from_rgba_unmultiplied(20, 20, 20, 200),
                }
            } else if let Some(pm) = param {
                match pm.cubes.get(&(c.slice, c.letter)) {
                    Some(&(_, col)) if (0.299 * col.r() as f32 + 0.587 * col.g() as f32 + 0.114 * col.b() as f32) > 150.0 => Color32::from_rgba_unmultiplied(20, 20, 20, 200),
                    None if th.dark => Color32::from_rgba_unmultiplied(255, 255, 255, 220),
                    None => Color32::from_rgba_unmultiplied(20, 20, 20, 200),
                    _ => Color32::from_rgba_unmultiplied(255, 255, 255, 220),
                }
            } else {
                match hy.and_then(|h| h.faces.get(&(c.slice, c.letter))).map(|f| &f[0]) {
                    Some(crate::hyper::Face::Value(_, col)) if (0.299 * col[0] as f32 + 0.587 * col[1] as f32 + 0.114 * col[2] as f32) > 150.0 => Color32::from_rgba_unmultiplied(20, 20, 20, 200),
                    Some(crate::hyper::Face::NoTrough) | Some(crate::hyper::Face::NotMeasured) => Color32::from_rgba_unmultiplied(20, 20, 20, 200),
                    None if hy.is_some() => Color32::from_rgba_unmultiplied(20, 20, 20, 200),
                    _ => Color32::from_rgba_unmultiplied(255, 255, 255, 220),
                }
            };
            clip.text(r.left_top() + Vec2::new(3.0, 2.0), Align2::LEFT_TOP, c.name(), FontId::proportional(9.5), ink);
        }
        if c.recs.is_empty() {
            // a cube that was cut but has no AMS record here: shown, not selectable
            clip.rect_stroke(r, 2.0, Stroke::new(1.0, th.faint()), egui::StrokeKind::Inside);
        }
        if hover.map_or(false, |h| r.contains(h)) {
            hot = Some(ci);
        }
        if let Some(b) = done {
            if !c.recs.is_empty() && b.intersects(r) {
                picked.extend(c.recs.iter().copied());
            }
        }
        if sel {
            clip.rect_stroke(r, 2.0, Stroke::new(2.8, Color32::from_rgb(255, 160, 30)), egui::StrokeKind::Outside);
        }
    }
    if let Some(ci) = hot {
        let c = &cubes[ci];
        let r = cube_rect(c);
        if !c.recs.is_empty() {
            clip.rect_stroke(r, 2.0, Stroke::new(1.6, th.accent), egui::StrokeKind::Outside);
        }
        let vals = if let Some(d) = dir {
            d.cubes.get(&(c.slice, c.letter)).map(|dc| {
                let ax = if d.is_k3 { "K3" } else { "K1" };
                let dev_s = if dc.dev.is_finite() { format!("{:.1}\u{b0}", dc.dev) } else { "-".into() };
                format!("   {ax} dev: {dev_s}   K1 {:.0}/{:.0}   K3 {:.0}/{:.0}", dc.dec_inc[0].0, dc.dec_inc[0].1, dc.dec_inc[2].0, dc.dec_inc[2].1)
            })
        } else if let Some(pm) = param {
            Some(match pm.cubes.get(&(c.slice, c.letter)) {
                Some(&(v, _)) => format!("   {}: {}", pm.label, fmt_param_val(v)),
                None => format!("   {}: undefined", pm.label),
            })
        } else {
            hy.map(|h| match h.faces.get(&(c.slice, c.letter)) {
                Some(f) => format!("   {}: bottom {}, back {}, front {}, left {}, right {} ({})", h.row.short, face_text(&f[0]), face_text(&f[1]), face_text(&f[2]), face_text(&f[3]), face_text(&f[4]), h.row.unit),
                None => format!("   {}: not measured", h.row.short),
            })
        };
        out.hover = Some(format!("{specimen}  {}{}{}", c.name(), if c.recs.is_empty() { "   (no AMS record)" } else { "" }, vals.unwrap_or_default()));
        if ui.input(|i| i.modifiers.alt) {
            label_box(&pa, rect, r.center(), format!("{}  {specimen}", c.name()), th);
        }
        if resp.clicked() && !c.recs.is_empty() {
            if mods.ctrl || mods.command {
                // Ctrl + click: the cube joins the selection or leaves it
                out.toggle = Some(c.recs.clone());
            } else if c.recs.len() == 1 {
                out.click = Some(c.recs[0]);
            } else {
                out.band = Some(c.recs.clone());
            }
        }
    }
    if let Some(l) = live {
        paint_band(ui, rect, l, th);
    }
    if done.is_some() {
        picked.sort_unstable();
        picked.dedup();
        out.band = Some(picked);
    }
    // row letters at the left, slice numbers along the bottom
    let mut seen: HashSet<(i32, char)> = HashSet::new();
    for c in cubes {
        if seen.insert(((c.y * 2.0) as i32, c.letter)) && (c.y.fract() == 0.0) && u > 6.0 {
            let r = cube_rect(c);
            if r.center().y > inner.min.y && r.center().y < inner.max.y {
                pa.text(Pos2::new(rect.min.x + 4.0, r.center().y), Align2::LEFT_CENTER, c.letter.to_string(), FontId::proportional(11.0), th.ink());
            }
        }
    }
    let step = ((30.0 / u).ceil() as u32).max(1);
    for sl in (smin..=smax).filter(|s| s % step == 0) {
        let x = x0 + (sl - smin) as f32 * u + u / 2.0;
        if x > inner.min.x && x < inner.max.x {
            pa.text(Pos2::new(x, rect.max.y - 2.0), Align2::CENTER_BOTTOM, sl.to_string(), FontId::proportional(10.0), th.faint());
        }
    }
    if let Some(d) = dir {
        let bar = Rect::from_min_size(Pos2::new(rect.min.x + 26.0, rect.min.y + 6.0), Vec2::new(110.0, 9.0));
        let steps = 28;
        for i in 0..steps {
            let x0 = bar.min.x + bar.width() * i as f32 / steps as f32;
            let c = dir_fill(90.0 * (i as f64 + 0.5) / steps as f64, d.is_k3, true);
            pa.rect_filled(Rect::from_min_max(Pos2::new(x0, bar.min.y), Pos2::new(x0 + bar.width() / steps as f32 + 0.5, bar.max.y)), 0.0, c);
        }
        pa.rect_stroke(bar, 0.0, Stroke::new(0.6, th.faint()), egui::StrokeKind::Inside);
        pa.text(Pos2::new(bar.min.x, bar.max.y + 1.0), Align2::LEFT_TOP, "0", FontId::proportional(9.5), th.ink());
        pa.text(Pos2::new(bar.max.x, bar.max.y + 1.0), Align2::RIGHT_TOP, "90\u{b0}", FontId::proportional(9.5), th.ink());
        let mean_s = d.mean_dec_inc.map(|(md, mi)| format!("  |  mean {md:.0}/{mi:.0}")).unwrap_or_default();
        pa.text(Pos2::new(bar.max.x + 8.0, bar.center().y), Align2::LEFT_CENTER, format!("{}{mean_s}", d.label), FontId::proportional(10.5), th.ink());
    } else if let Some(pm) = param {
        let bar = Rect::from_min_size(Pos2::new(rect.min.x + 26.0, rect.min.y + 6.0), Vec2::new(110.0, 9.0));
        let steps = 28;
        for i in 0..steps {
            let x0 = bar.min.x + bar.width() * i as f32 / steps as f32;
            let c = crate::plots::palette_color(pm.palette, (i as f64 + 0.5) / steps as f64);
            pa.rect_filled(Rect::from_min_max(Pos2::new(x0, bar.min.y), Pos2::new(x0 + bar.width() / steps as f32 + 0.5, bar.max.y)), 0.0, c);
        }
        pa.rect_stroke(bar, 0.0, Stroke::new(0.6, th.faint()), egui::StrokeKind::Inside);
        pa.text(Pos2::new(bar.min.x, bar.max.y + 1.0), Align2::LEFT_TOP, fmt_param_val(pm.lo), FontId::proportional(9.5), th.ink());
        pa.text(Pos2::new(bar.max.x, bar.max.y + 1.0), Align2::RIGHT_TOP, fmt_param_val(pm.hi), FontId::proportional(9.5), th.ink());
        pa.text(Pos2::new(bar.max.x + 8.0, bar.center().y), Align2::LEFT_CENTER, &pm.label, FontId::proportional(10.5), th.ink());
    } else if let Some(h) = hy {
        // the colour bar of the parameter: its short name, the scale and the unit
        let bar = Rect::from_min_size(Pos2::new(rect.min.x + 26.0, rect.min.y + 6.0), Vec2::new(110.0, 9.0));
        let steps = 28;
        for i in 0..steps {
            let x0 = bar.min.x + bar.width() * i as f32 / steps as f32;
            let c = h.row.colour_at((i as f64 + 0.5) / steps as f64);
            pa.rect_filled(Rect::from_min_max(Pos2::new(x0, bar.min.y), Pos2::new(x0 + bar.width() / steps as f32 + 0.5, bar.max.y)), 0.0, rgb(c));
        }
        pa.rect_stroke(bar, 0.0, Stroke::new(0.6, th.faint()), egui::StrokeKind::Inside);
        let t = |v: f64| if v.abs() >= 100.0 { format!("{v:.0}") } else if v.abs() >= 10.0 { format!("{v:.1}") } else { format!("{v:.2}") };
        pa.text(Pos2::new(bar.min.x - 3.0, bar.center().y), Align2::RIGHT_CENTER, "", FontId::proportional(9.0), th.faint());
        pa.text(Pos2::new(bar.min.x, bar.max.y + 1.0), Align2::LEFT_TOP, t(h.row.vmin), FontId::proportional(9.5), th.ink());
        pa.text(Pos2::new(bar.max.x, bar.max.y + 1.0), Align2::RIGHT_TOP, t(h.row.vmax), FontId::proportional(9.5), th.ink());
        pa.text(Pos2::new(bar.max.x + 8.0, bar.center().y), Align2::LEFT_CENTER, format!("{}  ({})", h.row.short, h.row.unit), FontId::proportional(10.5), th.ink());
    }
    if view.zoom > 1.0 {
        pa.text(Pos2::new(rect.max.x - 6.0, rect.min.y + 4.0), Align2::RIGHT_TOP, format!("zoom \u{d7}{:.1}   Esc resets", view.zoom), FontId::proportional(10.5), th.faint());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_centred_slices_are_found_under_either_name_of_the_specimen() {
        assert_eq!(centred_slices("ER26PB002"), vec![0, 1, 2, 3, 4, 5, 24]);
        assert_eq!(centred_slices("DC26AB002"), vec![0, 1, 2, 3, 4, 5, 24]);
        assert_eq!(centred_slices("ER26PB012"), vec![0, 1, 75, 76, 77]);
        assert!(centred_slices("ER26PB003").is_empty() && centred_slices("x").is_empty() && centred_slices("").is_empty());
    }

    #[test]
    fn rows_follow_the_usual_layout_and_d_comes_last() {
        // two A B slices, one with a D cube: A at row 0, B at row 1, D at row 2
        let cubes = [(1, 'A'), (1, 'B'), (2, 'A'), (2, 'B'), (2, 'D')];
        let y = layout_rows(&cubes, &[]);
        assert_eq!(y, vec![0.0, 1.0, 0.0, 1.0, 2.0]);
    }

    #[test]
    fn a_centred_slice_sits_on_the_core_axis() {
        // DC26AB002: 'A B C' slices; slice 0 holds two cubes and is centred (axis = row 1: the B row)
        let cubes = [(0, 'B'), (0, 'C'), (1, 'A'), (1, 'B'), (1, 'C'), (6, 'A'), (6, 'B'), (6, 'C')];
        let y = layout_rows(&cubes, &[0]);
        assert_eq!(y[2], 0.0); // A of slice 1 keeps its row
        // the two cubes of slice 0 are symmetric about the axis (row 1)
        assert!((y[0] - 0.5).abs() < 1e-6 && (y[1] - 1.5).abs() < 1e-6);
    }

    #[test]
    fn the_first_slices_of_002_are_centred_under_the_new_specimen_names_too() {
        let n = names(&["B0", "C0", "A1", "B1", "C1", "A6", "B6", "C6"]);
        for id in ["ER26PB002", "DC26AB002"] {
            let cubes = build(id, &n, &BTreeMap::new());
            let y = |name: &str| cubes.iter().find(|c| c.name() == name).unwrap().y;
            assert!((y("B0") - 0.5).abs() < 1e-6 && (y("C0") - 1.5).abs() < 1e-6, "{id}");
            assert_eq!(y("A6"), 0.0);
        }
        // another specimen is not centred
        assert_eq!(build("ER26PB003", &n, &BTreeMap::new()).iter().find(|c| c.name() == "B0").unwrap().y, 1.0);
    }

    #[test]
    fn cubes_come_from_the_records_and_the_photos_inside_their_slice_range() {
        let mut photos = BTreeMap::new();
        for k in [(1, 'A'), (1, 'B'), (2, 'A'), (9, 'A')] {
            photos.insert(k, PathBuf::from(format!("{}{}.png", k.1, k.0)));
        }
        let cubes = build("DC26AB999", &names(&["A1", "B1", "A2", "junk"]), &photos);
        // the photo of slice 9 is outside the slice range of the records (1..2): not part of the core shown
        assert_eq!(cubes.len(), 3);
        let a1 = cubes.iter().find(|c| c.name() == "A1").unwrap();
        assert_eq!(a1.recs, vec![0]);
        assert!(a1.photo.is_some());
    }

    #[test]
    fn shrinking_the_pane_takes_the_gap_away_before_any_cube_is_cut_off() {
        // a stale vertical offset (content pushed up after a zoom) must not leave a gap below while the top is cut off
        let (rows, u) = (4.0_f32, 30.0_f32);
        let ch = rows * u; // 120 px of cubes
        for pane_h in [260.0_f32, 200.0, 150.0, 121.0, 120.0, 100.0, 60.0] {
            for off in [-200.0_f32, -60.0, -10.0, 0.0, 10.0, 60.0, 200.0] {
                let o = clamp_off_y(off, ch, pane_h);
                let (top, bottom) = (pane_h / 2.0 + o - ch / 2.0, pane_h / 2.0 + o + ch / 2.0); // content edges in the pane
                if ch <= pane_h {
                    assert!(top >= -1e-3 && bottom <= pane_h + 1e-3, "fits but is cut: pane {pane_h} off {off}");
                } else {
                    assert!(top <= 1e-3 && bottom >= pane_h - 1e-3, "gap while cut: pane {pane_h} off {off}");
                }
            }
        }
        // a view that is centred already is not moved
        assert_eq!(clamp_off_y(0.0, 500.0, 100.0), 0.0);
        // and cubes_in_view agrees: a stale offset does not hide a row of a pane that has room for all of them
        let cubes: Vec<Cube> = (0..4).map(|r| Cube { slice: 1, letter: (b'A' + r as u8) as char, y: r as f32, recs: vec![], photo: None }).collect();
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(60.0, 4.0 * 12.0 + 20.0)); // inner ~ 34 x 48 -> u = 12
        let mut v = View::default();
        v.off = Vec2::new(0.0, -300.0);
        assert_eq!(cubes_in_view(rect, &cubes, &v).1.len(), 4);
    }

    #[test]
    fn ctrl_drag_zooms_into_the_area_with_room_around_it() {
        let inner = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1000.0, 200.0));
        let mut v = View::default();
        // a band of 2 x 1 cubes (cube = 20 px) in the middle: zoomed, but not by more than the margin allows
        let area = Rect::from_center_size(Pos2::new(500.0, 100.0), Vec2::new(40.0, 20.0));
        zoom_to_area(&mut v, area, inner, 20.0);
        assert!(v.zoom > 1.0 && v.zoom < 6.0, "zoom {}", v.zoom);
        // an area off to the right ends up centred: the offset moves the core left
        let mut v = View::default();
        let area = Rect::from_center_size(Pos2::new(900.0, 100.0), Vec2::new(100.0, 60.0));
        zoom_to_area(&mut v, area, inner, 20.0);
        assert!(v.off.x < -100.0);
        // the whole pane as the area does not zoom (margins make k < 1, clamped to 1)
        let mut v = View::default();
        zoom_to_area(&mut v, inner, inner, 20.0);
        assert_eq!(v.zoom, 1.0);
    }

    #[test]
    fn specimen_bev_matches_dashboard_worked_example() {
        // K1 at +z (inc 90) -> photo view right (dec 90, inc 0)
        let (d1, i1) = specimen_bev(0.0, 90.0);
        assert!((d1 - 90.0).abs() < 1e-6 && i1.abs() < 1e-6, "K1: {d1}, {i1}");
        // K2 at -y (dec 270, inc 0) -> photo view centre (inc 90)
        let (_, i2) = specimen_bev(270.0, 0.0);
        assert!((i2 - 90.0).abs() < 1e-6, "K2 inc: {i2}");
        // K3 at +x (dec 0, inc 0) -> photo view bottom (dec 180, inc 0)
        let (d3, i3) = specimen_bev(0.0, 0.0);
        assert!((d3 - 180.0).abs() < 1e-6 && i3.abs() < 1e-6, "K3: {d3}, {i3}");
    }
}
