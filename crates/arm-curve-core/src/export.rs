//! CSV export for analyzed ARM / IRM / AFD curves.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use crate::linearity::{extract_xy, LinearityAnalysis, YMetric};
use crate::parser::{fmt_compact, Dataset};

fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub fn export_csv(
    path: &Path,
    dataset: &Dataset,
    analyses: &HashMap<String, LinearityAnalysis>,
    metric: YMetric,
    subtract_step0: bool,
    x_unit: &str,
    volume_scale: f64,
) -> std::io::Result<()> {
    let file = File::create(path)?;
    let mut w = BufWriter::new(file);

    writeln!(
        w,
        "Specimen,StepIdx,Field_{},Tag,VolumeScale,Mx_Am,My_Am,Mz_Am,Modulus_Am,Y_Metric,LocalSlope,Dev_Pct,Prec_deg,Prec_pct,LinearLimit_X",
        csv_escape(x_unit)
    )?;

    for name in &dataset.specimen_order {
        let Some(steps) = dataset.specimens.get(name) else {
            continue;
        };
        let ordered = crate::linearity::sort_steps(steps);
        let (x, y, _) = extract_xy(&ordered, metric, subtract_step0, volume_scale);
        let ana = analyses.get(name);
        let lin_x = ana
            .and_then(|a| a.last_linear_x)
            .map(fmt_compact)
            .unwrap_or_default();

        for (i, st) in ordered.iter().enumerate() {
            let slope_str = ana
                .and_then(|a| a.local_slopes.get(i).copied())
                .filter(|v| v.is_finite())
                .map(|v| format!("{v:.6e}"))
                .unwrap_or_default();
            let dev_str = ana
                .and_then(|a| a.dev_pct.get(i).copied())
                .filter(|v| v.is_finite())
                .map(|v| format!("{v:.2}"))
                .unwrap_or_default();
            let prec_deg = st.prec_deg.map(|v| format!("{v:.2}")).unwrap_or_default();
            let prec_pct = st.prec_pct.map(|v| format!("{v:.2}")).unwrap_or_default();

            writeln!(
                w,
                "{},{},{},{},{:.6},{:.6e},{:.6e},{:.6e},{:.6e},{:.6e},{},{},{},{},{}",
                csv_escape(name),
                st.index + 1,
                fmt_compact(x[i]),
                csv_escape(&st.step_tag),
                volume_scale,
                st.mx * volume_scale,
                st.my * volume_scale,
                st.mz * volume_scale,
                st.modulus * volume_scale,
                y[i],
                slope_str,
                dev_str,
                prec_deg,
                prec_pct,
                lin_x,
            )?;
        }
    }

    w.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linearity::{analyze_linearity, AnalysisOptions};
    use crate::parser::RemanenceStep;

    #[test]
    fn test_export_csv_writes_15_columns_with_volume_scale() {
        let steps = vec![
            RemanenceStep {
                index: 0,
                specimen: "A23".into(),
                step_tag: "ARM0".into(),
                x_field: 0.0,
                mz: 0.0,
                modulus: 0.0,
                prec_deg: Some(1.5),
                prec_pct: Some(2.0),
                ..Default::default()
            },
            RemanenceStep {
                index: 1,
                specimen: "A23".into(),
                step_tag: "ARM10".into(),
                x_field: 10.0,
                mz: 0.1,
                modulus: 0.1,
                ..Default::default()
            },
            RemanenceStep {
                index: 2,
                specimen: "A23".into(),
                step_tag: "ARM20".into(),
                x_field: 20.0,
                mz: 0.2,
                modulus: 0.2,
                ..Default::default()
            },
        ];
        let mut specimens = HashMap::new();
        specimens.insert("A23".to_string(), steps.clone());
        let ds = Dataset {
            source_path: "test.jr6".into(),
            companion_txt: None,
            specimen_order: vec!["A23".into()],
            specimens,
            x_source_note: String::new(),
            suggested_x_unit: "µT".into(),
        };
        let mut analyses = HashMap::new();
        let vscale = 10.0 / 3.375;
        analyses.insert(
            "A23".to_string(),
            analyze_linearity(
                &steps,
                YMetric::RawModulus,
                false,
                AnalysisOptions {
                    volume_scale: vscale,
                    ..Default::default()
                },
            ),
        );
        let mut out = std::env::temp_dir();
        out.push("arm_curve_export_test.csv");
        export_csv(
            &out,
            &ds,
            &analyses,
            YMetric::RawModulus,
            false,
            "µT",
            vscale,
        )
        .unwrap();
        let text = std::fs::read_to_string(&out).unwrap();
        let _ = std::fs::remove_file(&out);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].split(',').count(), 15);
        assert!(lines[0].starts_with("Specimen,StepIdx,Field_µT,Tag,VolumeScale,"));
    }
}
