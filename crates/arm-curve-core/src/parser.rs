//! Parsers for AGICO REMA6W `.jr6` and `.txt` remanence files.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RemanenceStep {
    pub index: usize,
    pub file_order: usize,
    pub specimen: String,
    pub step_tag: String,
    pub x_field: f64,
    pub mx: f64,
    pub my: f64,
    pub mz: f64,
    pub modulus: f64,
    pub decl: Option<f64>,
    pub incl: Option<f64>,
    pub prec_deg: Option<f64>,
    pub prec_pct: Option<f64>,
    pub acq_mode: String,
    pub date_str: String,
    pub sub_positions: Vec<String>,
}

impl RemanenceStep {
    /// Magnitude perpendicular to Z (X-Y plane), in A/m.
    pub fn m_xy(&self) -> f64 {
        self.mx.hypot(self.my)
    }
}

#[derive(Debug, Clone)]
pub struct Dataset {
    pub source_path: PathBuf,
    pub companion_txt: Option<PathBuf>,
    pub specimen_order: Vec<String>,
    pub specimens: HashMap<String, Vec<RemanenceStep>>,
    pub x_source_note: String,
    pub suggested_x_unit: String,
}

#[derive(Debug, Clone, Copy)]
pub struct XPreset {
    pub name: &'static str,
    pub unit: &'static str,
    pub values: Option<&'static [f64]>,
}

const DC_11: &[f64] = &[0.0, 5.0, 10.0, 20.0, 40.0, 60.0, 100.0, 200.0, 300.0, 400.0, 500.0];
const DC_8: &[f64] = &[0.0, 25.0, 50.0, 100.0, 200.0, 300.0, 400.0, 500.0];
const AC_14: &[f64] = &[0.0, 5.0, 10.0, 15.0, 20.0, 25.0, 30.0, 40.0, 50.0, 70.0, 90.0, 120.0, 150.0, 200.0];
const AFD_13: &[f64] = &[0.0, 5.0, 10.0, 15.0, 20.0, 30.0, 40.0, 50.0, 70.0, 90.0, 120.0, 150.0, 200.0];

pub const X_PRESETS: &[XPreset] = &[
    XPreset { name: "Auto from step tags", unit: "auto", values: None },
    XPreset { name: "Step Index (1..N)", unit: "step", values: None },
    XPreset { name: "M3Ore DC Bias 11-pt (0..500 µT)", unit: "µT", values: Some(DC_11) },
    XPreset { name: "M3Ore DC Bias 8-pt (0..500 µT)", unit: "µT", values: Some(DC_8) },
    XPreset { name: "M3Ore AC Acq 14-pt (0..200 mT)", unit: "mT", values: Some(AC_14) },
    XPreset { name: "M3Ore NRM AFD 13-pt (0..200 mT)", unit: "mT", values: Some(AFD_13) },
];

pub fn decode_cp1252(bytes: &[u8]) -> String {
    if let Ok(utf8) = std::str::from_utf8(bytes) {
        return utf8.replace('\0', "");
    }
    const CP1252_80_9F: [char; 32] = [
        '\u{20AC}', '\u{FFFD}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
        '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{FFFD}', '\u{017D}', '\u{FFFD}',
        '\u{FFFD}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
        '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{FFFD}', '\u{017E}', '\u{0178}',
    ];
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        match b {
            0x00 => {}
            0x01..=0x7F => out.push(b as char),
            0x80..=0x9F => out.push(CP1252_80_9F[(b - 0x80) as usize]),
            0xA0..=0xFF => out.push(char::from(b)),
        }
    }
    out
}

pub fn fmt_compact(v: f64) -> String {
    if !v.is_finite() {
        return "—".to_string();
    }
    if v == 0.0 {
        return "0".to_string();
    }
    let abs = v.abs();
    if (1e-4..1e6).contains(&abs) {
        let s = format!("{:.6}", v);
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s == "-0" {
            "0".to_string()
        } else {
            s.to_string()
        }
    } else {
        format!("{:.4e}", v)
    }
}

