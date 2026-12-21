//! Preferences persisted as `key=value` lines in `~/.config/arm-curve-studio/settings.txt`.

use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    pub update_check: bool,
    /// Light/dark colours; the shell's Theme menu writes this too. True by default so the tab keeps its
    /// look from before light mode existed.
    pub dark: bool,
    pub last_dir: Option<PathBuf>,
    pub last_file: Option<PathBuf>,
    pub file_tree_open: bool,
    pub file_tree_w: f32,
    pub specimen_kind: String,
    pub vol_corr_enabled: bool,
    pub vol_assumed: f64,
    pub vol_actual: f64,
    pub win: Option<[f32; 2]>,
    /// Pipe-joined keys of the right-hand sidebar cards the user opened by hand; everything not
    /// listed starts folded so the tab is not a wall of open cards on first sight.
    pub open_sections: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            update_check: true,
            dark: true,
            last_dir: None,
            last_file: None,
            file_tree_open: true,
            file_tree_w: 245.0,
            specimen_kind: String::new(),
            vol_corr_enabled: false,
            vol_assumed: 10.0,
            vol_actual: 3.375,
            win: None,
            open_sections: String::new(),
        }
    }
}

pub fn config_dir() -> PathBuf {
    if let Some(x) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(x).join("arm-curve-studio");
    }
    if cfg!(test) {
        return std::env::temp_dir()
            .join(format!("arm_curve_unit_cfg_{}", std::process::id()))
            .join("arm-curve-studio");
    }
    if cfg!(windows) {
        if let Some(a) = std::env::var_os("APPDATA") {
            return PathBuf::from(a).join("arm-curve-studio");
        }
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config").join("arm-curve-studio")
}

fn path() -> PathBuf {
    config_dir().join("settings.txt")
}

impl Prefs {
    pub fn load() -> Prefs {
        let mut p = Prefs::default();
        let Ok(t) = std::fs::read_to_string(path()) else {
            return p;
        };
        for l in t.lines() {
            let Some((k, v)) = l.split_once('=') else {
                continue;
            };
            let f = || v.trim().parse::<f64>().ok();
            let b = || v.trim() == "1" || v.trim() == "true";
            let pb = || {
                if v.trim().is_empty() {
                    None
                } else {
                    Some(PathBuf::from(v.trim()))
                }
            };
            match k.trim() {
                "update_check" => p.update_check = b(),
                "dark" => p.dark = b(),
                "last_dir" => p.last_dir = pb(),
                "last_file" => p.last_file = pb(),
                "file_tree_open" => p.file_tree_open = b(),
                "file_tree_w" => p.file_tree_w = f().unwrap_or(245.0) as f32,
                "specimen_kind" if matches!(v, "Cube" | "Cylinder" | "Other") => p.specimen_kind = v.into(),
                "vol_corr_enabled" => p.vol_corr_enabled = b(),
                "vol_assumed" => p.vol_assumed = f().filter(|&x| x > 0.0).unwrap_or(p.vol_assumed),
                "vol_actual" => p.vol_actual = f().filter(|&x| x > 0.0).unwrap_or(p.vol_actual),
                "open_sections" => p.open_sections = v.trim().to_string(),
                "win" => {
                    let n: Vec<f32> = v.split_whitespace().filter_map(|x| x.parse().ok()).collect();
                    if n.len() == 2 && n[0] > 300.0 && n[1] > 200.0 {
                        p.win = Some([n[0], n[1]]);
                    }
                }
                _ => {}
            }
        }
        p
    }

    pub fn save(&self) {
        let b = |x: bool| if x { "1" } else { "0" };
        let ps = |p: &Option<PathBuf>| p.as_ref().map(|x| x.display().to_string()).unwrap_or_default();
        let mut t = String::new();
        t += &format!("update_check={}\n", b(self.update_check));
        t += &format!("dark={}\n", b(self.dark));
        t += &format!("last_dir={}\n", ps(&self.last_dir));
        t += &format!("last_file={}\n", ps(&self.last_file));
        t += &format!("file_tree_open={}\n", b(self.file_tree_open));
        t += &format!("file_tree_w={:.1}\n", self.file_tree_w);
        t += &format!("specimen_kind={}\n", self.specimen_kind);
        t += &format!("vol_corr_enabled={}\n", b(self.vol_corr_enabled));
        t += &format!("vol_assumed={:.6}\n", self.vol_assumed);
        t += &format!("vol_actual={:.6}\n", self.vol_actual);
        t += &format!("open_sections={}\n", self.open_sections);
        if let Some(w) = self.win {
            t += &format!("win={} {}\n", w[0], w[1]);
        }
        let _ = std::fs::create_dir_all(config_dir());
        let _ = std::fs::write(path(), t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_prefs_match_v04_expectations() {
        let p = Prefs::default();
        assert!(p.update_check);
        assert!(!p.vol_corr_enabled);
        assert!(p.specimen_kind.is_empty());
        assert!((p.vol_assumed - 10.0).abs() < 1e-9);
        assert!((p.vol_actual - 3.375).abs() < 1e-9);
        assert!(p.last_file.is_none());
    }
}
