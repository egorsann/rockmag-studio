//! Remasoft 3 specimen file (`.rs3`): CRLF text, 126-character lines.
//!
//! ```text
//! Name      Site      Latitude  Longitude  Height    Rock           Age  Fm SDec  SInc  BDec  BInc  FDec  FInc  P1 P2 P3 P4 Note
//! JR109/2A                                                                  180   50                            6  0  6  0
//! ID Step[ ]          M[A/m]   Dsp   Isp   Dge   Ige   Dtc   Itc   Dfc   Ifc   Prec    K[e-06 SI] Limit1    Limit2    Note
//! N  0               32.91534 184.9 -21.6  14.1 -71.1                           1.0
//! C  Cgrgt           6.591794 184.0 -21.3  11.4 -71.0                           2.1               120       440       ff
//! ```
//!
//! Record columns: ID 0, state 3..15, M 15..27 (right aligned, VB Single form), eight 6-wide direction columns
//! 27..75 (Spec, Geo, Tilt, Full), Prec 75..81, K 81..96, Limit1 96..106, Limit2 106..116, Note 116..126.
//! The writer reproduces Remasoft's own example files byte for byte.

use crate::dir::*;
use crate::model::*;
use crate::orient::*;
use crate::vbfmt::vb_single;

pub const HEADER1: &str = "Name      Site      Latitude  Longitude  Height    Rock           Age  Fm SDec  SInc  BDec  BInc  FDec  FInc  P1 P2 P3 P4 Note";

const H1_COLS: [(&str, usize, usize); 19] = [
    ("Name", 0, 10),
    ("Site", 10, 20),
    ("Latitude", 20, 30),
    ("Longitude", 30, 41),
    ("Height", 41, 51),
    ("Rock", 51, 66),
    ("Age", 66, 71),
    ("Fm", 71, 74),
    ("SDec", 74, 80),
    ("SInc", 80, 86),
    ("BDec", 86, 92),
    ("BInc", 92, 98),
    ("FDec", 98, 104),
    ("FInc", 104, 110),
    ("P1", 110, 113),
    ("P2", 113, 116),
    ("P3", 116, 119),
    ("P4", 119, 122),
    ("Note", 122, 126),
];

fn field(line: &str, a: usize, b: usize) -> String {
    let chars: Vec<char> = line.chars().collect();
    if a >= chars.len() {
        return String::new();
    }
    chars[a..b.min(chars.len())].iter().collect::<String>().trim().to_string()
}

fn num(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        t.replace(',', ".").parse().ok()
    }
}

#[derive(Debug)]
pub struct ParseError(pub String);

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Decode bytes as UTF-8, or as Windows-1252 when that fails (Remasoft writes `°` as byte 0xB0).
pub fn decode_text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|&b| cp1252(b)).collect(),
    }
}

fn cp1252(b: u8) -> char {
    const HI: [u16; 32] = [
        0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018,
        0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
    ];
    if (0x80..0xA0).contains(&b) {
        char::from_u32(HI[(b - 0x80) as usize] as u32).unwrap_or('?')
    } else {
        b as char
    }
}

/// Encode text as Windows-1252 (what Remasoft reads); characters outside it become `?`.
pub fn encode_text(s: &str) -> Vec<u8> {
    s.chars()
        .map(|c| {
            let u = c as u32;
            if u < 0x80 || (0xA0..0x100).contains(&u) {
                u as u8
            } else {
                (0x80u8..0xA0).find(|&b| cp1252(b) == c).unwrap_or(b'?')
            }
        })
        .collect()
}