fn vec_to_decl_incl(mx: f64, my: f64, mz: f64) -> (f64, f64) {
    let horiz = mx.hypot(my);
    let mag = horiz.hypot(mz);
    if mag == 0.0 {
        return (0.0, 0.0);
    }
    let decl = my.atan2(mx).to_degrees().rem_euclid(360.0);
    let incl = (mz / mag).clamp(-1.0, 1.0).asin().to_degrees();
    (decl, incl)
}

#[derive(Debug, Clone)]
pub struct Jr6Record {
    pub file_order: usize,
    pub specimen: String,
    pub step_tag: String,
    pub mx: f64,
    pub my: f64,
    pub mz: f64,
    pub modulus: f64,
    pub decl: f64,
    pub incl: f64,
}

pub fn parse_jr6_line(line: &str, file_order: usize) -> Option<Jr6Record> {
    let raw = line.trim_end_matches(&['\r', '\n'][..]);
    if raw.trim().is_empty() {
        return None;
    }
    let chars: Vec<char> = raw.chars().collect();
    if chars.len() < 40 {
        return None;
    }
    let slice_str = |start: usize, end: usize| -> String {
        chars[start..end].iter().collect::<String>().trim().to_string()
    };
    let name = slice_str(0, 10);
    let step_tag = slice_str(10, 18);
    let x: f64 = slice_str(18, 24).parse().ok()?;
    let y: f64 = slice_str(24, 30).parse().ok()?;
    let z: f64 = slice_str(30, 36).parse().ok()?;
    let exp: i32 = slice_str(36, 40).parse().ok()?;

    let scale = 10.0_f64.powi(exp);
    let mx = x * scale;
    let my = y * scale;
    let mz = z * scale;
    let modulus = (mx * mx + my * my + mz * mz).sqrt();
    let (decl, incl) = vec_to_decl_incl(mx, my, mz);

    Some(Jr6Record {
        file_order,
        specimen: name,
        step_tag,
        mx,
        my,
        mz,
        modulus,
        decl,
        incl,
    })
}

#[derive(Debug, Clone, Default)]
pub struct TxtBlock {
    pub specimen: String,
    pub step_tag: String,
    pub date_str: String,
    pub exp: i32,
    pub acq_mode: String,
    pub mx: Option<f64>,
    pub my: Option<f64>,
    pub mz: Option<f64>,
    pub modulus: Option<f64>,
    pub prec_deg: Option<f64>,
    pub prec_pct: Option<f64>,
    pub decl: Option<f64>,
    pub incl: Option<f64>,
    pub sub_positions: Vec<String>,
}

fn parse_txt_header(line: &str) -> Option<(String, String, String)> {
    let trimmed = line.trim();
    let slash_pos = trimmed.find('/')?;
    let left = trimmed[..slash_pos].trim();
    let right = trimmed[slash_pos + 1..].trim();
    if left.is_empty() || left.contains(char::is_whitespace) {
        return None;
    }
    let mut right_parts = right.split_whitespace();
    let step_tag = right_parts.next()?;
    let date_str = right_parts.next().unwrap_or("");
    if !date_str.is_empty() {
        // Optional date DD-MM-YYYY; ensure no extra non-date tokens
        if right_parts.next().is_some() {
            return None;
        }
        let is_date = date_str.len() == 10
            && &date_str[2..3] == "-"
            && &date_str[5..6] == "-"
            && date_str.chars().enumerate().all(|(i, c)| i == 2 || i == 5 || c.is_ascii_digit());
        if !is_date {
            return None;
        }
    }
    Some((left.to_string(), step_tag.to_string(), date_str.to_string()))
}

