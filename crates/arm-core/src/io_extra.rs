//! Group statistics output files and imports of other formats.
//!
//! The layouts of `.rsf`, the VGP list, the MPS and SpheriStat files are ARM Studio's own until they are checked
//! against files written by Remasoft (see docs/ORIGINAL_BEHAVIOUR.md); ARM Studio reads what it writes.

use crate::dir::*;
use crate::model::*;
use crate::orient::*;

/// One saved mean (a line of a `.rsf` Fisher statistics file).
#[derive(Debug, Clone, PartialEq)]
pub struct RsfRow {
    pub site: String,
    pub state: String,
    pub coord: String,
    pub dec: f64,
    pub inc: f64,
    pub n: usize,
    pub r: f64,
    pub k: f64,
    pub a95: f64,
    /// `Mean` (Fisher mean) or `GC` (great circle intersection, from the orientation matrix).
    pub kind: String,
}

pub const RSF_HEADER: &str = "Site       State      Coor   Dec   Inc    N        R        k    a95 Type";

pub fn rsf_line(r: &RsfRow) -> String {
    let k = if r.k.is_finite() { format!("{:8.2}", r.k) } else { "     Inf".into() };
    let a = if r.a95.is_finite() { format!("{:6.1}", r.a95) } else { "   N/A".into() };
    format!(
        "{:<10} {:<10} {:<4} {:5.1} {:5.1} {:4} {:8.3} {} {} {}",
        trunc(&r.site, 10),
        trunc(&r.state, 10),
        trunc(&r.coord, 4),
        r.dec,
        r.inc,
        r.n,
        r.r,
        k,
        a,
        r.kind
    )
}

fn trunc(s: &str, n: usize) -> String {
    let t: String = s.chars().filter(|c| !c.is_whitespace()).take(n).collect();
    if t.is_empty() {
        "-".into()
    } else {
        t
    }
}

/// Append a row to an `.rsf` file (header written when the file is new).
pub fn rsf_append(path: &std::path::Path, r: &RsfRow) -> std::io::Result<()> {
    use std::io::Write;
    let exists = path.exists() && std::fs::metadata(path).map(|m| m.len() > 0).unwrap_or(false);
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    if !exists {
        write!(f, "{RSF_HEADER}\r\n")?;
    }
    write!(f, "{}\r\n", rsf_line(r))
}

pub fn rsf_parse(text: &str) -> Vec<RsfRow> {
    let mut out = vec![];
    for l in text.lines() {
        let t: Vec<&str> = l.split_whitespace().collect();
        if t.len() < 9 || t[0] == "Site" {
            continue;
        }
        let f = |i: usize| t.get(i).and_then(|s| s.parse::<f64>().ok());
        let (Some(dec), Some(inc)) = (f(3), f(4)) else { continue };
        out.push(RsfRow {
            site: t[0].to_string(),
            state: t[1].to_string(),
            coord: t[2].to_string(),
            dec,
            inc,
            n: f(5).unwrap_or(1.0) as usize,
            r: f(6).unwrap_or(1.0),
            k: f(7).unwrap_or(f64::INFINITY),
            a95: f(8).unwrap_or(f64::NAN),
            kind: t.get(9).unwrap_or(&"Mean").to_string(),
        });
    }
    out
}

/// One line of the VGP output list.
pub fn vgp_line(name: &str, v: &crate::stats::Vgp, a95: f64, asd: Option<f64>) -> String {
    format!(
        "{:<12} {:7.1} {:7.1} {:6.1} {:6.1} {:6.1} {:6.1} {}",
        trunc(name, 12),
        v.pole_lat,
        v.pole_lon,
        v.paleolat,
        v.dp,
        v.dm,
        a95,
        asd.map(|a| format!("{a:6.1}")).unwrap_or_else(|| "   N/A".into())
    )
}

pub const VGP_HEADER: &str = "Name           P_Lat  P_Long PaleoL     dp     dm  Alpha    ASD";

