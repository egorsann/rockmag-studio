//! AGICO JR6 / JR5 remanence data files (`.jr6`, `.jra`) and the virtual specimens made from them.
//!
//! One line per measurement, fixed columns (80 characters, CRLF):
//! name 0..10, step 10..18, X 18..24, Y 24..30, Z 30..36 (mantissas), exponent 36..40 (the vector is
//! (X, Y, Z) * 10^exponent A/m), specimen azimuth 40..44 and dip 44..48, bedding 48..52 / 52..56, fold axis
//! 56..60 / 60..64, P1..P4 64..67, 67..70, 70..73, 73..76, precision 76..80. `.jra` lines stop after the fold axis
//! (no orientation parameters: the defaults from the settings are used).

use crate::dir::*;
use crate::model::*;
use crate::orient::*;

#[derive(Debug, Clone, PartialEq)]
pub struct Jr6Row {
    pub name: String,
    pub step: String,
    pub vector: V3,
    pub az: f64,
    pub dip: f64,
    pub bed: (f64, f64),
    pub fold: (f64, f64),
    pub params: Option<[i32; 4]>,
    pub prec: f64,
}

/// How state labels are read (the Settings window's "Symbols and units").
#[derive(Debug, Clone, PartialEq)]
pub struct Symbols {
    pub nrm: String,
    pub nrm_af: String,
    pub nrm_th: String,
    pub af_prefix: String,
    pub th_prefix: String,
    pub af_unit: String,
    pub th_unit: String,
    pub pc_prefix: String,
    pub gc_prefix: String,
    pub m_unit: String,
    pub k_unit: String,
    pub default_params: [i32; 4],
}

impl Default for Symbols {
    fn default() -> Self {
        Symbols {
            nrm: "NRM".into(),
            nrm_af: String::new(),
            nrm_th: String::new(),
            af_prefix: "A".into(),
            th_prefix: "T".into(),
            af_unit: "mT".into(),
            th_unit: "°C".into(),
            pc_prefix: "C".into(),
            gc_prefix: "G".into(),
            m_unit: "A/m".into(),
            k_unit: "e-06 SI".into(),
            default_params: [12, 0, 12, 90],
        }
    }
}

fn cut(l: &[char], a: usize, b: usize) -> String {
    if a >= l.len() {
        return String::new();
    }
    l[a..b.min(l.len())].iter().collect::<String>().trim().to_string()
}

fn f(s: &str) -> Option<f64> {
    s.trim().replace(',', ".").parse().ok()
}

/// Read the rows of a JR6/JRA file. Lines that cannot be read are reported with their number.
pub fn parse_rows(text: &str) -> Result<Vec<Jr6Row>, String> {
    let mut rows = vec![];
    for (n, line) in text.lines().enumerate() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let l: Vec<char> = line.chars().collect();
        let fixed = (|| -> Option<Jr6Row> {
            // mantissas are read as VB Singles (float32), as Remasoft does
            let x = f(&cut(&l, 18, 24))? as f32 as f64;
            let y = f(&cut(&l, 24, 30))? as f32 as f64;
            let z = f(&cut(&l, 30, 36))? as f32 as f64;
            let e = f(&cut(&l, 36, 40))?;
            let k = 10f64.powf(e);
            let g = |a, b| f(&cut(&l, a, b)).unwrap_or(0.0);
            let params = if l.len() >= 76 {
                let p: Vec<Option<f64>> = [(64, 67), (67, 70), (70, 73), (73, 76)].iter().map(|&(a, b)| f(&cut(&l, a, b))).collect();
                if p.iter().all(|v| v.is_some()) {
                    Some([p[0].unwrap() as i32, p[1].unwrap() as i32, p[2].unwrap() as i32, p[3].unwrap() as i32])
                } else {
                    None
                }
            } else {
                None
            };
            Some(Jr6Row {
                name: cut(&l, 0, 10),
                step: cut(&l, 10, 18),
                vector: [x * k, y * k, z * k],
                az: g(40, 44),
                dip: g(44, 48),
                bed: (g(48, 52), g(52, 56)),
                fold: (g(56, 60), g(60, 64)),
                params,
                prec: if l.len() > 76 { g(76, 82) } else { 0.0 },
            })
        })();
        match fixed {
            Some(r) if !r.name.is_empty() => rows.push(r),
            _ => {
                // free format: name step x y z exp [az dip bdd bdip faz fpl [p1 p2 p3 p4 [prec]]]
                let t: Vec<&str> = line.split_whitespace().collect();
                let v: Vec<f64> = t.iter().skip(2).filter_map(|s| f(s)).collect();
                if t.len() < 6 || v.len() < 4 {
                    return Err(format!("Error in file: line {} cannot be read:\n{line}", n + 1));
                }
                let k = 10f64.powf(v[3]);
                let at = |i: usize| v.get(i).copied().unwrap_or(0.0);
                rows.push(Jr6Row {
                    name: t[0].to_string(),
                    step: t[1].to_string(),
                    vector: [v[0] * k, v[1] * k, v[2] * k],
                    az: at(4),
                    dip: at(5),
                    bed: (at(6), at(7)),
                    fold: (at(8), at(9)),
                    params: if v.len() >= 14 { Some([v[10] as i32, v[11] as i32, v[12] as i32, v[13] as i32]) } else { None },
                    prec: at(14),
                });
            }
        }
    }
    Ok(rows)
}