fn parse_txt_exp(line: &str) -> Option<(i32, String)> {
    let trimmed = line.trim_start();
    if !trimmed.starts_with('E') && !trimmed.starts_with('e') {
        return None;
    }
    let rest = trimmed[1..].trim_start();
    let mut end_num = 0;
    for (idx, ch) in rest.char_indices() {
        if idx == 0 && (ch == '+' || ch == '-') {
            end_num = idx + ch.len_utf8();
        } else if ch.is_ascii_digit() {
            end_num = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if end_num == 0 {
        return None;
    }
    let exp: i32 = rest[..end_num].parse().ok()?;
    let tail = &rest[end_num..];
    let mx_pos = tail.to_ascii_uppercase().find("M(X)")?;
    let acq_mode = tail[..mx_pos].trim().to_string();
    Some((exp, acq_mode))
}

fn parse_txt_modulus(line: &str) -> Option<(f64, f64, f64)> {
    let lower = line.to_ascii_lowercase();
    let mod_idx = lower.find("modulus")?;
    let after_mod = line[mod_idx + "modulus".len()..].trim_start();
    let mut parts = after_mod.split_whitespace();
    let mod_val: f64 = parts.next()?.parse().ok()?;
    let _am = parts.next()?; // A/m
    let prec_kw = parts.next()?;
    if !prec_kw.eq_ignore_ascii_case("prec") {
        return None;
    }
    let deg_tok = parts.next()?.trim_end_matches('°');
    let pct_tok = parts.next()?.trim_end_matches('%');
    Some((mod_val, deg_tok.parse().ok()?, pct_tok.parse().ok()?))
}

fn parse_txt_spec_dir(line: &str) -> Option<(f64, f64)> {
    let upper = line.to_ascii_uppercase();
    let idx = upper.find("SPEC.")?;
    let rest = line[idx + "SPEC.".len()..].trim_start();
    let s_rest = rest
        .strip_prefix("S.")
        .or_else(|| rest.strip_prefix("s."))?
        .trim_start();
    let mut parts = s_rest.split_whitespace();
    let decl: f64 = parts.next()?.parse().ok()?;
    let incl: f64 = parts.next()?.parse().ok()?;
    Some((decl, incl))
}

pub fn parse_txt_blocks(path: &Path) -> Vec<TxtBlock> {
    let bytes = fs::read(path).unwrap_or_default();
    let text = decode_cp1252(&bytes);
    let mut blocks = Vec::new();
    let mut cur: Option<TxtBlock> = None;

    for line in text.lines() {
        if let Some((specimen, step_tag, date_str)) = parse_txt_header(line) {
            if let Some(prev) = cur.take() {
                blocks.push(prev);
            }
            cur = Some(TxtBlock {
                specimen,
                step_tag,
                date_str,
                ..Default::default()
            });
            continue;
        }
        let Some(blk) = cur.as_mut() else {
            continue;
        };

        if let Some((exp, acq_mode)) = parse_txt_exp(line) {
            blk.exp = exp;
            blk.acq_mode = acq_mode;
            continue;
        }

        let stripped = line.trim();
        let mut chars = stripped.chars();
        if let (Some(c0), Some(c1)) = (chars.next(), chars.next()) {
            if ('1'..='6').contains(&c0) && c1.is_whitespace() {
                blk.sub_positions.push(stripped.to_string());
                continue;
            }
        }

        if stripped.starts_with("MEAN") {
            let parts: Vec<&str> = stripped.split_whitespace().collect();
            if parts.len() >= 4 {
                if let (Ok(x), Ok(y), Ok(z)) = (
                    parts[1].parse::<f64>(),
                    parts[2].parse::<f64>(),
                    parts[3].parse::<f64>(),
                ) {
                    let scale = 10.0_f64.powi(blk.exp);
                    blk.mx = Some(x * scale);
                    blk.my = Some(y * scale);
                    blk.mz = Some(z * scale);
                }
            }
            continue;
        }

        if let Some((modulus, prec_deg, prec_pct)) = parse_txt_modulus(line) {
            blk.modulus = Some(modulus);
            blk.prec_deg = Some(prec_deg);
            blk.prec_pct = Some(prec_pct);
            continue;
        }

        if let Some((decl, incl)) = parse_txt_spec_dir(line) {
            blk.decl = Some(decl);
            blk.incl = Some(incl);
            continue;
        }
    }

    if let Some(last) = cur.take() {
        blocks.push(last);
    }
    blocks
}

fn extract_numbers(s: &str) -> Vec<f64> {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let is_sign = (b == b'+' || b == b'-') && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit();
        if is_sign || b.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if let Ok(v) = s[start..i].parse::<f64>() {
                out.push(v);
            }
        } else {
            i += 1;
        }
    }
    out
}