pub fn append_line(path: &std::path::Path, header: &str, line: &str) -> std::io::Result<()> {
    use std::io::Write;
    let exists = path.exists() && std::fs::metadata(path).map(|m| m.len() > 0).unwrap_or(false);
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    if !exists && !header.is_empty() {
        write!(f, "{header}\r\n")?;
    }
    write!(f, "{line}\r\n")
}

/// A record shown in Group statistics, for the save formats.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupItem {
    pub specimen: String,
    pub state: String,
    pub dec: f64,
    pub inc: f64,
    pub mad: f64,
    pub m: f64,
}

/// Magnetostratigraphy (MPS) list: specimen, state, declination, inclination, MAD, intensity.
pub fn mps_text(items: &[GroupItem]) -> String {
    let mut s = String::new();
    for it in items {
        s += &format!("{:<12} {:<10} {:6.1} {:6.1} {:5.1} {}\r\n", trunc(&it.specimen, 12), trunc(&it.state, 10), it.dec, it.inc, it.mad, crate::vbfmt::vb_single(it.m));
    }
    s
}

/// SpheriStat list: declination and inclination per line.
pub fn spheristat_text(items: &[GroupItem]) -> String {
    let mut s = String::new();
    for it in items {
        s += &format!("{:.1} {:.1}\r\n", it.dec, it.inc);
    }
    s
}

/// Plain table with a header.
pub fn ascii_text(items: &[GroupItem], coord: &str) -> String {
    let mut s = format!("Specimen     State        D{c}    I{c}   MAD  M\r\n", c = coord.chars().next().unwrap_or('g').to_ascii_lowercase());
    for it in items {
        s += &format!("{:<12} {:<10} {:6.1} {:6.1} {:5.1} {}\r\n", trunc(&it.specimen, 12), trunc(&it.state, 10), it.dec, it.inc, it.mad, crate::vbfmt::vb_single(it.m));
    }
    s
}

/// Import a GSC-Pacific / PaleoMac `.pmd` file (one specimen per file).
///
/// ```text
/// <comment line>
/// <name>  a= 123.0   b=  45.0   s= 210.0   d=  20.0   v= 11.0E-6m3  ...
/// STEP  Xc (Am2)  Yc (Am2)  Zc (Am2)  MAG(A/m)   Dg    Ig    Ds    Is   a95
/// NRM   1.23E-07 ...
/// ```
/// The vector is the moment divided by the volume. The orientation is taken as azimuth `a` with the orientation
/// parameter set (and `b` or `90 - b`) that reproduces the file's own geographic columns; the bedding as strike `s`
/// (P4 = 90) and dip `d`.
pub fn import_pmd(text: &str, sym: &crate::jr6::Symbols) -> Result<Specimen, String> {
    let lines: Vec<&str> = text.lines().map(|l| l.trim_end_matches('\r')).collect();
    if lines.len() < 4 {
        return Err("PMD file too short".into());
    }
    let hl = lines[1];
    let val = |key: &str| -> Option<f64> {
        let i = hl.find(key)?;
        hl[i + key.len()..].split_whitespace().next()?.trim_end_matches("E-6m3").parse().ok()
    };
    let name = hl.split_whitespace().next().unwrap_or("specimen").to_string();
    let a = val("a=").unwrap_or(0.0);
    let b = val("b=").unwrap_or(0.0);
    let s = val("s=");
    let d = val("d=");
    let v = val("v=").unwrap_or(10.0) * 1e-6;
    let mut sp = Specimen::new(&name);
    sp.m_unit = "A/m".into();
    let mut geo_pairs: Vec<(V3, V3)> = vec![];
    for l in lines.iter().skip(3) {
        let t: Vec<&str> = l.split_whitespace().collect();
        if t.len() < 5 {
            continue;
        }
        let num = |i: usize| t.get(i).and_then(|x| x.parse::<f64>().ok());
        let (Some(x), Some(y), Some(z)) = (num(1), num(2), num(3)) else { continue };
        let vec = [x / v, y / v, z / v];
        let label = t[0];
        let (kind, state, dt) = pmd_state(label, sym);
        if dt != DemagType::Unknown {
            sp.demag = dt;
        }
        let mut r = Record::new(kind, &state, vec);
        r.prec = num(9).unwrap_or(0.0);
        if let (Some(dg), Some(ig)) = (num(5), num(6)) {
            geo_pairs.push((r.dir, from_di(dg, ig)));
        }
        sp.records.push(r);
    }
    if sp.records.is_empty() {
        return Err("no data lines in PMD file".into());
    }
    sp.step_unit = match sp.demag {
        DemagType::Af => "mT".into(),
        DemagType::Thermal => "°C".into(),
        _ => String::new(),
    };
    // choose the orientation convention that reproduces the file's geographic directions
    let mut best: Option<(f64, Orientation)> = None;
    for p1 in [12, 3, 6, 9] {
        for p3 in [12, 3, 6, 9] {
            for p2 in [0, 90] {
                for pl in [b, 90.0 - b, -b, b - 90.0] {
                    let o = Orientation { params: OrientParams { p: [p1, p2, p3, 90] }, spec: Some((a, pl)), bedding: None, fold: None };
                    let m = o.geo_matrix().unwrap();
                    let err: f64 = geo_pairs.iter().map(|(s, g)| angle(mat_vec(&m, *s), *g)).fold(0.0, f64::max);
                    if best.as_ref().map_or(true, |(e, _)| err < *e) {
                        best = Some((err, o));
                    }
                }
            }
        }
    }
    let mut o = best.map(|b| b.1).unwrap_or_default();
    if geo_pairs.is_empty() {
        o = Orientation { params: OrientParams { p: [12, 90, 12, 90] }, spec: Some((a, 90.0 - b)), bedding: None, fold: None };
    }
    if let (Some(s), Some(d)) = (s, d) {
        if !(s == 0.0 && d == 0.0) {
            o.bedding = Some((s, d));
        }
    }
    sp.header.orient = o;
    sp.sort_steps();
    Ok(sp)
}

