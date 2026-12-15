// parser.rs -- file parsing, metadata, notes JSON, date/run-label/grouping,
// dry-run detection for KLY5 / MFK thermomagnetic runs (.cur = HT furnace, .clw = LT cryostat).

use chrono::Datelike;

// ------------------------------------------------------------------ column layout
pub struct ColRange {
    pub start: usize,
    pub end: usize,
}

fn col_temp() -> ColRange { ColRange { start: 0, end: 6 } }
fn col_tsusc() -> ColRange { ColRange { start: 6, end: 15 } }
fn col_csusc() -> ColRange { ColRange { start: 15, end: 25 } }
fn col_nsusc() -> ColRange { ColRange { start: 25, end: 31 } }
fn col_time() -> ColRange { ColRange { start: 61, end: 68 } }
fn col_tail() -> ColRange { ColRange { start: 68, end: 77 } }

// ------------------------------------------------------------------ types

#[derive(Debug, Clone)]
pub struct CurvePoint {
    pub temp: f32,
    pub tsusc: f32,
    pub csusc: f32,
    pub nsusc: f32,
    pub time: f32,
    pub tail: String,
    pub raw: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CurveData {
    pub header: String,
    pub rows: Vec<CurvePoint>,
    pub empty_tag: String,
}

#[derive(Debug, Clone)]
pub struct RecordEntry {
    pub spec: Option<String>,
    pub mode: Option<String>,
    pub field: Option<f64>,
    pub freq: Option<f64>,
    pub instrument: Option<String>,
    pub note: String,
    pub start: Option<i64>,
    pub end: Option<i64>,
    pub points: usize,
}

#[derive(Debug, Clone)]
pub struct RunGroup {
    pub id: String,
    pub dir: String,
    pub stem: String,
    pub kind: Kind,
    pub main: Option<String>,
    pub im: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    HT,
    LT,
}

/// Heating / cooling branch of a run, split at the maximum temperature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Segment {
    Heating,
    Cooling,
}

/// One parsed row of a curve file (alias kept for the holder/physics modules).
pub type CurveRow = CurvePoint;

/// A parsed curve: header line + data rows.
pub type ParsedCurve = CurveData;

#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub id: String,
    pub i: i32,
    pub comp: Option<String>,
    pub t: Option<f64>,
    pub text: String,
    pub ax: Option<f64>,
    pub ay: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct LinkEntry {
    pub stem: Option<String>,
    pub i: Option<i32>,
    pub comp: Option<String>,
    pub t: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct NotesData {
    pub notes: std::collections::BTreeMap<String, String>,
    pub marks: std::collections::BTreeMap<String, Vec<Mark>>,
    pub links: std::collections::BTreeMap<String, std::collections::BTreeMap<String, LinkEntry>>,
    pub acks: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
}

// ------------------------------------------------------------------ helpers

fn sep_of(p: &str) -> &'static str {
    if p.contains('/') && !p.contains('\\') { "/" } else { "\\" }
}

pub fn basename(p: &str) -> &str {
    let trimmed = p.trim_end_matches(|c| c == '\\' || c == '/');
    let s = trimmed.rfind(|c| c == '/' || c == '\\').map_or(trimmed, |i| &trimmed[i + 1..]);
    s
}

pub fn dirname(p: &str) -> String {
    let mut idx: Option<usize> = None;
    for (i, c) in p.char_indices() {
        if c == '\\' || c == '/' {
            idx = Some(i);
        }
    }
    match idx {
        Some(i) => p[..i].to_string(),
        None => String::new(),
    }
}

fn ext_of(p: &str) -> String {
    let b = basename(p);
    match b.rfind('.') {
        Some(i) => b[i..].to_lowercase(),
        None => String::new(),
    }
}

pub fn stem_of(p: &str) -> String {
    let b = basename(p);
    match b.rfind('.') {
        Some(i) => b[..i].to_string(),
        None => b.to_string(),
    }
}

fn loose(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

pub fn is_curve_file(p: &str) -> bool {
    matches!(ext_of(p).as_str(), ".cur" | ".clw")
}

fn is_im(p: &str) -> bool {
    stem_of(p).to_lowercase().ends_with("_im")
}

fn main_stem(p: &str) -> String {
    let s = stem_of(p);
    if s.to_lowercase().ends_with("_im") {
        s[..s.len() - 3].to_string()
    } else {
        s
    }
}

fn kind_of(p: &str) -> Kind {
    if ext_of(p) == ".cur" { Kind::HT } else { Kind::LT }
}

/// Decode raw bytes trying Windows-1252 first, falling back to Latin-1 for the 0x80..0x9F band.
pub fn decode_cp1252_or_latin1(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len());
    for &b in bytes {
        match b {
            0x00..=0x7F => s.push(b as char),
            0x80 => s.push('\u{20AC}'), // €
            0x82 => s.push('\u{201A}'), // ‚
            0x83 => s.push('\u{0192}'), // ƒ
            0x84 => s.push('\u{201E}'), // „
            0x85 => s.push('\u{2026}'), // …
            0x86 => s.push('\u{2020}'), // †
            0x87 => s.push('\u{2021}'), // ‡
            0x88 => s.push('\u{02C6}'), // ˆ
            0x89 => s.push('\u{2030}'), // ‰
            0x8A => s.push('\u{0160}'), // Š
            0x8B => s.push('\u{2039}'), // ‹
            0x8C => s.push('\u{0152}'), // Œ
            0x8D => s.push('\u{017D}'), // Ž (unused in Latin-1 but present)
            0x8E => s.push('\u{017E}'), // Ž
            0x91 => s.push('\u{2018}'), // '
            0x92 => s.push('\u{2019}'), // '
            0x93 => s.push('\u{201C}'), // "
            0x94 => s.push('\u{201D}'), // "
            0x95 => s.push('\u{2022}'), // •
            0x96 => s.push('\u{2013}'), // –
            0x97 => s.push('\u{2014}'), // —
            0x98 => s.push('\u{02DC}'), // ˜
            0x99 => s.push('\u{2122}'), // ™
            0x9A => s.push('\u{0161}'), // š
            0x9B => s.push('\u{203A}'), // ›
            0x9C => s.push('\u{0153}'), // œ
            0x9D => s.push('\u{017E}'), // ž (from cp1252, but present)
            0x9E => s.push('\u{0178}'), // Ÿ
            0x9F => s.push('\u{0178}'), // Ÿ
            _ => s.push(b as char), // 0xA0..0xFF: same in both encodings (Latin-1)
        }
    }
    s
}