pub fn parse(text: &str) -> Result<Specimen, ParseError> {
    let lines: Vec<&str> = text.lines().map(|l| l.trim_end_matches('\r')).collect();
    if lines.len() < 3 {
        return Err(ParseError("not a Remasoft specimen file (fewer than 3 lines)".into()));
    }
    if !lines[0].trim_start().starts_with("Name") {
        return Err(ParseError("not a Remasoft specimen file (first line does not start with Name)".into()));
    }
    // header columns from the positions of the titles in line 1 (the standard positions when a title is missing)
    let h1 = lines[0];
    let mut cols: Vec<(&str, usize, usize)> = Vec::new();
    for (i, &(t, a, b)) in H1_COLS.iter().enumerate() {
        let start = find_word(h1, t).unwrap_or(a);
        let end = H1_COLS.get(i + 1).map(|&(t2, a2, _)| find_word(h1, t2).unwrap_or(a2)).unwrap_or(usize::MAX.min(b + 200));
        cols.push((t, start, end));
    }
    let h = lines[1];
    let g = |t: &str| -> String {
        let &(_, a, b) = cols.iter().find(|c| c.0 == t).unwrap();
        field(h, a, b)
    };
    let mut header = Header {
        name: g("Name"),
        site: g("Site"),
        latitude: g("Latitude"),
        longitude: g("Longitude"),
        height: g("Height"),
        rock: g("Rock"),
        age: g("Age"),
        formation: g("Fm"),
        note: g("Note"),
        ..Default::default()
    };
    let pair = |a: &str, b: &str| -> Option<(f64, f64)> {
        match (num(&g(a)), num(&g(b))) {
            (Some(x), Some(y)) => Some((x, y)),
            (Some(x), None) => Some((x, 0.0)),
            _ => None,
        }
    };
    let mut p = OrientParams::default().p;
    for (k, t) in ["P1", "P2", "P3", "P4"].iter().enumerate() {
        if let Some(v) = num(&g(t)) {
            p[k] = v as i32;
        }
    }
    header.orient = Orientation { params: OrientParams { p }, spec: pair("SDec", "SInc"), bedding: pair("BDec", "BInc"), fold: pair("FDec", "FInc") };
    // a bedding of 0/0 written by some programs means "none"
    if header.orient.bedding.map_or(false, |(a, d)| a == 0.0 && d == 0.0) {
        header.orient.bedding = None;
    }
    if header.orient.fold.map_or(false, |(a, d)| a == 0.0 && d == 0.0) {
        header.orient.fold = None;
    }

    let h3 = lines[2];
    let unit_in = |key: &str| -> String {
        h3.find(key).and_then(|i| h3[i + key.len()..].find(']').map(|j| h3[i + key.len()..i + key.len() + j].trim().to_string())).unwrap_or_default()
    };
    let mut sp = Specimen { header, step_unit: unit_in("Step["), m_unit: unit_in("M["), k_unit: unit_in("K["), ..Default::default() };
    if sp.m_unit.is_empty() {
        sp.m_unit = "A/m".into();
    }
    if sp.k_unit.is_empty() {
        sp.k_unit = "e-06 SI".into();
    }
    for (ln, l) in lines.iter().enumerate().skip(3) {
        if l.trim().is_empty() {
            continue;
        }
        let id = l.chars().next().unwrap_or('M');
        let kind = Kind::from_id(id);
        let m = num(&field(l, 15, 27)).ok_or_else(|| ParseError(format!("line {}: no intensity", ln + 1)))?;
        let ds = num(&field(l, 27, 33));
        let is = num(&field(l, 33, 39));
        let dir = match (ds, is) {
            (Some(d), Some(i)) => from_di(d, i),
            _ => {
                // only a geographic direction: rotate it back
                match (num(&field(l, 39, 45)), num(&field(l, 45, 51)), sp.header.orient.geo_matrix()) {
                    (Some(d), Some(i), Some(g)) => mat_vec(&transpose(&g), from_di(d, i)),
                    _ => return Err(ParseError(format!("line {}: no direction", ln + 1))),
                }
            }
        };
        sp.records.push(Record {
            kind,
            state: field(l, 3, 15),
            m,
            dir,
            prec: num(&field(l, 75, 81)).unwrap_or(0.0),
            k: num(&field(l, 81, 96)),
            limit1: field(l, 96, 106),
            limit2: field(l, 106, 116),
            note: field(l, 116, 200),
            stored: {
                let mut st = [None; 4];
                for k in 0..4 {
                    if let (Some(d), Some(i)) = (num(&field(l, 27 + 12 * k, 33 + 12 * k)), num(&field(l, 33 + 12 * k, 39 + 12 * k))) {
                        st[k] = Some((d, i));
                    }
                }
                st
            },
        });
    }
    sp.demag = guess_demag(&sp.step_unit, &sp.records);
    Ok(sp)
}

fn find_word(line: &str, w: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = line[from..].find(w) {
        let s = from + i;
        let before_ok = s == 0 || line.as_bytes()[s - 1] == b' ';
        let e = s + w.len();
        let after_ok = e >= line.len() || line.as_bytes()[e] == b' ';
        if before_ok && after_ok {
            return Some(line[..s].chars().count());
        }
        from = e;
    }
    None
}

