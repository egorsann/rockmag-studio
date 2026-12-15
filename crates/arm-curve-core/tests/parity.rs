use std::path::Path;

use arm_curve_core::linearity::{
    analyze_linearity, AnalysisOptions, EffectiveMode, FitZeroMode, YMetric,
};
use arm_curve_core::parser::load_dataset;

#[test]
fn parity_with_python_on_real_datasets() {
    let acq = Path::new("/home/xyegor/SynologyDrive/PhD_work/Doc_Data/E_Kaz_data/Kaz_core_samples/core_samples_ARM/core_samples_acquisition/ER26PB002_acquisition.jr6");
    if acq.exists() {
        let ds = load_dataset(acq).expect("load ER26PB002_acquisition.jr6");
        assert_eq!(ds.suggested_x_unit, "µT");
        assert!(ds.companion_txt.is_some());

        let auto_jump = AnalysisOptions {
            fit_zero_mode: FitZeroMode::AutoSkipJump,
            ..Default::default()
        };

        let a23 = &ds.specimens["A23"];
        assert_eq!(a23.len(), 11);
        assert!((a23[0].prec_deg.unwrap() - 26.2).abs() < 0.1);
        assert_eq!(a23[0].sub_positions.len(), 3);
        let ana_23 = analyze_linearity(a23, YMetric::RawModulus, false, auto_jump);
        assert!(ana_23.is_acquisition);
        assert_eq!(ana_23.mode, EffectiveMode::DcLinearity);
        assert_eq!(ana_23.last_linear_x, Some(40.0));
        assert_eq!(ana_23.first_nonlinear_x, Some(60.0));
        assert!((ana_23.slope - 2.190702e-4).abs() < 1e-8);
        assert!((ana_23.r2_linear - 0.998474).abs() < 1e-5);

        let a11 = &ds.specimens["A11"];
        let ana_11 = analyze_linearity(a11, YMetric::RawModulus, false, auto_jump);
        assert!(ana_11.is_acquisition);
        assert_eq!(ana_11.last_linear_x, Some(100.0));
        assert_eq!(ana_11.first_nonlinear_x, Some(200.0));
        assert!((ana_11.slope - 8.050212e-3).abs() < 1e-7);
        assert!((ana_11.r2_linear - 0.998287).abs() < 1e-5);

        // Default is FixStep0
        let ana_default =
            analyze_linearity(a11, YMetric::RawModulus, false, AnalysisOptions::default());
        let ana_fix0 = analyze_linearity(
            a11,
            YMetric::RawModulus,
            false,
            AnalysisOptions {
                fit_zero_mode: FitZeroMode::FixStep0,
                ..Default::default()
            },
        );
        assert_eq!(ana_default.slope, ana_fix0.slope);
        assert_eq!(ana_default.last_linear_x, ana_fix0.last_linear_x);
    }

    let afd = Path::new("/home/xyegor/SynologyDrive/PhD_work/Doc_Data/E_Kaz_data/Kaz_core_samples/core_samples_ARM/core_samples_NRM/NFM_AFD_002+004_fail_no_hood_for_first_half.jr6");
    if afd.exists() {
        let ds = load_dataset(afd).expect("load NFM_AFD_002+004");
        assert_eq!(ds.suggested_x_unit, "mT");
        assert!(ds.companion_txt.is_some());
        let c50 = &ds.specimens["004_C50"];
        assert_eq!(c50.len(), 12);
        assert_eq!(c50[0].x_field, 0.0);
        assert_eq!(c50[11].x_field, 200.0);
        let ana = analyze_linearity(
            c50,
            YMetric::RawModulus,
            false,
            AnalysisOptions {
                x_unit: "mT",
                ..Default::default()
            },
        );
        assert!(!ana.is_acquisition);
        assert_eq!(ana.mode, EffectiveMode::AfDemag);
    }
}