fn pmd_state(label: &str, sym: &crate::jr6::Symbols) -> (Kind, String, DemagType) {
    let u = label.to_uppercase();
    if u == "NRM" {
        return (Kind::Nrm, "0".into(), DemagType::Unknown);
    }
    if let Some(rest) = u.strip_prefix('M').or_else(|| u.strip_prefix('A')) {
        if let Ok(v) = rest.parse::<f64>() {
            return (Kind::Step, format!("{v}"), DemagType::Af);
        }
    }
    if let Some(rest) = u.strip_prefix('T') {
        if let Ok(v) = rest.parse::<f64>() {
            return (Kind::Step, format!("{v}"), DemagType::Thermal);
        }
    }
    crate::jr6::read_state(label, sym)
}

/// Rows of a GED file applied to a specimen by "consistency from the left": the longest GED name that the
/// specimen name starts with. Sampling angles become the specimen orientation, foliation 1 the bedding and
/// lineation 1 the fold axis (zeros mean "none"). Returns false when no row matches.
pub fn apply_ged(sp: &mut Specimen, g: &crate::ged::GedFile) -> bool {
    let name = sp.header.name.trim().to_string();
    let row = g.rows.iter().filter(|r| !r.name.trim().is_empty() && name.starts_with(r.name.trim())).max_by_key(|r| r.name.trim().len());
    let Some(r) = row else { return false };
    let nz = |a: [f64; 2]| if a[0] == 0.0 && a[1] == 0.0 { None } else { Some((a[0], a[1])) };
    let h = &mut sp.header;
    h.orient.spec = Some((r.sampling[0], r.sampling[1]));
    h.orient.bedding = nz(r.fol1);
    h.orient.fold = nz(r.lin1);
    h.orient.params = OrientParams { p: [g.op[0] as i32, g.op[1] as i32, g.op[2] as i32, g.op[3] as i32] };
    if !g.site.is_empty() {
        h.site = g.site.clone();
    }
    if !g.latitude.is_empty() {
        h.latitude = g.latitude.clone();
    }
    if !g.longitude.is_empty() {
        h.longitude = g.longitude.clone();
    }
    if !g.rock[0].is_empty() {
        h.rock = g.rock[0].clone();
    }
    if !g.rock[1].is_empty() {
        h.age = g.rock[1].clone();
    }
    if !g.rock[2].is_empty() {
        h.formation = g.rock[2].clone();
    }
    sp.clear_stored();
    true
}