/// Strip a UTF-8 BOM if present and decode.
pub fn read_text(bytes: &[u8]) -> String {
    let slice = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &bytes[3..]
    } else {
        bytes
    };
    decode_cp1252_or_latin1(slice)
}

// ------------------------------------------------------------------ curve parsing

fn fixed_row(line: &str) -> Option<CurvePoint> {
    let chars: Vec<char> = line.chars().collect();
    let n = chars.len();

    fn parse_slice(chars: &[char], start: usize, end: usize) -> Option<f32> {
        let e = end.min(chars.len());
        if start >= e { return None; }
        let s: String = chars[start..e].iter().collect();
        s.trim().parse::<f32>().ok()
    }

    let temp = parse_slice(&chars, col_temp().start, col_temp().end)?;
    let tsusc = parse_slice(&chars, col_tsusc().start, col_tsusc().end)?;
    let csusc = parse_slice(&chars, col_csusc().start, col_csusc().end)?;
    let nsusc = parse_slice(&chars, col_nsusc().start, col_nsusc().end).unwrap_or(0.0);
    let time = parse_slice(&chars, col_time().start, col_time().end)?;

    if !temp.is_finite() || !tsusc.is_finite() || !csusc.is_finite() || !time.is_finite() {
        return None;
    }

    let tail_start = col_tail().start.min(n);
    let tail: String = chars[tail_start..].iter().collect::<String>().trim().to_string();

    Some(CurvePoint {
        temp, tsusc, csusc, nsusc, time, tail, raw: None,
    })
}

fn token_row(line: &str) -> Option<CurvePoint> {
    let mut tokens: Vec<f32> = Vec::new();
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        if b[i] == b'-' && i + 1 < b.len() && b[i + 1].is_ascii_digit() {
            i += 1;
        }
        if i < b.len() && b[i].is_ascii_digit() {
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            if i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit() {
                i += 1;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if let Ok(v) = line[start..i].parse::<f32>() {
                tokens.push(v);
            }
        } else {
            i += 1;
        }
    }
    if tokens.len() < 8 {
        return None;
    }
    Some(CurvePoint {
        temp: tokens[0],
        tsusc: tokens[1],
        csusc: tokens[2],
        nsusc: tokens[3],
        time: tokens[7],
        tail: tokens.iter().skip(8).map(|v| v.to_string()).collect::<Vec<_>>().join(" "),
        raw: None,
    })
}

pub fn parse_curve(text: &str) -> CurveData {
    let text = text.replace('\r', "");
    let lines: Vec<&str> = text.split('\n').collect();
    let header = lines.first().map(|s| s.to_string()).unwrap_or_default();

    let mut rows = Vec::new();
    for &line in &lines[1.min(lines.len())..] {
        if line.trim().is_empty() { continue; }
        let raw = Some(line.to_string());
        let mut row = fixed_row(line).or_else(|| token_row(line));
        if let Some(ref mut r) = row {
            r.raw = raw;
        }
        if let Some(r) = row {
            rows.push(r);
        }
    }

    let empty_tag = if header.len() > 68 {
        header[68..].trim().to_string()
    } else {
        String::new()
    };

    CurveData { header, rows, empty_tag }
}

// ------------------------------------------------------------------ record file parsing

pub fn parse_record_file(text: &str) -> Option<RecordEntry> {
    let text = text.replace('\r', "");
    let lines: Vec<&str> = text.split('\n').filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() { return None; }

    let cols: Vec<&str> = lines[0].trim().split_whitespace().collect();
    let idx = |name: &str| cols.iter().position(|c| c.eq_ignore_ascii_case(name));
    let get = |row_str: &str, name: &str| -> Option<String> {
        idx(name)
            .and_then(|i| row_str.split_whitespace().nth(i))
            .map(str::to_string)
    };

    let first = if lines.len() > 1 { lines[1] } else { "" };
    let last = if lines.len() > 1 { lines[lines.len() - 1] } else { "" };

    // Note: the last column, may contain spaces — gather from noteAt onward
    let note_at = idx("Note");
    let note = match note_at {
        Some(na) if na < cols.len() => {
            // reconstruct by finding the character offset of column Note in the trimmed line
            let prefix_width: usize = cols[..na].iter().map(|c| c.len()).sum::<usize>() + na;
            let tl = first.trim();
            if tl.len() > prefix_width { tl[prefix_width..].to_string() } else { String::new() }
        }
        _ => String::new(),
    };

    Some(RecordEntry {
        spec: get(first, "SpecName"),
        mode: get(first, "Mode"),
        field: get(first, "Field").and_then(|s| s.parse::<f64>().ok()),
        freq: get(first, "Freq").and_then(|s| s.parse::<f64>().ok()),
        instrument: get(first, "InstName"),
        note,
        start: {
            let d = get(first, "Date")?;
            let t = get(first, "Time").unwrap_or_else(|| "0:0:0".to_string());
            date_time(&d, &t)
        },
        end: {
            let d = get(last, "Date")?;
            let t = get(last, "Time").unwrap_or_else(|| "0:0:0".to_string());
            date_time(&d, &t)
        },
        points: lines.len() - 1,
    })
}

fn date_time(d: &str, t: &str) -> Option<i64> {
    // Accept dd-mm-yyyy, dd/mm/yyyy, dd.mm.yyyy with 1-2 digit day and month
    let mut parts = d.split(|c| c == '-' || c == '.' || c == '/');
    let day: i32 = parts.next()?.parse().ok()?;
    let mon: i32 = parts.next()?.parse().ok()?;
    let year: i32 = parts.next()?.parse().ok()?;

    let mut tp = t.split(':');
    let hh: u32 = tp.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let mm: u32 = tp.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let ss: u32 = tp.next().and_then(|s| s.parse().ok()).unwrap_or(0);

    let dt = chrono::NaiveDate::from_ymd_opt(year, mon as u32, day as u32)?;
    let ndt = dt.and_hms_opt(hh, mm, ss)?;
    let utc = ndt.and_utc();
    Some(utc.timestamp_millis())
}