/// The state, the record kind and the demagnetization type of a step label.
pub fn read_state(step: &str, sym: &Symbols) -> (Kind, String, DemagType) {
    let s = step.trim();
    let eq = |a: &str| !a.is_empty() && a.eq_ignore_ascii_case(s);
    if eq(&sym.nrm) || s.eq_ignore_ascii_case("NRM") {
        return (Kind::Nrm, "0".into(), DemagType::Unknown);
    }
    if eq(&sym.nrm_af) {
        return (Kind::Nrm, "0".into(), DemagType::Af);
    }
    if eq(&sym.nrm_th) {
        return (Kind::Nrm, "0".into(), DemagType::Thermal);
    }
    let strip = |p: &str| -> Option<String> {
        if p.is_empty() {
            return None;
        }
        let up = s.to_uppercase();
        let pu = p.to_uppercase();
        if up.starts_with(&pu) && s.len() > p.len() && parse_number(&s[p.len()..]).is_some() && s[p.len()..].trim_start().starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            Some(s[p.len()..].trim().to_string())
        } else if up.ends_with(&pu) && s.len() > p.len() && s[..s.len() - p.len()].trim().parse::<f64>().is_ok() {
            Some(s[..s.len() - p.len()].trim().to_string())
        } else {
            None
        }
    };
    // the longer prefix first, so "AD" style labels are not split wrongly
    let mut cands = vec![(sym.af_prefix.clone(), DemagType::Af), (sym.th_prefix.clone(), DemagType::Thermal)];
    cands.sort_by_key(|c| std::cmp::Reverse(c.0.len()));
    for (p, t) in cands {
        if let Some(v) = strip(&p) {
            let kind = if parse_number(&v) == Some(0.0) { Kind::Nrm } else { Kind::Step };
            return (kind, v, t);
        }
    }
    if s.parse::<f64>().is_ok() {
        let kind = if s.parse::<f64>() == Ok(0.0) { Kind::Nrm } else { Kind::Step };
        return (kind, s.to_string(), DemagType::Unknown);
    }
    // any other label (AD15, U10, ...): keep it as written
    (Kind::Step, s.to_string(), DemagType::Unknown)
}