/// Demagnetization type from the unit of the steps (°C or C: thermal, mT/T/Oe: AF).
pub fn guess_demag(unit: &str, recs: &[Record]) -> DemagType {
    let u = unit.trim().to_lowercase();
    if u.contains('c') || u.contains('°') || u == "k" {
        return DemagType::Thermal;
    }
    if u.contains("mt") || u == "t" || u.contains("oe") || u.contains("mt") {
        return DemagType::Af;
    }
    // Remasoft's own example files carry no unit; their steps above 200 can only be temperatures
    let max = recs.iter().filter_map(|r| r.value()).fold(0.0f64, f64::max);
    if max > 200.0 {
        DemagType::Thermal
    } else {
        DemagType::Unknown
    }
}

fn pad(s: &str, w: usize) -> String {
    let n = s.chars().count();
    if n >= w {
        s.chars().take(w).collect()
    } else {
        format!("{s}{}", " ".repeat(w - n))
    }
}

fn rpad_num(s: &str, w: usize) -> String {
    let n = s.chars().count();
    if n >= w {
        s.to_string()
    } else {
        format!("{}{s}", " ".repeat(w - n))
    }
}

fn opt_pair(p: Option<(f64, f64)>) -> (String, String) {
    match p {
        Some((a, b)) => (fmt_angle_int(a), fmt_angle_int(b)),
        None => (String::new(), String::new()),
    }
}

/// Angles in the header are written as Remasoft writes them: integers without decimals, otherwise as given.
fn fmt_angle_int(a: f64) -> String {
    if (a - a.round()).abs() < 1e-9 {
        format!("{}", a.round() as i64)
    } else {
        let s = format!("{a:.1}");
        s
    }
}

pub fn write(sp: &Specimen) -> String {
    let mut out = String::new();
    out.push_str(HEADER1);
    out.push_str("\r\n");
    let h = &sp.header;
    let o = &h.orient;
    let (sd, si) = opt_pair(o.spec);
    let (bd, bi) = opt_pair(o.bedding);
    let (fd, fi) = opt_pair(o.fold);
    let mut l2 = String::new();
    l2.push_str(&pad(&h.name, 10));
    l2.push_str(&pad(&h.site, 10));
    l2.push_str(&pad(&h.latitude, 10));
    l2.push_str(&pad(&h.longitude, 11));
    l2.push_str(&pad(&h.height, 10));
    l2.push_str(&pad(&h.rock, 15));
    l2.push_str(&pad(&h.age, 5));
    l2.push_str(&pad(&h.formation, 3));
    for s in [&sd, &si, &bd, &bi, &fd, &fi] {
        l2.push_str(&pad(s, 6));
    }
    for k in 0..4 {
        l2.push_str(&pad(&o.params.p[k].to_string(), 3));
    }
    l2.push_str(&pad(&h.note, 4.max(h.note.chars().count())));
    out.push_str(&pad(&l2, 126.max(l2.chars().count())));
    out.push_str("\r\n");
    let su = if sp.step_unit.is_empty() { " ".to_string() } else { sp.step_unit.clone() };
    let mh = format!("M[{}]", sp.m_unit);
    let first = format!("ID Step[{su}]");
    let w = 26usize.saturating_sub(mh.chars().count());
    let mut l3 = format!("{}{}", pad(&first, w.max(first.chars().count() + 1)), mh);
    for t in ["Dsp", "Isp", "Dge", "Ige", "Dtc", "Itc", "Dfc", "Ifc"] {
        l3.push_str(&rpad_num(t, 6));
    }
    l3.push_str("   Prec");
    l3.push_str(&format!("    K[{}]", sp.k_unit));
    l3 = pad(&l3, 96.max(l3.chars().count() + 1));
    l3.push_str("Limit1    Limit2    Note      ");
    out.push_str(&l3);
    out.push_str("\r\n");
    let mats: Vec<Option<M3>> = Coord::ALL.iter().map(|&c| o.matrix(c)).collect();
    for r in &sp.records {
        let mut l = String::new();
        l.push(r.kind.id());
        l.push_str("  ");
        l.push_str(&pad(&r.state, 12));
        l.push_str(&rpad_num(&vb_single(r.m), 12));
        for (k, m) in mats.iter().enumerate() {
            if let (Some((d, i)), true) = (r.stored[k], m.is_some()) {
                l.push_str(&rpad_num(&format!("{d:.1}"), 6));
                l.push_str(&rpad_num(&format!("{i:.1}"), 6));
                continue;
            }
            match m {
                Some(m) => {
                    let (d, i) = to_di(mat_vec(m, r.dir));
                    l.push_str(&rpad_num(&format!("{:.1}", round1(d)), 6));
                    l.push_str(&rpad_num(&format!("{:.1}", round1(i)), 6));
                }
                None => l.push_str(&" ".repeat(12)),
            }
        }
        l.push_str(&rpad_num(&format!("{:.1}", r.prec), 6));
        match r.k {
            Some(k) => l.push_str(&rpad_num(&vb_single(k), 15)),
            None => l.push_str(&" ".repeat(15)),
        }
        l.push_str(&pad(&r.limit1, 10));
        l.push_str(&pad(&r.limit2, 10));
        l.push_str(&pad(&r.note, 10.max(r.note.chars().count())));
        out.push_str(&l);
        out.push_str("\r\n");
    }
    out
}