// ------------------------------------------------------------------ notes JSON

pub fn parse_notes(text: &str) -> Option<NotesData> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let obj = v.as_object()?;
    let notes_obj = obj.get("notes")?.as_object()?;

    let mut nd = NotesData::default();

    for (k, v) in notes_obj {
        if let Some(s) = v.as_str() {
            if !s.trim().is_empty() {
                nd.notes.insert(k.clone(), s.to_string());
            }
        }
    }

    if let Some(marks_obj) = obj.get("marks").and_then(|v| v.as_object()) {
        for (k, v) in marks_obj {
            if let Some(arr) = v.as_array() {
                let marks: Vec<Mark> = arr.iter().filter_map(|m| {
                    let mo = m.as_object()?;
                    let id = mo.get("id")?.as_str()?.to_string();
                    let i = mo.get("i")?.as_i64()? as i32;
                    if !mo.get("text")?.as_str()?.is_empty() {
                        Some(Mark {
                            id,
                            i,
                            comp: mo.get("comp").and_then(|v| v.as_str()).map(|s| s.to_string()),
                            t: mo.get("t").and_then(|v| v.as_f64()),
                            text: mo["text"].as_str()?.to_string(),
                            ax: mo.get("ax").and_then(|v| v.as_f64()),
                            ay: mo.get("ay").and_then(|v| v.as_f64()),
                        })
                    } else {
                        None
                    }
                }).collect();
                if !marks.is_empty() {
                    nd.marks.insert(k.clone(), marks);
                }
            }
        }
    }

    if let Some(links_obj) = obj.get("links").and_then(|v| v.as_object()) {
        for (k, v) in links_obj {
            if let Some(inner) = v.as_object() {
                let mut entry_map = std::collections::BTreeMap::new();
                for (ik, iv) in inner {
                    if let Some(io) = iv.as_object() {
                        entry_map.insert(ik.clone(), LinkEntry {
                            stem: io.get("stem").and_then(|v| v.as_str()).map(|s| s.to_string()),
                            i: io.get("i").and_then(|v| v.as_i64()).map(|v| v as i32),
                            comp: io.get("comp").and_then(|v| v.as_str()).map(|s| s.to_string()),
                            t: io.get("t").and_then(|v| v.as_f64()),
                        });
                    }
                }
                if !entry_map.is_empty() {
                    nd.links.insert(k.clone(), entry_map);
                }
            }
        }
    }

    if let Some(acks_obj) = obj.get("acks").and_then(|v| v.as_object()) {
        for (k, v) in acks_obj {
            if let Some(inner) = v.as_object() {
                let mut ack_map = std::collections::BTreeMap::new();
                for (ik, iv) in inner {
                    if let Some(s) = iv.as_str() {
                        ack_map.insert(ik.clone(), s.to_string());
                    }
                }
                if !ack_map.is_empty() {
                    nd.acks.insert(k.clone(), ack_map);
                }
            }
        }
    }

    Some(nd)
}

/// Serialize notes to JSON with every non-ASCII character escaped as \uXXXX, CRLF line endings.
pub fn notes_text(file: &NotesData) -> String {
    let mut json = serde_json::Map::new();
    json.insert("app".into(), serde_json::Value::String("TX Studio".into()));
    json.insert(
        "about".into(),
        serde_json::Value::String("Notes per run, plot annotations and links, edited in TX Studio".into()),
    );

    // notes (sorted)
    let mut notes_map = serde_json::Map::new();
    for (k, v) in &file.notes {
        notes_map.insert(k.clone(), serde_json::Value::String(v.clone()));
    }
    json.insert("notes".into(), serde_json::Value::Object(notes_map));

    // marks
    let mut marks_val = serde_json::Map::new();
    for (k, arr) in &file.marks {
        if arr.is_empty() { continue; }
        let items: Vec<serde_json::Value> = arr.iter().map(|m| {
            let mut mo = serde_json::Map::new();
            mo.insert("id".into(), serde_json::Value::String(m.id.clone()));
            mo.insert("i".into(), serde_json::json!(m.i));
            if let Some(ref c) = m.comp {
                mo.insert("comp".into(), serde_json::Value::String(c.clone()));
            }
            if let Some(t) = m.t {
                mo.insert("t".into(), serde_json::json!(t));
            }
            mo.insert("text".into(), serde_json::Value::String(m.text.clone()));
            if let Some(ax) = m.ax {
                mo.insert("ax".into(), serde_json::json!(ax));
            }
            if let Some(ay) = m.ay {
                mo.insert("ay".into(), serde_json::json!(ay));
            }
            serde_json::Value::Object(mo)
        }).collect();
        marks_val.insert(k.clone(), serde_json::Value::Array(items));
    }
    json.insert("marks".into(), serde_json::Value::Object(marks_val));

    // links
    let mut links_val = serde_json::Map::new();
    for (k, inner) in &file.links {
        if inner.is_empty() { continue; }
        let mut imap = serde_json::Map::new();
        for (ik, le) in inner {
            let mut lo = serde_json::Map::new();
            if let Some(ref s) = le.stem {
                lo.insert("stem".into(), serde_json::Value::String(s.clone()));
            }
            if let Some(i) = le.i {
                lo.insert("i".into(), serde_json::json!(i));
            }
            if let Some(ref c) = le.comp {
                lo.insert("comp".into(), serde_json::Value::String(c.clone()));
            }
            if let Some(t) = le.t {
                lo.insert("t".into(), serde_json::json!(t));
            }
            imap.insert(ik.clone(), serde_json::Value::Object(lo));
        }
        links_val.insert(k.clone(), serde_json::Value::Object(imap));
    }
    json.insert("links".into(), serde_json::Value::Object(links_val));

    // acks
    let mut acks_val = serde_json::Map::new();
    for (k, inner) in &file.acks {
        if inner.is_empty() { continue; }
        let mut amap = serde_json::Map::new();
        for (ak, av) in inner {
            amap.insert(ak.clone(), serde_json::Value::String(av.clone()));
        }
        acks_val.insert(k.clone(), serde_json::Value::Object(amap));
    }
    json.insert("acks".into(), serde_json::Value::Object(acks_val));

    let value = serde_json::Value::Object(json);
    let raw = format_separated_json(&value, 2);
    let escaped = ascii_escape(&raw);
    format!("{}\r\n", escaped)
}