pub fn infer_x_from_tags(steps: &[RemanenceStep]) -> (Option<Vec<f64>>, &'static str) {
    let mut vals = Vec::with_capacity(steps.len());
    for st in steps {
        let upper = st.step_tag.to_ascii_uppercase();
        if upper == "NRM" {
            vals.push(0.0);
            continue;
        }
        let nums = extract_numbers(&st.step_tag);
        let Some(&last_num) = nums.last() else {
            return (None, "step");
        };
        vals.push(last_num);
    }
    if steps.len() > 1 {
        let first = vals[0];
        if vals.iter().all(|&v| (v - first).abs() < 1e-12) {
            return (None, "step");
        }
    }
    let is_mt = steps.iter().any(|st| {
        let u = st.step_tag.to_ascii_uppercase();
        u.starts_with("AD") || u.starts_with("AF") || u.starts_with("ARM")
    });
    (Some(vals), if is_mt { "mT" } else { "µT" })
}

pub fn load_dataset(path: &Path) -> Result<Dataset, String> {
    if !path.exists() {
        return Err(format!("File not found: {}", path.display()));
    }
    let suffix = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let mut companion_txt: Option<PathBuf> = None;
    let mut txt_blocks: Vec<TxtBlock> = Vec::new();
    let mut raw_records: Vec<Jr6Record> = Vec::new();

    if suffix == "jr6" {
        let bytes = fs::read(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
        let text = decode_cp1252(&bytes);
        for (idx, line) in text.lines().enumerate() {
            if let Some(rec) = parse_jr6_line(line, idx) {
                raw_records.push(rec);
            }
        }
        let cand_txt = path.with_extension("txt");
        if cand_txt.exists() {
            companion_txt = Some(cand_txt.clone());
            txt_blocks = parse_txt_blocks(&cand_txt);
        }
    } else if suffix == "txt" {
        txt_blocks = parse_txt_blocks(path);
        let cand_jr6 = path.with_extension("jr6");
        if cand_jr6.exists() {
            companion_txt = Some(path.to_path_buf());
            let bytes = fs::read(&cand_jr6)
                .map_err(|e| format!("Failed to read {}: {e}", cand_jr6.display()))?;
            let text = decode_cp1252(&bytes);
            for (idx, line) in text.lines().enumerate() {
                if let Some(rec) = parse_jr6_line(line, idx) {
                    raw_records.push(rec);
                }
            }
        } else {
            for (idx, blk) in txt_blocks.iter().enumerate() {
                let (Some(mx), Some(my), Some(mz)) = (blk.mx, blk.my, blk.mz) else {
                    continue;
                };
                let modulus = blk.modulus.unwrap_or_else(|| (mx * mx + my * my + mz * mz).sqrt());
                let (d_calc, i_calc) = vec_to_decl_incl(mx, my, mz);
                raw_records.push(Jr6Record {
                    file_order: idx,
                    specimen: blk.specimen.clone(),
                    step_tag: blk.step_tag.clone(),
                    mx,
                    my,
                    mz,
                    modulus,
                    decl: blk.decl.unwrap_or(d_calc),
                    incl: blk.incl.unwrap_or(i_calc),
                });
            }
        }
    } else {
        return Err(format!(
            "Unsupported file extension '.{suffix}'. Expected .jr6 or .txt."
        ));
    }

    if raw_records.is_empty() {
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("file");
        return Err(format!("No valid REMA6W records found in {name}."));
    }

    let mut txt_by_key: HashMap<(String, String), Vec<TxtBlock>> = HashMap::new();
    for blk in txt_blocks {
        txt_by_key
            .entry((blk.specimen.clone(), blk.step_tag.clone()))
            .or_default()
            .push(blk);
    }
    let mut key_cursor: HashMap<(String, String), usize> = HashMap::new();
    let mut specimen_order: Vec<String> = Vec::new();
    let mut seen_spec: HashSet<String> = HashSet::new();
    let mut grouped: HashMap<String, Vec<RemanenceStep>> = HashMap::new();

    for rec in raw_records {
        let key = (rec.specimen.clone(), rec.step_tag.clone());
        let blk = txt_by_key.get(&key).and_then(|cands| {
            let pos = key_cursor.get(&key).copied().unwrap_or(0);
            if pos < cands.len() {
                key_cursor.insert(key.clone(), pos + 1);
                Some(&cands[pos])
            } else {
                None
            }
        });

        if seen_spec.insert(rec.specimen.clone()) {
            specimen_order.push(rec.specimen.clone());
        }
        let entry = grouped.entry(rec.specimen.clone()).or_default();
        let idx = entry.len();

        let step = RemanenceStep {
            index: idx,
            file_order: rec.file_order,
            specimen: rec.specimen,
            step_tag: rec.step_tag,
            x_field: (idx + 1) as f64,
            mx: rec.mx,
            my: rec.my,
            mz: rec.mz,
            modulus: blk.and_then(|b| b.modulus).unwrap_or(rec.modulus),
            decl: blk.and_then(|b| b.decl).or(Some(rec.decl)),
            incl: blk.and_then(|b| b.incl).or(Some(rec.incl)),
            prec_deg: blk.and_then(|b| b.prec_deg),
            prec_pct: blk.and_then(|b| b.prec_pct),
            acq_mode: blk.map(|b| b.acq_mode.clone()).unwrap_or_default(),
            date_str: blk.map(|b| b.date_str.clone()).unwrap_or_default(),
            sub_positions: blk.map(|b| b.sub_positions.clone()).unwrap_or_default(),
        };
        entry.push(step);
    }

    let first_name = &specimen_order[0];
    let first_spec = grouped.get(first_name).map(Vec::as_slice).unwrap_or(&[]);
    let (inferred, inferred_unit) = infer_x_from_tags(first_spec);
    let (x_source_note, suggested_x_unit) = if inferred.is_some() {
        for name in &specimen_order {
            if let Some(steps) = grouped.get_mut(name) {
                let (vals, _) = infer_x_from_tags(steps);
                if let Some(vs) = vals {
                    for (st, xv) in steps.iter_mut().zip(vs) {
                        st.x_field = xv;
                    }
                }
            }
        }
        (
            format!("Auto-parsed from step tags ({inferred_unit})"),
            inferred_unit.to_string(),
        )
    } else {
        let n_steps = first_spec.len();
        let matched = X_PRESETS
            .iter()
            .find(|p| p.values.is_some_and(|vs| vs.len() == n_steps));
        if let Some(preset) = matched {
            let pvals = preset.values.unwrap();
            for name in &specimen_order {
                if let Some(steps) = grouped.get_mut(name) {
                    if steps.len() == pvals.len() {
                        for (st, &xv) in steps.iter_mut().zip(pvals) {
                            st.x_field = xv;
                        }
                    }
                }
            }
            (format!("Matched {}", preset.name), preset.unit.to_string())
        } else {
            let tag_sample = first_spec.first().map(|s| s.step_tag.as_str()).unwrap_or("ARM");
            let unit = if tag_sample.to_ascii_uppercase().contains("ARM") {
                "µT"
            } else {
                "mT"
            };
            (
                format!(
                    "Constant tag '{tag_sample}' ({n_steps} steps) — using Step #; enter your DC/AC values in X Steps"
                ),
                unit.to_string(),
            )
        }
    };

    Ok(Dataset {
        source_path: path.to_path_buf(),
        companion_txt,
        specimen_order,
        specimens: grouped,
        x_source_note,
        suggested_x_unit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_jr6_glued_negative() {
        let line = "004_C50   AD200   -0.123-1.456-2.789  -3   0   0   0  90   0   0   0  90";
        let rec = parse_jr6_line(line, 0).expect("valid jr6 line");
        assert_eq!(rec.specimen, "004_C50");
        assert_eq!(rec.step_tag, "AD200");
        assert!((rec.mx + 0.123e-3).abs() < 1e-12);
        assert!((rec.my + 1.456e-3).abs() < 1e-12);
        assert!((rec.mz + 2.789e-3).abs() < 1e-12);
    }

    #[test]
    fn test_infer_x_from_tags() {
        let steps = vec![
            RemanenceStep { index: 0, step_tag: "NRM".into(), ..Default::default() },
            RemanenceStep { index: 1, step_tag: "AD10".into(), ..Default::default() },
            RemanenceStep { index: 2, step_tag: "AD200".into(), ..Default::default() },
        ];
        let (vals, unit) = infer_x_from_tags(&steps);
        assert_eq!(vals, Some(vec![0.0, 10.0, 200.0]));
        assert_eq!(unit, "mT");
    }

    #[test]
    fn test_load_txt_and_preset_match() {
        let mut p = std::env::temp_dir();
        p.push("arm_curve_test_sample.jr6");
        let mut content = String::new();
        for i in 0..11 {
            content.push_str(&format!(
                "A23       ARM180   0.000 0.000 {:5.3}  -3\n",
                i as f64 * 0.5
            ));
        }
        fs::write(&p, content).unwrap();
        let ds = load_dataset(&p).unwrap();
        let _ = fs::remove_file(&p);
        assert_eq!(ds.specimen_order, vec!["A23"]);
        assert_eq!(ds.suggested_x_unit, "µT");
        let xs: Vec<f64> = ds.specimens["A23"].iter().map(|s| s.x_field).collect();
        assert_eq!(xs, DC_11);
    }

    #[test]
    fn test_parse_txt_blocks_metadata() {
        let mut p = std::env::temp_dir();
        p.push("arm_curve_test_meta.txt");
        let txt = "\
A23       / ARM180    10-12-2026
E-3  ARM  M(x)   M(y)   M(z)
1  0.10  0.20  0.30
2  0.11  0.21  0.31
3  0.09  0.19  0.29
MEAN   0.100  0.200  0.300
Modulus 3.74E-04 A/m Prec 26.2° 4.5%
SPEC. S.  63.4  53.3
";
        fs::write(&p, txt.as_bytes()).unwrap();
        let blks = parse_txt_blocks(&p);
        let _ = fs::remove_file(&p);
        assert_eq!(blks.len(), 1);
        let b = &blks[0];
        assert_eq!(b.specimen, "A23");
        assert_eq!(b.step_tag, "ARM180");
        assert_eq!(b.exp, -3);
        assert_eq!(b.acq_mode, "ARM");
        assert_eq!(b.sub_positions.len(), 3);
        assert!((b.prec_deg.unwrap() - 26.2).abs() < 1e-6);
        assert!((b.prec_pct.unwrap() - 4.5).abs() < 1e-6);
        assert!((b.decl.unwrap() - 63.4).abs() < 1e-6);
        assert!((b.incl.unwrap() - 53.3).abs() < 1e-6);
    }
}