/// Round half away from zero at one decimal, wrapping 360.0 to 0.0 for declinations.
fn round1(x: f64) -> f64 {
    // `+ 0.0` turns a negative zero into 0.0 (Remasoft writes "0.0", never "-0.0")
    let r = (x * 10.0).round() / 10.0 + 0.0;
    if r >= 360.0 {
        r - 360.0
    } else {
        r
    }
}

pub fn read_file(path: &std::path::Path) -> Result<Specimen, ParseError> {
    let b = std::fs::read(path).map_err(|e| ParseError(format!("{}: {e}", path.display())))?;
    parse(&decode_text(&b))
}

pub fn write_file(path: &std::path::Path, sp: &Specimen) -> std::io::Result<()> {
    std::fs::write(path, encode_text(&write(sp)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("arm_core_rs3_test_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// The demo writer emits a real .rs3 of the first AF specimen; whatever it writes must survive
    /// parse -> write unchanged, because six UI modules read and rewrite these files over user data.
    #[test]
    fn demo_specimen_file_round_trips() {
        let dir = tmp("round_trip");
        demo::write_all(&dir).unwrap();
        let path = dir.join("demo_specimen.rs3");
        let original = std::fs::read_to_string(&path).unwrap();

        let sp = read_file(&path).unwrap();
        assert_eq!(sp.header.name, "DEMO1A");
        assert!(!sp.records.is_empty());
        assert_eq!(sp.n_demag() + sp.n_analyses(), sp.records.len());

        // the writer is canonical: parsing what it wrote and writing again reproduces the file byte for byte
        let again = write(&sp);
        assert_eq!(again, original, "write(parse(file)) must equal the file");
        assert_eq!(write(&sp), again, "the writer must be deterministic");
    }

    #[test]
    fn decode_and_encode_cover_cp1252() {
        // valid UTF-8 passes through untouched
        assert_eq!(decode_text("°C".as_bytes()), "°C");
        // Remasoft writes the degree sign as the single byte 0xB0, which is not valid UTF-8
        assert_eq!(decode_text(&[0xB0]), "°");
        // 0x96 in cp1252 is the en dash; decoding must use the table, and encoding must invert it
        assert_eq!(decode_text(&[0x96]), "–");
        assert_eq!(encode_text("–"), vec![0x96]);
        // 0x80 is the euro sign; characters outside cp1252 degrade to '?' instead of failing
        assert_eq!(decode_text(&[0x80]), "€");
        assert_eq!(encode_text("€"), vec![0x80]);
    }

    #[test]
    fn parse_rejects_foreign_text() {
        assert!(parse("").is_err());
        assert!(parse("one\ntwo").is_err(), "fewer than three lines");
        assert!(parse("nope\nnope\nnope\n").is_err(), "first line must start with Name");
    }

    #[test]
    fn guess_demag_from_units() {
        assert_eq!(guess_demag("mT", &[]), DemagType::Af);
        assert_eq!(guess_demag("Oe", &[]), DemagType::Af);
        assert_eq!(guess_demag("°C", &[]), DemagType::Thermal);
        assert_eq!(guess_demag("", &[]), DemagType::Unknown, "no unit and no steps: unknown");
    }

    #[test]
    fn comma_decimals_parse() {
        assert_eq!(num("3,5"), Some(3.5), "Remasoft files may use a comma as decimal separator");
        assert_eq!(num(" 12 "), Some(12.0));
        assert_eq!(num(""), None);
        assert_eq!(num("abc"), None);
    }
}