/// ASCII-escape every character >= 0x7F as \\uXXXX (lowercase hex).
fn ascii_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        let cp = ch as u32;
        if cp <= 0x7F {
            out.push(ch);
        } else {
            out.push_str(&format!("\\u{:04x}", cp));
        }
    }
    out
}

/// Pretty-print a JSON value with the given indent, producing the same key ordering as serde_json.
fn format_separated_json(value: &serde_json::Value, indent: usize) -> String {
    let mut buf = Vec::new();
    write_json(value, indent, 0, &mut buf);
    String::from_utf8(buf).unwrap_or_default()
}

fn write_json(v: &serde_json::Value, indent: usize, depth: usize, out: &mut Vec<u8>) {
    let pad = " ".repeat(indent * depth);
    let pad1 = " ".repeat(indent * (depth + 1));
    match v {
        serde_json::Value::Null => out.extend_from_slice(b"null"),
        serde_json::Value::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() { out.extend_from_slice(i.to_string().as_bytes()); }
            else { out.extend_from_slice(n.as_f64().unwrap_or(0.0).to_string().as_bytes()); }
        }
        serde_json::Value::String(s) => write_json_string(s, out),
        serde_json::Value::Array(arr) => {
            if arr.is_empty() { out.extend_from_slice(b"[]"); return; }
            out.extend_from_slice(b"[");
            for (i, item) in arr.iter().enumerate() {
                if i > 0 { out.extend_from_slice(b","); }
                out.extend_from_slice(b"\n");
                out.extend_from_slice(pad1.as_bytes());
                write_json(item, indent, depth + 1, out);
            }
            out.extend_from_slice(b"\n");
            out.extend_from_slice(pad.as_bytes());
            out.extend_from_slice(b"]");
        }
        serde_json::Value::Object(obj) => {
            if obj.is_empty() { out.extend_from_slice(b"{}"); return; }
            out.extend_from_slice(b"{");
            for (i, (k, val)) in obj.iter().enumerate() {
                if i > 0 { out.extend_from_slice(b","); }
                out.extend_from_slice(b"\n");
                out.extend_from_slice(pad1.as_bytes());
                write_json_string(k, out);
                out.extend_from_slice(b": ");
                write_json(val, indent, depth + 1, out);
            }
            out.extend_from_slice(b"\n");
            out.extend_from_slice(pad.as_bytes());
            out.extend_from_slice(b"}");
        }
    }
}