/// Susceptibility from a simple text table: lines `name state k` (any separator). A full match of specimen
/// name and state is required, as in Remasoft. Returns the number of records filled.
pub fn apply_susceptibility(sp: &mut Specimen, text: &str) -> usize {
    let mut n = 0;
    for l in text.lines() {
        let t: Vec<&str> = l.split(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == '\t').filter(|s| !s.is_empty()).collect();
        if t.len() < 3 || !t[0].eq_ignore_ascii_case(sp.header.name.trim()) {
            continue;
        }
        let Ok(k) = t[t.len() - 1].parse::<f64>() else { continue };
        let st = t[1];
        for r in sp.records.iter_mut().filter(|r| r.kind.is_demag()) {
            let same = r.state.eq_ignore_ascii_case(st)
                || (parse_number(st).is_some() && parse_number(st) == r.value() && (r.state.chars().any(|c| c.is_ascii_alphabetic()) == false))
                || (r.kind == Kind::Nrm && st.eq_ignore_ascii_case("NRM"));
            if same {
                r.k = Some(k);
                n += 1;
            }
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rsf_roundtrip() {
        let r = RsfRow { site: "ZZ".into(), state: "C1".into(), coord: "Geo".into(), dec: 12.3, inc: -45.6, n: 7, r: 6.912, k: 68.2, a95: 7.4, kind: "Mean".into() };
        let t = format!("{RSF_HEADER}\r\n{}\r\n", rsf_line(&r));
        let back = rsf_parse(&t);
        assert_eq!(back.len(), 1);
        assert!((back[0].dec - 12.3).abs() < 1e-9 && back[0].n == 7);
    }

    #[test]
    fn pmd_import_finds_orientation() {
        // made-up specimen: geographic columns computed with P = 12 90 12 90, a = 40, plunge 90 - b
        let o = Orientation { params: OrientParams { p: [12, 90, 12, 90] }, spec: Some((40.0, 90.0 - 30.0)), bedding: None, fold: None };
        let m = o.geo_matrix().unwrap();
        let mut text = String::from("made up\r\nZZ01      a= 40.0   b= 30.0   s=  0.0   d=  0.0   v=10.0E-6m3\r\nSTEP  Xc (Am2)  Yc (Am2)  Zc (Am2)  MAG(A/m)   Dg    Ig    Ds    Is   a95 \r\n");
        for (st, v) in [("NRM", [1.0e-6, 2.0e-7, 3.0e-7]), ("M005", [0.8e-6, 1.0e-7, 3.5e-7]), ("M010", [0.5e-6, 0.4e-7, 2.0e-7])] {
            let g = to_di(mat_vec(&m, v));
            text += &format!("{st:<5} {:.3E} {:.3E} {:.3E} {:.3E} {:5.1} {:5.1} {:5.1} {:5.1}  1.0\r\n", v[0], v[1], v[2], norm(v) / 1e-5, g.0, g.1, g.0, g.1);
        }
        let sp = import_pmd(&text, &crate::jr6::Symbols::default()).unwrap();
        assert_eq!(sp.records.len(), 3);
        assert_eq!(sp.demag, DemagType::Af);
        let g = to_di(sp.dir_in(0, Coord::Geo).unwrap());
        let want = to_di(mat_vec(&m, unit([1.0e-6, 2.0e-7, 3.0e-7])));
        assert!(angle(from_di(g.0, g.1), from_di(want.0, want.1)) < 0.2);
    }
}
