//! Preferences persisted in `~/.config/rockmag-studio/settings.txt`.

use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StudioTab {
    Ams,
    Arm,
    ArmCurve,
    Tx,
}

impl StudioTab {
    pub const ALL: [StudioTab; 4] = [
        StudioTab::Ams,
        StudioTab::Arm,
        StudioTab::ArmCurve,
        StudioTab::Tx,
    ];

    pub fn label(self) -> &'static str {
        match self {
            StudioTab::Ams => "AMS",
            StudioTab::Arm => "ARM",
            StudioTab::ArmCurve => "ARM Curve",
            StudioTab::Tx => "TX",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            StudioTab::Ams => "Anisotropy of Magnetic Susceptibility",
            StudioTab::Arm => "Remanence & AIRM/AARM Anisotropy",
            StudioTab::ArmCurve => "JR-6A / REMA6W Curve & Linearity Inspector",
            StudioTab::Tx => "Thermomagnetic Susceptibility (T-\u{03c7})",
        }
    }

    pub fn token(self) -> &'static str {
        match self {
            StudioTab::Ams => "ams",
            StudioTab::Arm => "arm",
            StudioTab::ArmCurve => "arm-curve",
            StudioTab::Tx => "tx",
        }
    }

    pub fn from_token(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "ams" => Some(StudioTab::Ams),
            "arm" => Some(StudioTab::Arm),
            "arm-curve" | "curve" => Some(StudioTab::ArmCurve),
            "tx" => Some(StudioTab::Tx),
            _ => None,
        }
    }
}

/// The sheet bar's Theme menu choice. None means "nobody has picked a global theme yet": every tab then
/// behaves exactly as it did before the Theme menu existed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlobalTheme {
    Light,
    Dark,
}

impl GlobalTheme {
    pub fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }
    pub fn token(self) -> &'static str {
        if self.is_dark() { "dark" } else { "light" }
    }
    pub fn from_token(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    pub active_tab: StudioTab,
    pub update_check: bool,
    pub win: Option<[f32; 2]>,
    pub theme: Option<GlobalTheme>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            active_tab: StudioTab::Ams,
            update_check: true,
            win: None,
            theme: None,
        }
    }
}

pub fn config_dir() -> PathBuf {
    if let Some(x) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(x).join("rockmag-studio");
    }
    if cfg!(windows) {
        if let Some(a) = std::env::var_os("APPDATA") {
            return PathBuf::from(a).join("rockmag-studio");
        }
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config").join("rockmag-studio")
}

fn path() -> PathBuf {
    config_dir().join("settings.txt")
}

impl Prefs {
    pub fn load() -> Self {
        let mut p = Self::default();
        let Ok(t) = std::fs::read_to_string(path()) else {
            return p;
        };
        for l in t.lines() {
            let Some((k, v)) = l.split_once('=') else {
                continue;
            };
            match k.trim() {
                "active_tab" => {
                    if let Some(tab) = StudioTab::from_token(v) {
                        p.active_tab = tab;
                    }
                }
                "update_check" => p.update_check = v.trim() == "1" || v.trim() == "true",
                "theme" => p.theme = GlobalTheme::from_token(v),
                "win" => {
                    let n: Vec<f32> = v.split_whitespace().filter_map(|x| x.parse().ok()).collect();
                    if n.len() == 2 && n[0] > 500.0 && n[1] > 350.0 {
                        p.win = Some([n[0], n[1]]);
                    }
                }
                _ => {}
            }
        }
        p
    }

    pub fn save(&self) {
        let mut t = String::new();
        t += &format!("active_tab={}\n", self.active_tab.token());
        t += &format!("update_check={}\n", if self.update_check { "1" } else { "0" });
        if let Some(th) = self.theme {
            t += &format!("theme={}\n", th.token());
        }
        if let Some(w) = self.win {
            t += &format!("win={} {}\n", w[0], w[1]);
        }
        let _ = std::fs::create_dir_all(config_dir());
        let _ = std::fs::write(path(), t);
    }
}
