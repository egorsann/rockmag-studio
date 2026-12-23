//! Import of other formats into `.ams` records: Anisoft 4.2's `.ran`, REMA6W's `.are`,
//! Safyr7/Kappabridge `.asc`, and the csv written by Anisoft 6 / AMS Studio.
//!
//! All are converted to 640-byte `.ams` records (the same bytes a Safyr7 file holds), so everything else in the
//! program works on them. Fields the source does not have are left at zero (standard deviations, F-tests,
//! orientation); `.ran` and `.are` files have no out-of-phase data.
//!
//! The csv carries eigenvalues and directions but not the full tensor, so the tensor is rebuilt from them
//! (`sum k_i v_i v_i^T`); that is exact to the precision of the printed numbers (4 decimals of a degree).

use crate::ams::{build_record_with, OFF_PROGRAM, OFF_VOLUME, Phase};
use crate::orient::RecOrient;
use crate::phases::{split_phase_word, Role};
use crate::tensor::{cross, from_dec_inc, norm, sym, Mat3, Vec3};

fn zero_phase() -> Phase {
    Phase { km: 0.0, sd: [0.0; 3], tensor: [[0.0; 3]; 3], ftest: [0.0; 3], conf: [0.0; 3] }
}

/// Shared 64-byte binary reader for `.ran` (Anisoft 4.2) and `.are` (REMA6W).
/// In Anisoft 6 both formats use the exact same binary layout and reader.
fn binary64_to_records(bytes: &[u8], instrument: &str, program: &str, ext: &str) -> Result<Vec<u8>, String> {
    if bytes.len() < 128 || (bytes.len() - 64) % 64 != 0 {
        return Err(format!("not a .{ext} file: {} bytes is not 64 + n x 64", bytes.len()));
    }
    let f = |r: &[u8], o: usize| f32::from_le_bytes([r[o], r[o + 1], r[o + 2], r[o + 3]]) as f64;
    let ops = ran_header_ops(bytes);
    let mut out = vec![];
    for rec in bytes[64..].chunks_exact(64) {
        let name: String = rec[..12].iter().map(|&b| if b.is_ascii_graphic() || b == b' ' { b as char } else { ' ' }).collect::<String>().trim().to_string();
        let (nn, ee, dd, ne, ed, nd) = (f(rec, 20), f(rec, 24), f(rec, 28), f(rec, 32), f(rec, 36), f(rec, 40));
        let mut km = f(rec, 16) * 1e-6;
        if nn + ee + dd < 0.0 && km > 0.0 {
            km = -km;
        }
        // this crate's tensor has x east, y north
        let t = sym(ee, nn, dd, ne, ed, nd);
        let p = Phase { km, sd: [0.0; 3], tensor: t, ftest: [0.0; 3], conf: [0.0; 3] };
        let mut r = build_record_with(&name, &p, &zero_phase(), 0.0, 0.0, instrument);
        if !program.is_empty() {
            for (i, b) in program.bytes().take(8).enumerate() {
                r[OFF_PROGRAM + i] = b;
            }
        }
        if let Some(o) = ops {
            for (i, v) in o.iter().enumerate() {
                r[82 + 2 * i..84 + 2 * i].copy_from_slice(&v.to_le_bytes());
            }
        }
        out.extend(r);
    }
    Ok(out)
}

/// The orientation parameters OP1..OP4 written in a `.ran` header (the last four numbers of its text, `6  0  6  0`).
pub fn ran_header_ops(bytes: &[u8]) -> Option<[i16; 4]> {
    let text: String = bytes.get(2..64)?.iter().map(|&b| if b.is_ascii_graphic() { b as char } else { ' ' }).collect();
    let nums: Vec<i16> = text.split_whitespace().filter_map(|t| t.parse().ok()).collect();
    (nums.len() >= 4).then(|| [nums[nums.len() - 4], nums[nums.len() - 3], nums[nums.len() - 2], nums[nums.len() - 1]])
}

