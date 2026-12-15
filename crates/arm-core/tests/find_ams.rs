//! `find_ams` on the folder layouts users have: one folder per core, and everything in one folder.
use arm_core::aniso::{find_ams, AmsFind};
use std::path::{Path, PathBuf};

fn ams_record(name: &str) -> Vec<u8> {
    let mut r = vec![0u8; 640];
    r[..name.len()].copy_from_slice(name.as_bytes());
    for (k, v) in [1.0f32, 1.0, 1.0, 0.0, 0.0, 0.0].iter().enumerate() {
        r[212 + 4 * k..216 + 4 * k].copy_from_slice(&v.to_le_bytes());
    }
    r
}

fn put(p: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

fn root(name: &str) -> PathBuf {
    let r = Path::new(env!("CARGO_TARGET_TMPDIR")).join("find_ams").join(name);
    std::fs::create_dir_all(&r).unwrap();
    r
}

#[test]
fn one_folder_per_core() {
    let r = root("per_core");
    let jr6 = r.join("core_samples_ARM/core_samples_AIRM/SITE1_AIRM/SITE1_AIRM_use.jr6");
    put(&jr6, b"");
    put(&r.join("core_samples_AMS/SITE1_AMS/SITE1.ams"), &ams_record("C1"));
    put(&r.join("core_samples_AMS/SITE1_AMS/SITE1_use.ams"), &ams_record("C1"));
    put(&r.join("core_samples_AMS/SITE2_AMS/SITE2_use.ams"), &ams_record("C1"));
    match find_ams(&jr6, &["C1".into()]) {
        AmsFind::Found(p, _) => assert!(p.ends_with("SITE1_AMS/SITE1_use.ams"), "{p:?}"),
        x => panic!("{x:?}"),
    }
}

#[test]
fn everything_in_one_folder() {
    let r = root("flat");
    let jr6 = r.join("SITE1_AIRM.jr6");
    put(&jr6, b"");
    put(&r.join("SITE1_use.ams"), &ams_record("C1"));
    put(&r.join("SITE10_use.ams"), &ams_record("C1")); // a different core whose name starts the same way
    put(&r.join("SITE2_use.ams"), &ams_record("C1"));
    match find_ams(&jr6, &["C1".into()]) {
        AmsFind::Found(p, how) => {
            assert!(p.ends_with("SITE1_use.ams"), "{p:?}");
            assert!(how.contains("next to"));
        }
        x => panic!("{x:?}"),
    }
}

#[test]
fn unknown_file_name_matched_by_specimens_or_left_open() {
    let r = root("by_names");
    let jr6 = r.join("airm_session3.jr6");
    put(&jr6, b"");
    let mut a = ams_record("C1");
    a.extend(ams_record("C2"));
    put(&r.join("coreA_use.ams"), &a);
    put(&r.join("coreB_use.ams"), &ams_record("D9"));
    match find_ams(&jr6, &["C1".into(), "C2".into()]) {
        AmsFind::Found(p, _) => assert!(p.ends_with("coreA_use.ams")),
        x => panic!("{x:?}"),
    }
    // two cores with the same cube names: no guess
    let r = root("ambiguous");
    let jr6 = r.join("airm_session4.jr6");
    put(&jr6, b"");
    put(&r.join("coreA_use.ams"), &ams_record("C1"));
    put(&r.join("coreB_use.ams"), &ams_record("C1"));
    assert!(matches!(find_ams(&jr6, &["C1".into()]), AmsFind::Ambiguous(v) if v.len() == 2));
    // a broken .ams file is skipped, nothing found
    let r = root("broken");
    let jr6 = r.join("x.jr6");
    put(&jr6, b"");
    put(&r.join("junk.ams"), b"not an ams file");
    assert_eq!(find_ams(&jr6, &["C1".into()]), AmsFind::None);
}