fn write_json_string(s: &str, out: &mut Vec<u8>) {
    out.push(b'"');
    for ch in s.chars() {
        match ch {
            '"' => out.extend_from_slice(b"\\\""),
            '\\' => out.extend_from_slice(b"\\\\"),
            '\n' => out.extend_from_slice(b"\\n"),
            '\r' => out.extend_from_slice(b"\\r"),
            '\t' => out.extend_from_slice(b"\\t"),
            c if (c as u32) < 0x20 => {
                out.extend_from_slice(format!("\\u{:04x}", c as u32).as_bytes());
            }
            c => {
                let mut buf = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
    out.push(b'"');
}

// ------------------------------------------------------------------ write curve

fn fmt_f(v: f32, width: usize, decimals: usize) -> String {
    format!("{:>width$.dec$}", v, width = width, dec = decimals)
}

pub fn write_curve(sample: &CurveData, csusc_vals: &[f32], nsusc_vals: &[f32], dry_run_stem: &str) -> String {
    let hdr_base: String = sample.header.chars().take(68).collect();
    let tag: String = if dry_run_stem.len() > 9 {
        dry_run_stem[dry_run_stem.len() - 9..].to_string()
    } else {
        format!("{:>9}", dry_run_stem)
    };
    let header_line = format!("{}{}", hdr_base, tag);
    let mut lines = vec![header_line];

    for (i, row) in sample.rows.iter().enumerate() {
        let raw = match &row.raw {
            Some(r) => r.clone(),
            None => synth_row(row),
        };
        let chars: Vec<char> = raw.chars().collect();
        let n = chars.len();

        // cols 0..15 as-is (TEMP + TSUSC)
        let front: String = chars[..15.min(n)].iter().collect();
        let csusc_s = fmt_f(csusc_vals[i], 10, 2);
        let nsusc_s = fmt_f(nsusc_vals[i], 6, 3);
        let bulks_s = fmt_f(0.0, 12, 1);
        // from col 43 onward as-is (FERRT, FERRB, TIME, tail)
        let back: String = chars[43.min(n)..].iter().collect();

        lines.push(format!("{}{}{}{}{}", front, csusc_s, nsusc_s, bulks_s, back));
    }

    format!("{}\r\n", lines.join("\r\n"))
}

fn synth_row(r: &CurvePoint) -> String {
    format!(
        "{}{}{}{}{}{}{}{}{:>9}",
        fmt_f(r.temp, 6, 1),
        fmt_f(r.tsusc, 9, 1),
        fmt_f(r.csusc, 10, 2),
        fmt_f(r.nsusc, 6, 3),
        fmt_f(0.0f32, 12, 1),
        fmt_f(0.0f32, 9, 1),
        fmt_f(0.0f32, 9, 1),
        fmt_f(r.time, 7, 0),
        ""
    )
}

// ------------------------------------------------------------------ date / run label

fn ymd(t: &str) -> (i32, u32, u32) {
    // Parse YYYYMMDD or YYMMDD → (year, month, day)
    let full = if t.len() == 6 { format!("20{}", t) } else { t.to_string() };
    let y: i32 = full[0..4].parse().unwrap_or(0);
    let m: u32 = full[4..6].parse().unwrap_or(0);
    let d: u32 = full[6..8].parse().unwrap_or(0);
    (y, m, d)
}

pub fn date_from_name(name: &str) -> Option<i64> {
    // Find all 6-digit or 8-digit runs not adjacent to another digit
    let mut hits: Vec<&str> = Vec::new();
    let bytes = name.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < len && bytes[i].is_ascii_digit() { i += 1; }
            let run = &name[start..i];
            // check boundaries: no digit immediately before or after
            let before_ok = start == 0 || !bytes[start - 1].is_ascii_digit();
            let after_ok = i >= len || !bytes[i].is_ascii_digit();
            if before_ok && after_ok && (run.len() == 6 || run.len() == 8) {
                hits.push(run);
            }
        } else {
            i += 1;
        }
    }

    // Take the last hit
    let last = hits.pop()?;
    let (y, m, d) = ymd(last);
    if y < 2000 || y > 2099 || m < 1 || m > 12 || d < 1 || d > 31 {
        return None;
    }
    // Validate with chrono (checks month/day range)
    let date = chrono::NaiveDate::from_ymd_opt(y, m, d)?;
    let ndt = date.and_hms_opt(12, 0, 0)?;
    Some(ndt.and_utc().timestamp_millis())
}

fn ymd_str(t_ms: i64, full_year: bool) -> String {
    let dt = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(t_ms)
        .map(|d| d.naive_utc());
    match dt {
        Some(ndt) => {
            let y = ndt.format("%Y").to_string();
            if full_year {
                format!("{}{:02}{:02}", y, ndt.month(), ndt.day())
            } else {
                format!("{}{:02}{:02}", &y[2..], ndt.month(), ndt.day())
            }
        }
        None => String::new(),
    }
}

pub fn holder_dir_name(t_ms: i64) -> String {
    format!("TX_holder_correction_{}", ymd_str(t_ms, true))
}

pub fn holder_file_stem(kind: &Kind, t_ms: i64) -> String {
    match kind {
        Kind::HT => format!("DRHOTSTUFF{}", ymd_str(t_ms, false)),
        Kind::LT => format!("MRFREEZE{}", ymd_str(t_ms, true)),
    }
}

pub struct RunLabelResult {
    pub spec: String,
    pub piece: String,
    pub run: String,
}

fn strip_tx_suffix(s: &str) -> String {
    let lower = s.to_lowercase();
    if lower.ends_with("_tx_raw") || lower.ends_with("_tx_corr") {
        s[..s.len() - 7].to_string()
    } else if lower.ends_with("_raw") || lower.ends_with("_corr") {
        s[..s.len() - 5].to_string()
    } else if lower.ends_with("_tx") {
        s[..s.len() - 3].to_string()
    } else {
        s.to_string()
    }
}

pub fn run_label(stem: &str, folder_name: &str) -> RunLabelResult {
    let folder_spec = strip_tx_suffix(folder_name);
    let spec: String;
    let rest: &str;

    if !folder_spec.is_empty() && stem.to_lowercase().starts_with(&format!("{}-", folder_spec.to_lowercase())) {
        spec = folder_spec.clone();
        rest = &stem[folder_spec.len() + 1..]; // skip the '-'
    } else if let Some(pos) = stem.find(|c| c == '-' || c == ' ') {
        // Split on the first '-' or space; when it is a '-', `rest` already
        // follows it (e.g. "AB24CD101-27H1" -> spec "AB24CD101", rest "27H1").
        spec = stem[..pos].to_string();
        rest = &stem[pos + 1..];
    } else {
        spec = String::new();
        rest = stem;
    }

    // Try to extract run code [HL]\d+ at end of rest
    let re = regex_lite(rest);
    match re {
        Some((piece, run_code)) => RunLabelResult {
            spec,
            piece,
            run: run_code.to_uppercase(),
        },
        None => RunLabelResult {
            spec,
            piece: rest.to_string(),
            run: String::new(),
        },
    }
}

/// Extract the trailing [HL]\d+ from `s`, returning (everything before it, the code).
fn regex_lite(s: &str) -> Option<(String, &str)> {
    let bytes = s.as_bytes();
    if bytes.is_empty() { return None; }
    // Scan backwards for a run code [HL]\d+ at the end
    let mut i = bytes.len();
    // skip trailing digits
    while i > 0 && bytes[i - 1].is_ascii_digit() { i -= 1; }
    if i == 0 || i == bytes.len() { return None; }
    // check for H or L before those digits
    let c = (bytes[i - 1] as char).to_ascii_uppercase();
    if c != 'H' && c != 'L' { return None; }
    i -= 1;
    // The run code starts at byte `i` (the H/L)
    // Optionally preceded by '-' or ' '
    let mut code_start = i;
    if code_start > 0 && (bytes[code_start - 1] == b'-' || bytes[code_start - 1] == b' ') {
        code_start -= 1;
    }
    if code_start == 0 { return None; } // need at least one char before the run code
    let piece = &s[..code_start];
    if piece.is_empty() { return None; }
    Some((piece.to_string(), &s[i..]))
}

// ------------------------------------------------------------------ run rank

pub fn run_rank(code: &str) -> i32 {
    let upper = code.to_uppercase();
    if upper.len() >= 2 {
        let prefix = &upper[..1];
        if (prefix == "L" || prefix == "H") && upper[1..].chars().all(|c| c.is_ascii_digit()) {
            if let Ok(n) = upper[1..].parse::<i32>() {
                return n * 2 + if prefix == "H" { 1 } else { 0 };
            }
        }
    }
    1_000_000
}

// ------------------------------------------------------------------ run grouping

pub fn run_id(p: &str) -> String {
    let dir = dirname(p);
    let sep = sep_of(p);
    let ms = main_stem(p);
    let ext = ext_of(p);
    format!("{}{}{}{}", dir, sep, loose(&ms), ext).to_lowercase()
}

pub fn group_runs(paths: &[String]) -> Vec<RunGroup> {
    use std::collections::HashMap;

    let mut map: HashMap<String, RunGroup> = HashMap::new();
    // Track insertion order via a separate vec of keys
    let mut order: Vec<String> = Vec::new();

    for p in paths {
        if !is_curve_file(p) { continue; }
        let key = run_id(p);
        let dir = dirname(p);
        let stem = main_stem(p);
        let kind = kind_of(p);

        let entry = map.entry(key.clone()).or_insert_with(|| {
            order.push(key.clone());
            RunGroup {
                id: key.clone(),
                dir: dir.clone(),
                stem: stem.clone(),
                kind,
                main: None,
                im: None,
            }
        });

        // Use the entry's own dir (set on first insert)
        if is_im(p) {
            if entry.im.is_none() { entry.im = Some(p.clone()); }
        } else {
            if entry.main.is_none() {
                entry.main = Some(p.clone());
                entry.stem = main_stem(p);
            }
        }
    }

    let mut result: Vec<RunGroup> = order.iter().filter_map(|k| map.remove(k)).collect();
    // Orphan _Im files become their own run
    for r in &mut result {
        if r.main.is_none() && r.im.is_some() {
            let im = r.im.take().unwrap();
            r.main = Some(im);
            r.stem = main_stem(r.main.as_ref().unwrap());
        }
    }
    result
}

// ------------------------------------------------------------------ dry-run detection

fn has_dry_name(stem: &str) -> bool {
    let lower = stem.to_lowercase();
    ["hotstuff", "freez", "frosty", "empty"]
        .iter()
        .any(|p| lower.contains(p))
        || (lower.contains("dry") && has_separator_between(&lower, "dry", "run"))
        || lower.contains("blank")
}

fn has_dry_name_run(stem: &str) -> bool {
    // More precise check for dry[ _-]?run pattern
    let lower = stem.to_lowercase();
    if !find_pattern(&lower, "dry") {
        return false;
    }
    // after "dry" comes optional separator then "run"
    match lower.rfind("dry") {
        Some(pos) => {
            let after = &lower[pos + 3..];
            if after.starts_with('_') || after.starts_with('-') || after.starts_with(' ') {
                after
                    .trim_start_matches(|c: char| c == '_' || c == '-' || c == ' ')
                    .starts_with("run")
            } else {
                after.starts_with("run")
            }
        }
        None => false,
    }
}

fn find_pattern(s: &str, pat: &str) -> bool {
    s.contains(pat)
}

fn has_separator_between(haystack: &str, before: &str, after: &str) -> bool {
    // Check if "dry" and "run" are separated by optional [ _-]
    let lower = haystack;
    if let Some(pos) = lower.find(before) {
        let rest = &lower[pos + before.len()..];
        if let Some(a_pos) = rest.find(after) {
            let between = &rest[..a_pos];
            return between.is_empty() || between.chars().all(|c| c == '_' || c == '-' || c == ' ');
        }
    }
    false
}

fn is_dry_dir(basename_str: &str) -> bool {
    let lower = basename_str.to_lowercase();
    ["holder", "empty", "blank"].iter().any(|p| lower.contains(p))
        || has_separator_between(&lower, "dry", "run")
        || (lower.contains("dry") && (lower.contains("run") || lower.contains("_r") || lower.contains("-r")))
}

pub fn looks_like_dry_run(run: &RunGroup, note: Option<&str>) -> bool {
    if let Some(n) = note {
        if n.trim().eq_ignore_ascii_case("empty") {
            return true;
        }
    }
    if has_dry_name(&run.stem) || has_dry_name_run(&run.stem) {
        return true;
    }
    // Check directory: basename(run.dir) or basename(dirname(run.dir))
    let dir_base = basename(&run.dir);
    let parent_dir = dirname(&run.dir);
    let parent_base = if parent_dir.is_empty() { "" } else { basename(&parent_dir) };

    is_dry_dir(dir_base) || is_dry_dir(parent_base)
}

// ------------------------------------------------------------------ specimen subdirs (utility)

pub struct SpecimenSubdirs {
    pub spec: String,
    pub raw: String,
    pub corr: String,
}

pub fn specimen_subdirs(folder_name: &str) -> SpecimenSubdirs {
    let lower = folder_name.to_lowercase();
    let spec = if lower.ends_with("_tx") {
        &folder_name[..folder_name.len() - 3]
    } else {
        folder_name
    };
    SpecimenSubdirs {
        spec: spec.to_string(),
        raw: format!("{}_TX_raw", spec),
        corr: format!("{}_TX_corr", spec),
    }
}

pub fn missing_letters(file_spec: &str, folder_spec: &str) -> bool {
    let a = file_spec.to_lowercase();
    let b = folder_spec.to_lowercase();
    if a.is_empty() || a.len() >= b.len() || b.len() - a.len() > 3 {
        return false;
    }
    // Check if `a` is a subsequence of `b` (all chars of `a` appear in order within `b`)
    let mut ai = 0;
    for &bc in b.as_bytes() {
        if ai < a.len() && bc == a.as_bytes()[ai] {
            ai += 1;
        }
    }
    ai == a.len()
}

// ------------------------------------------------------------------ find_record_path

pub fn find_record_path(curve_path: &str, sibling_paths: &[String]) -> Option<String> {
    let want = if ext_of(curve_path) == ".cur" { ".kht" } else { ".klt" };
    let key = loose(&main_stem(curve_path));
    let dir_lower = dirname(curve_path).to_lowercase();

    let mut hit: Option<String> = None;
    for p in sibling_paths {
        if ext_of(p) != want { continue; }
        if dirname(p).to_lowercase() != dir_lower { continue; }
        if stem_of(p) == main_stem(curve_path) {
            return Some(p.clone()); // exact match
        }
        if loose(&stem_of(p)) == key && hit.is_none() {
            hit = Some(p.clone());
        }
    }
    hit
}

// =========================================================================
// TESTS
// =========================================================================
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    // ---- date_from_name -----------------------------------------------------------
    fn iso_date(t: i64) -> String {
        chrono::DateTime::<chrono::Utc>::from_timestamp_millis(t)
            .map(|d| d.naive_utc().format("%Y-%m-%d").to_string())
            .unwrap_or_default()
    }

    #[test]
    fn test_date_from_name_8_digit() {
        assert_eq!(iso_date(date_from_name("20261013").unwrap()), "2026-10-13");
    }

    #[test]
    fn test_date_from_name_6_digit() {
        assert_eq!(iso_date(date_from_name("TX_holder_correction_260901").unwrap()), "2026-09-01");
    }

    #[test]
    fn test_date_from_name_last_hit_wins() {
        assert_eq!(iso_date(date_from_name("TX_holder_correction_2026_260224").unwrap()), "2026-02-24");
    }

    #[test]
    fn test_date_from_name_no_match() {
        assert!(date_from_name("AB24CD105-1H1").is_none());
    }

    #[test]
    fn test_date_from_name_invalid_month() {
        // 20261399: m=13 invalid
        assert!(date_from_name("20261399").is_none());
    }

    // ---- holder names -------------------------------------------------------------
    #[test]
    fn test_holder_dir_and_file_names() {
        let t = date_from_name("20261013").unwrap();
        assert_eq!(holder_dir_name(t), "TX_holder_correction_20261013");
        assert_eq!(holder_file_stem(&Kind::HT, t), "DRHOTSTUFF261013");
        assert_eq!(holder_file_stem(&Kind::LT, t), "MRFREEZE20261013");
    }

    // ---- specimen subdirs ---------------------------------------------------------
    #[test]
    fn test_specimen_subdirs() {
        let s = specimen_subdirs("AB24CD105_TX");
        assert_eq!(s.spec, "AB24CD105");
        assert_eq!(s.raw, "AB24CD105_TX_raw");
        assert_eq!(s.corr, "AB24CD105_TX_corr");
    }

    // ---- missing letters ----------------------------------------------------------
    #[test]
    fn test_missing_letters() {
        assert!(missing_letters("AB24105", "AB24CD105"));
        assert!(!missing_letters("AB24CD105", "AB24CD105"));
        assert!(!missing_letters("XY26005", "AB24CD105"));
    }

    // ---- fixed-width parse --------------------------------------------------------
    #[test]
    fn test_parse_curve_touching_columns() {
        let txt = concat!(
            "  TEMP    TSUSC     CSUSC NSUSC       BULKS    FERRT    FERRB   TIMERHOTSTUFF\n",
            "  26.6    -43.7     -0.66-0.019         0.0      0.0      0.0      0      0.0\n",
        );
        let c = parse_curve(txt);
        assert_eq!(c.rows.len(), 1);
        assert!((c.rows[0].csusc - (-0.66)).abs() < 1e-4);
        assert!((c.rows[0].nsusc - (-0.019)).abs() < 1e-4);
        assert_eq!(c.empty_tag, "RHOTSTUFF");
    }

    #[test]
    fn test_parse_curve_token_fallback() {
        // A line that doesn't fit fixed-width but has 8+ tokens
        let txt = "\
HEADER\n\
26.6 -43.7 -0.66 -0.019 0.0 0.0 0.0 0 extra\n";
        let c = parse_curve(txt);
        assert_eq!(c.rows.len(), 1);
        assert!((c.rows[0].temp - 26.6).abs() < 1e-3);
    }

    // ---- run labels ---------------------------------------------------------------
    #[test]
    fn test_run_label_with_folder() {
        let r = run_label("AB24CD101-27H1", "AB24CD101_TX_raw");
        assert_eq!(r.spec, "AB24CD101");
        assert_eq!(r.piece, "27");
        assert_eq!(r.run, "H1");
    }

    #[test]
    fn test_run_label_compound() {
        let r = run_label("AB24CD115-22+23-L2", "AB24CD115_TX_raw");
        assert_eq!(r.spec, "AB24CD115");
        assert_eq!(r.piece, "22+23");
        assert_eq!(r.run, "L2");
    }

    #[test]
    fn test_run_label_from_filename() {
        let r = run_label("AB24CD112-30SH1", "any folder");
        assert_eq!(r.spec, "AB24CD112");
        assert_eq!(r.piece, "30S");
        assert_eq!(r.run, "H1");
    }

    #[test]
    fn test_run_label_dash_in_piece() {
        let r = run_label("AB24CD101-9-10L2", "any folder");
        assert_eq!(r.spec, "AB24CD101");
        assert_eq!(r.piece, "9-10");
        assert_eq!(r.run, "L2");
    }

    // ---- run rank -----------------------------------------------------------------
    #[test]
    fn test_run_rank_order() {
        let mut codes = vec!["L2", "H1", "X", "L1", "H2"];
        codes.sort_by_key(|&c| run_rank(c));
        assert_eq!(codes, vec!["L1", "H1", "L2", "H2", "X"]);
    }

    // ---- dry-run detection --------------------------------------------------------
    #[test]
    fn test_looks_like_dry_run_name() {
        let r = RunGroup {
            id: "x".into(), dir: "C:/d/AB24CD105_TX".into(),
            stem: "DRHOTSTUFF261013".into(), kind: Kind::HT,
            main: None, im: None,
        };
        assert!(looks_like_dry_run(&r, None));

        let r2 = RunGroup {
            id: "x".into(), dir: "C:/d/AB24CD105_TX".into(),
            stem: "MRFREEZE20261013".into(), kind: Kind::LT,
            main: None, im: None,
        };
        assert!(looks_like_dry_run(&r2, None));
    }

    #[test]
    fn test_looks_like_dry_run_note() {
        let r = RunGroup {
            id: "x".into(), dir: "C:/d/something".into(),
            stem: "SAMPLE1H1".into(), kind: Kind::HT,
            main: None, im: None,
        };
        assert!(looks_like_dry_run(&r, Some("EMPTY")));
    }

    #[test]
    fn test_looks_like_dry_run_dir() {
        let r = RunGroup {
            id: "x".into(), dir: "C:/d/holder_corrections/20261013".into(),
            stem: "20261013_HT".into(), kind: Kind::HT,
            main: None, im: None,
        };
        assert!(looks_like_dry_run(&r, None));

        let r2 = RunGroup {
            id: "x".into(), dir: "C:/d/AB24CD105_TX".into(),
            stem: "AB24CD105-1H1".into(), kind: Kind::HT,
            main: None, im: None,
        };
        assert!(!looks_like_dry_run(&r2, None));
    }

    // ---- group_runs ----------------------------------------------------------------
    #[test]
    fn test_group_runs_separators() {
        let base = r"C:\d\";
        let paths: Vec<String> = vec![
            format!("{}X-13+15+16-L1.clw", base),
            format!("{}X-13+15+16L1_Im.clw", base),
            format!("{}X-6H1.cur", base),
            format!("{}X-6H1_Im.cur", base),
        ];
        let runs = group_runs(&paths);
        assert_eq!(runs.len(), 2);

        let lt = runs.iter().find(|r| r.kind == Kind::LT).unwrap();
        assert!(lt.main.as_ref().unwrap().ends_with("X-13+15+16-L1.clw"));
        assert!(lt.im.as_ref().unwrap().ends_with("X-13+15+16L1_Im.clw"));
        assert_eq!(lt.stem, "X-13+15+16-L1");

        let ht = runs.iter().find(|r| r.kind == Kind::HT).unwrap();
        assert!(ht.main.as_ref().unwrap().ends_with("X-6H1.cur"));
        assert!(ht.im.as_ref().unwrap().ends_with("X-6H1_Im.cur"));
    }

    // ---- notes round-trip ---------------------------------------------------------
    #[test]
    fn test_notes_round_trip() {
        let mut file = NotesData::default();
        file.notes.insert(
            "AB24CD101-27H1".to_string(),
            "paramagnetic; pyrite \u{2192} magnetite".to_string(),
        );

        file.marks.insert(
            "AB24CD101-27H1".to_string(),
            vec![Mark {
                id: "a1".to_string(),
                i: 66,
                comp: Some("in".to_string()),
                t: Some(365.0),
                text: "magnetite \u{2248} 365 \u{00B0}C".to_string(),
                ax: Some(-40.0),
                ay: Some(-60.0),
            }],
        );

        let mut inner = BTreeMap::new();
        inner.insert(
            "pyrite \u{2192} magnetite".to_string(),
            LinkEntry {
                stem: Some("AB24CD101-27H1".to_string()),
                i: Some(107),
                comp: Some("in".to_string()),
                t: Some(564.4),
            },
        );
        file.links.insert("AB24CD101-27H1".to_string(), inner);

        let mut amap = BTreeMap::new();
        amap.insert("range".to_string(), "MRFREEZE20260901".to_string());
        file.acks.insert("AB24CD101-27L1".to_string(), amap);

        let text = notes_text(&file);

        // ASCII only
        assert!(text.chars().all(|c| (c as u32) < 128), "output should be pure ASCII");

        // Round-trip
        let back = parse_notes(&text).expect("parse_notes round-trip");
        assert_eq!(back.notes.get("AB24CD101-27H1").unwrap(),
                   "paramagnetic; pyrite \u{2192} magnetite");
        let marks = back.marks.get("AB24CD101-27H1").unwrap();
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].id, "a1");
        assert_eq!(marks[0].i, 66);
        assert_eq!(marks[0].text, "magnetite \u{2248} 365 \u{00B0}C");

        let links = back.links.get("AB24CD101-27H1").unwrap();
        let le = &links["pyrite \u{2192} magnetite"];
        assert_eq!(le.stem.as_deref(), Some("AB24CD101-27H1"));
        assert_eq!(le.i, Some(107));

        let acks = back.acks.get("AB24CD101-27L1").unwrap();
        assert_eq!(acks.get("range").unwrap(), "MRFREEZE20260901");
    }

    #[test]
    fn test_notes_old_file_without_new_fields() {
        let old = r#"{"app":"TX Studio","notes":{"AB24CD101-27":"old"}}"#;
        let back = parse_notes(old).expect("parse old-format notes");
        assert_eq!(back.notes.get("AB24CD101-27").unwrap(), "old");
        assert!(back.marks.is_empty());
        assert!(back.links.is_empty());
        assert!(back.acks.is_empty());
    }

    #[test]
    fn test_parse_notes_not_a_notes_file() {
        assert!(parse_notes(r#"{"something":"else"}"#).is_none());
    }

    // ---- decode_cp1252_or_latin1 --------------------------------------------------
    #[test]
    fn test_decode_mixed_encoding() {
        // Byte 0xE9 is 'é' in both Latin-1 and Windows-1252
        let bytes = vec![0x48, 0x65, 0x6C, 0x6C, 0x6F, 0xE9]; // "Helloé"
        assert_eq!(decode_cp1252_or_latin1(&bytes), "Hello\u{E9}");

        // Byte 0x92 is ' (right single quote) in Windows-1252 but not mapped in Latin-1
        let bytes2 = vec![0x61, 0x92];
        assert_eq!(decode_cp1252_or_latin1(&bytes2), "a\u{2019}");
    }

    // ---- path utilities -----------------------------------------------------------
    #[test]
    fn test_basename_and_dirname() {
        assert_eq!(basename("C:\\dir\\file.cur"), "file.cur");
        assert_eq!(basename("/dir/file.clw"), "file.clw");
        assert_eq!(dirname("C:\\dir\\file.cur"), "C:\\dir");
        assert_eq!(dirname("/dir/file.clw"), "/dir");
    }

    // ---- write_curve round-trip ---------------------------------------------------
    #[test]
    fn test_write_and_parse_round_trip() {
        let txt = concat!(
            "  TEMP    TSUSC     CSUSC NSUSC       BULKS    FERRT    FERRB   TIME EMPTYTAG\n",
            "  26.6    -43.7     -0.66-0.019         0.0      0.0      0.0      0      0.0\n",
        );
        let sample = parse_curve(txt);
        assert_eq!(sample.rows.len(), 1);

        let csusc = vec![1.23f32];
        let nsusc = vec![0.456f32];
        let out = write_curve(&sample, &csusc, &nsusc, "HOTSTUFF");
        let back = parse_curve(&out);

        assert_eq!(back.rows.len(), sample.rows.len());
        assert!(back.empty_tag.ends_with("HOTSTUFF"));
        // Verify untouched columns survived
        assert!((back.rows[0].temp - 26.6).abs() < 1e-3);
        assert!((back.rows[0].tsusc - (-43.7)).abs() < 1e-3);
        assert!((back.rows[0].csusc - 1.23).abs() < 1e-2);
    }

    // ---- find_record_path ---------------------------------------------------------
    #[test]
    fn test_find_record_path_loose_match() {
        let curve = r"C:\d\AB24CD117-13+15+16-L1.clw";
        let siblings: Vec<String> = vec![
            r"C:\d\AB24CD11713+15+16L1.KLT".to_string(),
        ];
        let result = find_record_path(curve, &siblings);
        assert!(result.is_some());
    }

    #[test]
    fn test_find_record_path_exact() {
        let curve = r"C:\d\SAMPLE.cur";
        let siblings: Vec<String> = vec![
            r"C:\d\SAMPLE.KHT".to_string(),
        ];
        let result = find_record_path(curve, &siblings);
        assert!(result.is_some());
    }
}

#[cfg(test)]
mod dbg {
    #[test]
    fn dbg_row() {
        let txt = "\
  TEMP    TSUSC     CSUSC NSUSC       BULKS    FERRT    FERRB   TIMERHOTSTUFF\n\
  26.6    -43.7     -0.66-0.019         0.0      0.0      0.0      0      0.0\n";
        let c = super::parse_curve(txt);
        eprintln!("header={:?} rows={} tag={:?}", c.header, c.rows.len(), c.empty_tag);
    }
}