/// Group rows into virtual specimens (file order of first appearance), sorted by step as Remasoft does.
pub fn make_specimens(rows: &[Jr6Row], sym: &Symbols) -> Vec<Specimen> {
    let mut out: Vec<Specimen> = vec![];
    for r in rows {
        let idx = match out.iter().position(|s| s.header.name == r.name) {
            Some(i) => i,
            None => {
                let mut sp = Specimen::new(&r.name);
                sp.m_unit = sym.m_unit.clone();
                sp.k_unit = sym.k_unit.clone();
                let p = r.params.unwrap_or(sym.default_params);
                let nz = |a: (f64, f64)| if a.0 == 0.0 && a.1 == 0.0 { None } else { Some(a) };
                sp.header.orient = Orientation { params: OrientParams { p }, spec: Some((r.az, r.dip)), bedding: nz(r.bed), fold: nz(r.fold) };
                out.push(sp);
                out.len() - 1
            }
        };
        let (kind, state, t) = read_state(&r.step, sym);
        let sp = &mut out[idx];
        if t != DemagType::Unknown {
            sp.demag = t;
        }
        let mut rec = Record::new(kind, &state, r.vector);
        // Remasoft keeps the intensity as a VB Single: |(x, y, z)| 10^e in double precision, stored as float32
        // (this reproduces the last digit of the intensities in its own specimen files)
        rec.m = rec.m as f32 as f64;
        rec.prec = r.prec;
        // a later NRM-like label after the first record is a step, not a second NRM
        if kind == Kind::Nrm && sp.records.iter().any(|x| x.kind == Kind::Nrm) {
            rec.kind = Kind::Step;
        }
        sp.records.push(rec);
    }
    for sp in &mut out {
        sp.step_unit = match sp.demag {
            DemagType::Af => sym.af_unit.clone(),
            DemagType::Thermal => sym.th_unit.clone(),
            DemagType::Unknown => String::new(),
        };
        sp.sort_steps();
        // the first record is the NRM when nothing was called so
        if !sp.records.iter().any(|r| r.kind == Kind::Nrm) {
            if let Some(r) = sp.records.first_mut() {
                if r.value() == Some(0.0) {
                    r.kind = Kind::Nrm;
                }
            }
        }
    }
    out
}

/// Write rows in JR6 layout (used by Group statistics > Save as > JR6 file).
pub fn write_row(r: &Jr6Row) -> String {
    let m = r.vector.iter().fold(0.0f64, |a, c| a.max(c.abs()));
    let e = if m > 0.0 { m.log10().floor() as i32 } else { 0 };
    // mantissas below 10 in magnitude, as in AGICO's files
    let k = 10f64.powi(e);
    let x = r.vector.map(|c| c / k);
    let p = r.params.unwrap_or([6, 0, 6, 0]);
    let i = |v: f64| format!("{:>4}", v.round() as i64);
    format!(
        "{:<10}{:<8}{:>6.2}{:>6.2}{:>6.2}{:>4}{}{}{}{}{}{}{:>3}{:>3}{:>3}{:>3}{:>4}",
        trunc(&r.name, 10),
        trunc(&r.step, 8),
        x[0],
        x[1],
        x[2],
        e,
        i(r.az),
        i(r.dip),
        i(r.bed.0),
        i(r.bed.1),
        i(r.fold.0),
        i(r.fold.1),
        p[0],
        p[1],
        p[2],
        p[3],
        r.prec.round() as i64
    )
}

fn trunc(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_layout() {
        let t = "JR109/2A  NRM      -3.05 -0.26 -1.21   1 180  50   0   0   0   0  6  0  6  0   1\r\n";
        let r = &parse_rows(t).unwrap()[0];
        assert_eq!(r.name, "JR109/2A");
        assert_eq!(r.step, "NRM");
        assert!((norm(r.vector) - 32.91535).abs() < 1e-4);
        assert_eq!(r.params, Some([6, 0, 6, 0]));
        assert_eq!((r.az, r.dip), (180.0, 50.0));
        assert_eq!(write_row(r), t.trim_end());
    }

    #[test]
    fn states() {
        let s = Symbols::default();
        assert_eq!(read_state("NRM", &s).0, Kind::Nrm);
        assert_eq!(read_state("A25", &s), (Kind::Step, "25".into(), DemagType::Af));
        assert_eq!(read_state("T500", &s), (Kind::Step, "500".into(), DemagType::Thermal));
        assert_eq!(read_state("AD15", &s), (Kind::Step, "AD15".into(), DemagType::Unknown));
        let s2 = Symbols { af_prefix: "AD".into(), nrm: "AD0".into(), ..Default::default() };
        assert_eq!(read_state("AD0", &s2).0, Kind::Nrm);
        assert_eq!(read_state("AD15", &s2), (Kind::Step, "15".into(), DemagType::Af));
        assert_eq!(read_state("U10", &s).1, "U10");
    }
}