/// `.ran`: 64-byte header (record count + 2 as a 16-bit number, then text ending in OP1..OP4), then 64-byte records
/// (see docs/FORMATS.md). Axes are x north, y east, z down.
///
/// The out-of-phase file of a pair (`X_Im.ran`) stores the absolute value of Km; its tensor keeps the sign (the
/// trace is -3 when Km is negative), so Km takes the sign of the trace. Both files of a pair are verified against a
/// full `.ams` of the same specimens (2251 records, tensors and Km identical to float32 precision).
pub fn ran_to_records(bytes: &[u8]) -> Result<Vec<u8>, String> {
    binary64_to_records(bytes, "RAN", "RAN", "ran")
}

/// REMA6W `.are` binary tensor file (identical 64-byte record layout to `.ran`).
pub fn are_to_records(bytes: &[u8]) -> Result<Vec<u8>, String> {
    binary64_to_records(bytes, "JR-6", "ARE", "are")
}

fn parse_pair_slash(tok: &str) -> Option<(f64, f64)> {
    let (a, b) = tok.split_once('/')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

struct AscBlock {
    name: String,
    phase: Phase,
    field: f32,
    vol: f32,
    orient: Option<RecOrient>,
}

fn parse_asc_block(block: &str) -> Option<AscBlock> {
    let lines: Vec<&str> = block.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
    let header_idx = lines.iter().position(|l| l.contains("ANISOTROPY OF"))?;
    let name = lines[header_idx].split_whitespace().next()?.to_string();
    if name.is_empty() {
        return None;
    }

    let mut orient = RecOrient::default();
    let mut has_orient = false;
    let mut vol: f32 = 10.0;
    let mut field: f32 = 0.0;
    let mut km: f64 = 0.0;
    let mut ftest = [0.0f64; 3];
    let mut k_vals = [0.0f64; 3];
    let mut conf = [0.0f64; 3];
    let mut sd = [0.0f64; 3];
    let mut dec_inc_spec = [(0.0f64, 0.0f64); 3];
    let mut has_di = false;
    let mut tensor_diag: Option<[f64; 3]> = None;
    let mut tensor_off: Option<[f64; 3]> = None;

    for (i, line) in lines.iter().enumerate() {
        if line.starts_with("Azi ") || line.starts_with("Azi\t") {
            let toks: Vec<&str> = line.split_whitespace().collect();
            if let Some(a) = toks.get(1).and_then(|s| s.parse::<f64>().ok()) {
                orient.alpha = a;
                has_orient = true;
            }
            if let Some(pos) = toks.iter().position(|t| *t == ":") {
                let ops: Vec<i16> = toks[pos + 1..].iter().filter_map(|t| t.parse::<i16>().ok()).take(4).collect();
                if ops.len() == 4 {
                    orient.op = [ops[0], ops[1], ops[2], ops[3]];
                    has_orient = true;
                }
            }
        } else if line.starts_with("Dip ") || line.starts_with("Dip\t") {
            let toks: Vec<&str> = line.split_whitespace().collect();
            if let Some(d) = toks.get(1).and_then(|s| s.parse::<f64>().ok()) {
                orient.phi = d;
                has_orient = true;
            }
            if let Some(pos) = toks.iter().position(|t| t.eq_ignore_ascii_case("vol.")) {
                if let Some(v) = toks.get(pos + 1).and_then(|s| s.parse::<f32>().ok()) {
                    vol = v;
                }
            }
        } else if line.starts_with("T1") && line.contains("F1") && line.contains("L1") {
            if let Some(next) = lines.get(i + 1) {
                let toks: Vec<&str> = next.split_whitespace().collect();
                if toks.len() >= 6 {
                    let c1: Vec<char> = toks[0].chars().collect();
                    let c2: Vec<char> = toks[3].chars().collect();
                    if c1.len() >= 2 {
                        orient.fol_code[0] = c1[0];
                        orient.lin_code[0] = c1[1];
                    }
                    if c2.len() >= 2 {
                        orient.fol_code[1] = c2[0];
                        orient.lin_code[1] = c2[1];
                    }
                    if let Some(f1) = parse_pair_slash(toks[1]) {
                        orient.fol[0] = f1;
                    }
                    if let Some(l1) = parse_pair_slash(toks[2]) {
                        orient.lin[0] = l1;
                    }
                    if let Some(f2) = parse_pair_slash(toks[4]) {
                        orient.fol[1] = f2;
                    }
                    if let Some(l2) = parse_pair_slash(toks[5]) {
                        orient.lin[1] = l2;
                    }
                }
            }
        } else if line.contains("[A/m]") && line.contains("susc.") {
            if let Some(next) = lines.get(i + 1) {
                let toks: Vec<&str> = next.split_whitespace().collect();
                if let Some(f0) = toks.first().and_then(|t| t.parse::<f32>().ok()) {
                    field = f0;
                    // Optional field-tag token (e.g. "F1", "F2", "F0") between field and mean susceptibility
                    let mut rest = &toks[1..];
                    if rest.first().is_some_and(|t| t.parse::<f64>().is_err()) {
                        rest = &rest[1..];
                    }
                    let nums: Vec<f64> = rest.iter().filter_map(|t| t.parse::<f64>().ok()).collect();
                    if !nums.is_empty() {
                        km = nums[0];
                    }
                    // nums[1] is Standard err. [%], followed by F, F12, F23
                    if nums.len() >= 5 {
                        ftest = [nums[2], nums[3], nums[4]];
                    }
                }
            }
        } else if line.contains("susceptibilities") && line.contains("E12") {
            if let Some(next) = lines.get(i + 1) {
                let nums: Vec<f64> = next.split_whitespace().filter_map(|t| t.parse::<f64>().ok()).collect();
                if nums.len() >= 6 {
                    k_vals = [nums[0], nums[1], nums[2]];
                    conf = [nums[3], nums[4], nums[5]];
                } else if nums.len() >= 3 {
                    k_vals = [nums[0], nums[1], nums[2]];
                }
            }
        } else if line.starts_with("+-") {
            let nums: Vec<f64> = line[2..].split_whitespace().filter_map(|t| t.parse::<f64>().ok()).collect();
            if nums.len() >= 3 {
                sd = [nums[0], nums[1], nums[2]];
            }
        } else if line.starts_with("Specimen") && line.contains(" D ") {
            let nums: Vec<f64> = line.split_whitespace().filter_map(|t| t.parse::<f64>().ok()).collect();
            if nums.len() >= 6 {
                dec_inc_spec[0].0 = nums[0];
                dec_inc_spec[1].0 = nums[1];
                dec_inc_spec[2].0 = nums[2];
                tensor_diag = Some([nums[nums.len() - 3], nums[nums.len() - 2], nums[nums.len() - 1]]);
                has_di = true;
            } else if nums.len() >= 3 {
                dec_inc_spec[0].0 = nums[0];
                dec_inc_spec[1].0 = nums[1];
                dec_inc_spec[2].0 = nums[2];
                has_di = true;
            }
        } else if line.starts_with("system") && line.contains(" I ") {
            let nums: Vec<f64> = line.split_whitespace().filter_map(|t| t.parse::<f64>().ok()).collect();
            if nums.len() >= 6 {
                dec_inc_spec[0].1 = nums[0];
                dec_inc_spec[1].1 = nums[1];
                dec_inc_spec[2].1 = nums[2];
                tensor_off = Some([nums[nums.len() - 3], nums[nums.len() - 2], nums[nums.len() - 1]]);
            } else if nums.len() >= 3 {
                dec_inc_spec[0].1 = nums[0];
                dec_inc_spec[1].1 = nums[1];
                dec_inc_spec[2].1 = nums[2];
            }
        }
    }

    // Verified against Safyr7 .asc exports: row 1 is (Tnn, Tee, Tdd), row 2 is (Tne, Ted, Tnd).
    // In ams-core [E, N, D] coordinates: sym(ee, nn, dd, ne, ed, nd).
    let t_norm = match (tensor_diag, tensor_off) {
        (Some([nn, ee, dd]), Some([ne, ed, nd])) => sym(ee, nn, dd, ne, ed, nd),
        _ if has_di => tensor_from_axes(k_vals, dec_inc_spec),
        _ => return None,
    };
    // Multiply by |Km| so the negative trace sign of diamagnetic / negative KIm tensors is preserved.
    let scale = if km != 0.0 && km.is_finite() { km.abs() } else { 1.0 };
    let mut tensor = [[0.0f64; 3]; 3];
    for r in 0..3 {
        for c in 0..3 {
            tensor[r][c] = t_norm[r][c] * scale;
        }
    }
    let phase = Phase { km, sd, tensor, ftest, conf };
    Some(AscBlock {
        name,
        phase,
        field,
        vol,
        orient: has_orient.then_some(orient),
    })
}

/// Convert AGICO Safyr7/Kappabridge `.asc` text into 640-byte `.ams` records.
/// Interleaved `_Kre` / `_KIm` blocks inside one file are automatically combined into dual-phase records;
/// single-phase files (e.g. `X.asc` + `X_Im.asc`) keep single-phase records so `doc::read_records` pairs them.
pub fn asc_to_records(text: &str) -> Result<Vec<u8>, String> {
    let raw_blocks: Vec<String> = if text.contains('\x0c') {
        text.split('\x0c').filter(|b| b.contains("ANISOTROPY OF")).map(|s| s.to_string()).collect()
    } else {
        let mut out = vec![];
        let mut cur = String::new();
        for line in text.lines() {
            if line.contains("ANISOTROPY OF") && !cur.trim().is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            cur.push_str(line);
            cur.push('\n');
        }
        if cur.contains("ANISOTROPY OF") {
            out.push(cur);
        }
        out
    };
    if raw_blocks.is_empty() {
        return Err("no anisotropy blocks found in .asc file".into());
    }
    let blocks: Vec<AscBlock> = raw_blocks.iter().filter_map(|b| parse_asc_block(b)).collect();
    if blocks.is_empty() {
        return Err("could not parse any specimen records from .asc file".into());
    }

    let has_in = blocks.iter().any(|b| split_phase_word(&b.name).1 == Some(Role::InPhase));
    let has_out = blocks.iter().any(|b| split_phase_word(&b.name).1 == Some(Role::OutOfPhase));

    let emit = |name: &str, pin: &Phase, pout: &Phase, field: f32, vol: f32, orient: Option<&RecOrient>| -> Vec<u8> {
        let mut r = build_record_with(name, pin, pout, field, 0.0, "Safyr");
        for (i, b) in "ASC".bytes().take(8).enumerate() {
            r[OFF_PROGRAM + i] = b;
        }
        r[OFF_VOLUME..OFF_VOLUME + 4].copy_from_slice(&vol.to_le_bytes());
        crate::orient::write(&mut r, orient);
        r
    };

    let mut out = Vec::with_capacity(blocks.len() * crate::ams::RECORD_LEN);
    if has_in && has_out {
        // Interleaved dual-phase file (e.g. Safyr7 `_Kre` + `_KIm`)
        let mut order: Vec<String> = vec![];
        let mut map: std::collections::HashMap<String, (String, Option<AscBlock>, Option<AscBlock>)> = std::collections::HashMap::new();
        for b in blocks {
            let (base, role) = split_phase_word(&b.name);
            let key = base.to_lowercase();
            let entry = map.entry(key.clone()).or_insert_with(|| {
                order.push(key);
                (base, None, None)
            });
            if role == Some(Role::OutOfPhase) {
                if entry.2.is_none() {
                    entry.2 = Some(b);
                }
            } else if entry.1.is_none() {
                entry.1 = Some(b);
            }
        }
        for key in order {
            if let Some((base, ip_opt, op_opt)) = map.remove(&key) {
                let meta = ip_opt.as_ref().or(op_opt.as_ref()).unwrap();
                let pin = ip_opt.as_ref().map(|b| &b.phase).cloned().unwrap_or_else(zero_phase);
                let pout = op_opt.as_ref().map(|b| &b.phase).cloned().unwrap_or_else(zero_phase);
                out.extend(emit(&base, &pin, &pout, meta.field, meta.vol, meta.orient.as_ref()));
            }
        }
    } else {
        for b in blocks {
            out.extend(emit(&b.name, &b.phase, &zero_phase(), b.field, b.vol, b.orient.as_ref()));
        }
    }
    Ok(out)
}

/// Whether most record names of a `.ran` carry an out-of-phase word (`A2_Im`): the file is the out-of-phase half of a pair.
pub fn ran_is_out_of_phase(bytes: &[u8]) -> bool {
    if bytes.len() < 128 || (bytes.len() - 64) % 64 != 0 {
        return false;
    }
    let (mut tagged, mut total) = (0usize, 0usize);
    for rec in bytes[64..].chunks_exact(64) {
        let name: String = rec[..12].iter().map(|&b| if b.is_ascii_graphic() || b == b' ' { b as char } else { ' ' }).collect::<String>().trim().to_string();
        if name.is_empty() {
            continue;
        }
        total += 1;
        if crate::phases::split_phase_word(&name).1 == Some(crate::phases::Role::OutOfPhase) {
            tagged += 1;
        }
    }
    total > 0 && tagged * 2 > total
}

/// Two `.ran` files (in-phase, out-of-phase) joined into full records.
pub fn ran_pair_to_records(ip: &[u8], op: &[u8]) -> Result<(Vec<u8>, crate::phases::MergeReport), String> {
    let a = ran_to_records(ip)?;
    let b = ran_to_records(op)?;
    crate::phases::merge_phases(&a, &b)
}

fn split_csv(line: &str) -> Vec<String> {
    line.split(',').map(|s| s.trim().trim_matches('"').to_string()).collect()
}

fn tensor_from_axes(k: [f64; 3], d: [(f64, f64); 3]) -> Mat3 {
    let v1 = from_dec_inc(d[0].0, d[0].1);
    let mut v2 = from_dec_inc(d[1].0, d[1].1);
    let dp = v1[0] * v2[0] + v1[1] * v2[1] + v1[2] * v2[2];
    v2 = [v2[0] - dp * v1[0], v2[1] - dp * v1[1], v2[2] - dp * v1[2]];
    let n = norm(v2).max(1e-12);
    v2 = [v2[0] / n, v2[1] / n, v2[2] / n];
    let v3: Vec3 = cross(v1, v2);
    let mut t = [[0.0; 3]; 3];
    for (kk, v) in k.iter().zip([v1, v2, v3]) {
        for i in 0..3 {
            for j in 0..3 {
                t[i][j] += kk * v[i] * v[j];
            }
        }
    }
    t
}

/// csv with a `Specimen` column and K1..K3 with directions, either one phase (`Km`, `K1`, ...) or both (`ip_*`, `op_*`).
/// Returns the records and the number of rows skipped (blank or unreadable).
pub fn csv_to_records(text: &str) -> Result<(Vec<u8>, usize), String> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let head = split_csv(lines.next().ok_or("empty file")?);
    let col = |n: &str| head.iter().position(|h| h.eq_ignore_ascii_case(n));
    let name_c = col("Specimen").ok_or("no Specimen column: this is not a csv written by Anisoft or AMS Studio")?;
    let both = col("ip_K1").is_some();
    let key = |pre: &str, n: &str| col(&format!("{pre}{n}"));
    let phase_cols = |pre: &str| -> Option<[usize; 10]> {
        Some([key(pre, "Km")?, key(pre, "K1")?, key(pre, "K2")?, key(pre, "K3")?, key(pre, "K1_Dec")?, key(pre, "K1_Inc")?, key(pre, "K2_Dec")?, key(pre, "K2_Inc")?, key(pre, "K3_Dec")?, key(pre, "K3_Inc")?])
    };
    let ip = phase_cols(if both { "ip_" } else { "" }).ok_or("missing Km / K1..K3 / direction columns")?;
    let op = if both { phase_cols("op_") } else { None };
    let (fc, qc) = (col("Field"), col("Freq"));
    let mut out = vec![];
    let mut skipped = 0;
    for line in lines {
        let c = split_csv(line);
        let num = |i: usize| c.get(i).and_then(|s| s.parse::<f64>().ok());
        let phase = |cols: &[usize; 10], sd_pre: &str, ft_pre: &str| -> Option<Phase> {
            let km = num(cols[0])?;
            let k = [num(cols[1])?, num(cols[2])?, num(cols[3])?];
            let d = [(num(cols[4])?, num(cols[5])?), (num(cols[6])?, num(cols[7])?), (num(cols[8])?, num(cols[9])?)];
            let sd = [0, 1, 2].map(|a| col(&format!("{sd_pre}K{}_SD", a + 1)).and_then(&num).unwrap_or(0.0));
            let ftest = ["FTest_F", "FTest_F12", "FTest_F23"].map(|n| col(&format!("{ft_pre}{n}")).and_then(&num).unwrap_or(0.0));
            Some(Phase { km, sd, tensor: tensor_from_axes(k, d), ftest, conf: [0.0; 3] })
        };
        let pre = if both { "ip_" } else { "" };
        let Some(pin) = phase(&ip, pre, pre) else {
            skipped += 1;
            continue;
        };
        let pout = op.as_ref().and_then(|o| phase(o, "op_", "op_")).unwrap_or_else(zero_phase);
        let name = c.get(name_c).cloned().unwrap_or_default();
        let field = fc.and_then(&num).unwrap_or(0.0) as f32;
        let freq = qc.and_then(&num).unwrap_or(0.0) as f32;
        out.extend(build_record_with(&name, &pin, &pout, field, freq, "CSV"));
    }
    if out.is_empty() {
        return Err("no readable rows".into());
    }
    Ok((out, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ams::{build_record, parse};
    use crate::export::{csv, csv_both};

    #[test]
    fn ran_round_trip_of_a_made_up_file() {
        let mut b = vec![b' '; 64];
        b[0] = b'\\';
        let mut rec = vec![0u8; 64];
        rec[..7].copy_from_slice(b"ZZ01-A1");
        rec[7..12].fill(b' ');
        for (o, v) in [(16usize, 850.0f32), (20, 1.2), (24, 1.0), (28, 0.8), (32, 0.05), (36, 0.0), (40, -0.03)] {
            rec[o..o + 4].copy_from_slice(&v.to_le_bytes());
        }
        b.extend(&rec);
        b.extend(&rec);
        let r = ran_to_records(&b).unwrap();
        let s = parse(&r).unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].name, "ZZ01-A1");
        assert!((s[0].inphase.km - 850e-6).abs() < 1e-9);
        // north-north is the first stored component; this crate keeps it in the y row
        assert!((s[0].inphase.tensor[1][1] - 1.2).abs() < 1e-6 && (s[0].inphase.tensor[0][0] - 1.0).abs() < 1e-6);
        assert!(ran_to_records(&b[..100]).is_err());
    }

    fn made_up_ran(names: &[&str], km: f32, t: [f32; 6], ops: &str) -> Vec<u8> {
        let mut b = vec![b' '; 64];
        b[0] = (names.len() + 2) as u8;
        b[1] = 0;
        let tail = ops.as_bytes();
        b[48..48 + tail.len()].copy_from_slice(tail);
        for n in names {
            let mut rec = vec![0u8; 64];
            rec[..12].fill(b' ');
            rec[..n.len()].copy_from_slice(n.as_bytes());
            rec[16..20].copy_from_slice(&km.to_le_bytes());
            for (i, v) in t.iter().enumerate() {
                rec[20 + 4 * i..24 + 4 * i].copy_from_slice(&v.to_le_bytes());
            }
            rec[44..46].copy_from_slice(b"SS");
            b.extend(&rec);
        }
        b
    }

    #[test]
    fn ran_pair_gives_both_phases_with_the_sign_of_km_and_the_header_parameters() {
        let ip = made_up_ran(&["A1", "B1"], 1500.0, [1.0, 1.2, 0.8, 0.01, 0.0, 0.02], "3  0  3  0  ");
        // the out-of-phase file stores |Km|; its trace is -3 when Km is negative
        let op = made_up_ran(&["A1_Im", "B1_Im"], 2.5, [-1.1, -1.0, -0.9, 0.05, 0.0, 0.0], "3  0  3  0  ");
        assert_eq!(ran_header_ops(&ip), Some([3, 0, 3, 0]));
        assert!(!ran_is_out_of_phase(&ip) && ran_is_out_of_phase(&op));
        let (r, rep) = ran_pair_to_records(&ip, &op).unwrap();
        assert_eq!((rep.joined, rep.from_first_slot), (2, 2));
        let s = parse(&r).unwrap();
        assert_eq!(s[1].name, "B1");
        assert!((s[0].inphase.km - 1.5e-3).abs() < 1e-9);
        assert!((s[0].outphase.km + 2.5e-6).abs() < 1e-12, "sign recovered from the trace");
        assert!((s[0].outphase.tensor[1][1] + 1.1).abs() < 1e-6);
        assert_eq!(&r[82..90], &[3, 0, 0, 0, 3, 0, 0, 0], "OP1..OP4 from the header");
        // without parameters in the header the record's own are left alone
        let plain = ran_to_records(&made_up_ran(&["X"], 1.0, [1.0; 6], "")).unwrap();
        assert_eq!(ran_header_ops(&made_up_ran(&["X"], 1.0, [1.0; 6], "")), None);
        assert_eq!(&plain[82..84], &[0, 0]);
    }

    fn made_up() -> Vec<crate::ams::Specimen> {
        let mk = |km: f64, t: Mat3| Phase { km, sd: [1e-3, 2e-3, 3e-3], tensor: t, ftest: [5.0, 2.0, 1.5], conf: [0.0; 3] };
        let t1 = tensor_from_axes([1.15, 1.0, 0.85], [(30.0, 10.0), (120.0, 5.0), (240.0, 78.0)]);
        let t2 = tensor_from_axes([1.3, 0.95, 0.75], [(200.0, 40.0), (310.0, 20.0), (60.0, 43.0)]);
        let mut b = build_record("ZZ01-A1", &mk(2e-3, t1), &mk(2e-5, t2), 400.0, 1220.0);
        b.extend(build_record("ZZ01-B1", &mk(1e-3, t2), &mk(1e-5, t1), 400.0, 1220.0));
        parse(&b).unwrap()
    }

    #[test]
    fn csv_of_both_phases_comes_back() {
        let sp = made_up();
        let refs: Vec<&_> = sp.iter().collect();
        let (r, skipped) = csv_to_records(&csv_both(&refs)).unwrap();
        assert_eq!(skipped, 0);
        let back = parse(&r).unwrap();
        assert_eq!(back.len(), 2);
        for (a, b) in sp.iter().zip(&back) {
            assert_eq!(a.name, b.name);
            for (pa, pb) in [(&a.inphase, &b.inphase), (&a.outphase, &b.outphase)] {
                assert!((pa.km - pb.km).abs() < 1e-8);
                let (x, y) = (pa.axes(), pb.axes());
                for k in 0..3 {
                    assert!((x.k_norm[k] - y.k_norm[k]).abs() < 1e-5);
                    assert!((x.dec_inc[k].0 - y.dec_inc[k].0).abs() < 0.01 || (x.dec_inc[k].1 - y.dec_inc[k].1).abs() < 1e-3);
                }
            }
        }
    }

    #[test]
    fn csv_of_one_phase_and_bad_input() {
        let sp = made_up();
        let (r, _) = csv_to_records(&csv(&[&sp[0]], false)).unwrap();
        let back = parse(&r).unwrap();
        assert_eq!(back.len(), 1);
        assert!((back[0].inphase.km - sp[0].inphase.km).abs() < 1e-8);
        assert!(back[0].outphase.km == 0.0);
        assert!(csv_to_records("a,b\n1,2\n").is_err());
        assert!(csv_to_records("").is_err());
    }

    #[test]
    fn are_round_trip_matches_ran_layout() {
        let are = made_up_ran(&["ZZ01-A1"], 250.0, [1.2, 1.0, 0.8, 0.04, 0.0, -0.02], "6  0  6  0  ");
        let r = are_to_records(&are).unwrap();
        let s = parse(&r).unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].name, "ZZ01-A1");
        assert_eq!(s[0].instrument, "JR-6");
        assert!((s[0].inphase.km - 250e-6).abs() < 1e-9);
        assert!((s[0].inphase.tensor[1][1] - 1.2).abs() < 1e-6);
        assert!(are_to_records(&are[..100]).is_err());
    }

    #[test]
    fn asc_interleaved_kre_kim_and_negative_im() {
        let sample = "\
ZZ01_A1_Kre      ANISOTROPY OF SUSCEPTIBILITY    Program Safyr7
********
Azi     35     O.P. :   6   0   6   0                 Nom. vol. 10.00
Dip     20     Demag. fac. :  NO   Holder -2.52E-06   Act. vol.  9.50
T1          F1          L1                T2          F2          L2
00         0/0         0/0                00         0/0         0/0
  Field         Mean      Standard              Tests for anisotropy
  [A/m]         susc.     err. [%]             F        F12        F23
 400 F1       1.000E-03    0.0500            120.5       12.3       18.4
          Normed principal                     95% confidence angles
          susceptibilities                   E12        E23        E13
   1.1675      1.0040      0.8285            1.2        0.8        0.5
+- 0.0010      0.0020      0.0030
                  Principal directions             Normed tensor
Specimen  D        310     215      98        1.0620   1.0552   0.8829
system    I         22      12      65       -0.0653  -0.1101   0.0452
\x0c
ZZ01_A1_KIm      ANISOTROPY OF SUSCEPTIBILITY    Program Safyr7
********
Azi     35     O.P. :   6   0   6   0                 Nom. vol. 10.00
Dip     20     Demag. fac. :  NO   Holder  1.20E-06   Act. vol.  9.50
T1          F1          L1                T2          F2          L2
00         0/0         0/0                00         0/0         0/0
  Field         Mean      Standard              Tests for anisotropy
  [A/m]         susc.     err. [%]             F        F12        F23
 400 F1      -5.000E-06    1.2148            25.1        5.7        3.8
          Normed principal                     95% confidence angles
          susceptibilities                   E12        E23        E13
  -0.5685     -1.1285     -1.3030            2.2        8.2        1.6
+- 0.0222      0.0199      0.0209
                  Principal directions             Normed tensor
Specimen  D        131     228     319       -1.1611  -1.1229  -0.7160
system    I         63       3      26       -0.0478  -0.0056  -0.0716
";
        let r = asc_to_records(sample).unwrap();
        let s = parse(&r).unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].name, "ZZ01_A1");
        assert!((s[0].volume_cm3 - 9.5).abs() < 1e-5);
        assert!((s[0].field_am - 400.0).abs() < 1e-5);
        assert_eq!(s[0].orient.as_ref().unwrap().op, [6, 0, 6, 0]);
        assert!((s[0].orient.as_ref().unwrap().alpha - 35.0).abs() < 1e-5);
        assert!((s[0].inphase.km - 1e-3).abs() < 1e-9);
        assert!((s[0].inphase.conf[0] - 1.2).abs() < 1e-5);
        assert!((s[0].inphase.conf[1] - 0.8).abs() < 1e-5);
        assert!((s[0].inphase.conf[2] - 0.5).abs() < 1e-5);
        assert!((s[0].inphase.ftest[0] - 120.5).abs() < 1e-4);
        let ax = s[0].inphase.axes();
        assert!((ax.dec_inc[0].0 - 310.1).abs() < 0.3 && (ax.dec_inc[0].1 - 21.7).abs() < 0.3);
        // out-of-phase negative Km must keep negative tensor trace
        assert!((s[0].outphase.km + 5e-6).abs() < 1e-11);
        let tr = s[0].outphase.tensor[0][0] + s[0].outphase.tensor[1][1] + s[0].outphase.tensor[2][2];
        assert!(tr < 0.0, "trace must remain negative: {tr}");
        assert!((s[0].outphase.conf[0] - 2.2).abs() < 1e-5);
    }
}
