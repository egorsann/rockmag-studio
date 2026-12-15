//! Number formatting as Visual Basic 6 prints a `Single` (Remasoft writes intensities this way): up to 7
//! significant digits, trailing zeros dropped, and the `1.234567E-03` form when the plain form would need more
//! than 7 digits after the leading zeros (seen in Remasoft's files: `0.5578468`, `7.801981E-03`).

pub fn vb_single(x: f64) -> String {
    if x == 0.0 || !x.is_finite() {
        return "0".into();
    }
    let neg = x < 0.0;
    let a = x.abs();
    // 7 significant digits
    let e = a.log10().floor() as i32;
    let mut mant = a / 10f64.powi(e);
    let mut digits = (mant * 1e6).round() as i64;
    let mut e = e;
    if digits >= 10_000_000 {
        digits /= 10;
        e += 1;
    }
    mant = digits as f64 / 1e6;
    let _ = mant;
    let ds = format!("{digits:07}");
    let ds = ds.trim_end_matches('0');
    let ds = if ds.is_empty() { "0" } else { ds };
    let nsig = ds.len() as i32;
    let sign = if neg { "-" } else { "" };
    // plain form: digits after the decimal point = nsig - 1 - e (when e < 0 this includes the leading zeros)
    let after = nsig - 1 - e;
    let plain_ok = if e < 0 { after <= 7 } else { e < 7 };
    if plain_ok {
        if e >= 0 {
            let int_len = (e + 1) as usize;
            if ds.len() <= int_len {
                format!("{sign}{}{}", ds, "0".repeat(int_len - ds.len()))
            } else {
                format!("{sign}{}.{}", &ds[..int_len], &ds[int_len..])
            }
        } else {
            format!("{sign}0.{}{}", "0".repeat((-e - 1) as usize), ds)
        }
    } else {
        let m = if ds.len() > 1 { format!("{}.{}", &ds[..1], &ds[1..]) } else { ds.to_string() };
        let es = if e < 0 { format!("E-{:02}", -e) } else { format!("E+{:02}", e) };
        format!("{sign}{m}{es}")
    }
}

/// A Remasoft-style exponent form used in labels, e.g. `20.1e+00` (3 significant digits, exponent a multiple of 3).
pub fn eng3(x: f64) -> String {
    if x == 0.0 || !x.is_finite() {
        return "0.00e+00".into();
    }
    let e = (x.abs().log10() / 3.0).floor() as i32 * 3;
    let m = x / 10f64.powi(e);
    let s = if m.abs() >= 100.0 { format!("{m:.0}") } else if m.abs() >= 10.0 { format!("{m:.1}") } else { format!("{m:.2}") };
    format!("{s}e{}{:02}", if e < 0 { '-' } else { '+' }, e.abs())
}

/// `3.57e+00` form used for the Zijderveld unit label.
pub fn sci2(x: f64) -> String {
    let s = format!("{x:.2e}");
    // Rust writes 3.57e0; make it e+00
    if let Some((m, e)) = s.split_once('e') {
        let ev: i32 = e.parse().unwrap_or(0);
        format!("{m}e{}{:02}", if ev < 0 { '-' } else { '+' }, ev.abs())
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn like_vb() {
        assert_eq!(vb_single(32.91534), "32.91534");
        assert_eq!(vb_single(0.5578468), "0.5578468");
        assert_eq!(vb_single(0.007801981), "7.801981E-03");
        assert_eq!(vb_single(0.1063143), "0.1063143");
        assert_eq!(vb_single(6.591794), "6.591794");
        assert_eq!(vb_single(14.0), "14");
        assert_eq!(vb_single(0.05), "0.05");
        assert_eq!(vb_single(-2.5), "-2.5");
        assert_eq!(vb_single(123456789.0), "1.234568E+08");
        assert_eq!(eng3(20.1), "20.1e+00");
        assert_eq!(eng3(0.0108), "10.8e-03");
        assert_eq!(sci2(3.57), "3.57e+00");
    }
}
