//! Preferences: the Settings window's values plus layout and last folders, kept as `key=value` lines in
//! `~/.config/arm-studio/settings.txt` (Linux) or `%APPDATA%\arm-studio\settings.txt` (Windows).

use crate::plots::{Proj, ZijdConf};
use arm_core::jr6::Symbols;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    pub proj: Proj,
    pub zijd: ZijdConf,
    pub sym: Symbols,
    pub site_lat: f64,
    pub site_lon: f64,
    pub show_tips: bool,
    pub dark: bool,
    pub browser_dir: Option<PathBuf>,
    pub open_dir: Option<PathBuf>,
    pub out_dir: Option<PathBuf>,
    pub group_dir: Option<PathBuf>,
    pub browser_open: bool,
    pub browser_w: f32,
    /// width of the sub-specimen tree (tree 2)
    pub tree2_w: f32,
    pub tree2_open: bool,
    pub win: Option<[f32; 2]>,
    /// the specimen file that was open when the program last closed (restored with its folder)
    pub file: Option<PathBuf>,
    /// JR6 file(s) loaded on the Anisotropy page across sessions
    pub aniso_files: Vec<PathBuf>,
    pub aniso_project: Option<PathBuf>,
    pub aniso_project_discovery_done: bool,
    /// the page the program was showing when it last closed, as `mode:tab:coord` tokens
    pub page: Option<String>,
    /// fat red outline around the Out-of-phase AMS button while the out-of-phase AMS is shown
    pub oop_highlight: bool,
    /// Show the Group statistics tab in the ARM tab strip (hidden by default).
    pub show_group_tab: bool,
    pub update_check: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            proj: Proj::Lambert,
            zijd: ZijdConf::default(),
            sym: Symbols::default(),
            site_lat: 50.0,
            site_lon: 14.0,
            show_tips: true,
            dark: true,
            browser_dir: None,
            open_dir: None,
            out_dir: None,
            group_dir: None,
            browser_open: true,
            browser_w: 230.0,
            tree2_w: 200.0,
            tree2_open: true,
            win: None,
            file: None,
            aniso_files: vec![],
            aniso_project: None,
            aniso_project_discovery_done: false,
            page: None,
            oop_highlight: true,
            show_group_tab: false,
            update_check: true,
        }
    }
}

pub fn config_dir() -> PathBuf {
    if let Some(x) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(x).join("arm-studio");
    }
    if cfg!(test) {
        return std::env::temp_dir()
            .join(format!("arm_studio_unit_cfg_{}", std::process::id()))
            .join("arm-studio");
    }
    if cfg!(windows) {
        if let Some(a) = std::env::var_os("APPDATA") {
            return PathBuf::from(a).join("arm-studio");
        }
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    home.join(".config").join("arm-studio")
}

fn path() -> PathBuf {
    config_dir().join("settings.txt")
}

impl Prefs {
    pub fn load() -> Prefs {
        let mut p = Prefs::default();
        let Ok(t) = std::fs::read_to_string(path()) else { return p };
        for l in t.lines() {
            let Some((k, v)) = l.split_once('=') else { continue };
            let f = || v.trim().parse::<f64>().ok();
            let b = || v.trim() == "1" || v.trim() == "true";
            let pb = || if v.trim().is_empty() { None } else { Some(PathBuf::from(v.trim())) };
            match k.trim() {
                "projection" => p.proj = if v.trim() == "lambert" { Proj::Lambert } else { Proj::Wulff },
                "zijd_vertical_we" => p.zijd.vertical_we = b(),
                "zijd_north_top" => p.zijd.north_top = b(),
                "nrm" => p.sym.nrm = v.to_string(),
                "nrm_af" => p.sym.nrm_af = v.to_string(),
                "nrm_th" => p.sym.nrm_th = v.to_string(),
                "af_prefix" => p.sym.af_prefix = v.to_string(),
                "th_prefix" => p.sym.th_prefix = v.to_string(),
                "af_unit" => p.sym.af_unit = v.to_string(),
                "th_unit" => p.sym.th_unit = v.to_string(),
                "pc_prefix" => p.sym.pc_prefix = v.to_string(),
                "gc_prefix" => p.sym.gc_prefix = v.to_string(),
                "m_unit" => p.sym.m_unit = v.to_string(),
                "k_unit" => p.sym.k_unit = v.to_string(),
                "default_op" => {
                    let n: Vec<i32> = v.split_whitespace().filter_map(|x| x.parse().ok()).collect();
                    if n.len() == 4 {
                        p.sym.default_params = [n[0], n[1], n[2], n[3]];
                    }
                }
                "site_lat" => p.site_lat = f().unwrap_or(p.site_lat),
                "site_lon" => p.site_lon = f().unwrap_or(p.site_lon),
                "show_tips" => p.show_tips = b(),
                "dark" => p.dark = b(),
                "browser_dir" => p.browser_dir = pb(),
                "open_dir" => p.open_dir = pb(),
                "out_dir" => p.out_dir = pb(),
                "group_dir" => p.group_dir = pb(),
                "browser_open" => p.browser_open = b(),
                "oop_highlight" => p.oop_highlight = b(),
                "show_group_tab" => p.show_group_tab = b(),
                "update_check" => p.update_check = b(),
                "browser_w" => p.browser_w = f().unwrap_or(230.0) as f32,
                "tree2_w" => p.tree2_w = f().unwrap_or(200.0) as f32,
                "tree2_open" => p.tree2_open = b(),
                "file" => p.file = pb(),
                "aniso_file" => if let Some(ap) = pb() { p.aniso_files.push(ap); },
                "aniso_project" => p.aniso_project = pb(),
                "aniso_project_discovery_done" => p.aniso_project_discovery_done = b(),
                "page" => p.page = if v.trim().is_empty() { None } else { Some(v.trim().to_string()) },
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
        let s = &self.sym;
        let ps = |p: &Option<PathBuf>| p.as_ref().map(|x| x.display().to_string()).unwrap_or_default();
        let b = |x: bool| if x { "1" } else { "0" };
        let mut t = String::new();
        t += &format!("projection={}\n", if self.proj == Proj::Lambert { "lambert" } else { "wulff" });
        t += &format!("zijd_vertical_we={}\nzijd_north_top={}\n", b(self.zijd.vertical_we), b(self.zijd.north_top));
        t += &format!("nrm={}\nnrm_af={}\nnrm_th={}\naf_prefix={}\nth_prefix={}\naf_unit={}\nth_unit={}\npc_prefix={}\ngc_prefix={}\nm_unit={}\nk_unit={}\n", s.nrm, s.nrm_af, s.nrm_th, s.af_prefix, s.th_prefix, s.af_unit, s.th_unit, s.pc_prefix, s.gc_prefix, s.m_unit, s.k_unit);
        t += &format!("default_op={} {} {} {}\n", s.default_params[0], s.default_params[1], s.default_params[2], s.default_params[3]);
        t += &format!("site_lat={}\nsite_lon={}\nshow_tips={}\ndark={}\n", self.site_lat, self.site_lon, b(self.show_tips), b(self.dark));
        t += &format!("browser_dir={}\nopen_dir={}\nout_dir={}\ngroup_dir={}\n", ps(&self.browser_dir), ps(&self.open_dir), ps(&self.out_dir), ps(&self.group_dir));
        t += &format!("browser_open={}\nbrowser_w={}\ntree2_w={}\ntree2_open={}\noop_highlight={}\nshow_group_tab={}\nupdate_check={}\n", b(self.browser_open), self.browser_w, self.tree2_w, b(self.tree2_open), b(self.oop_highlight), b(self.show_group_tab), b(self.update_check));
        if let Some(w) = self.win {
            t += &format!("win={} {}\n", w[0], w[1]);
        }
        if let Some(f) = &self.file {
            t += &format!("file={}\n", f.display());
        }
        if let Some(project) = &self.aniso_project { t += &format!("aniso_project={}\n", project.display()); }
        t += &format!("aniso_project_discovery_done={}\n", b(self.aniso_project_discovery_done));
        for af in &self.aniso_files {
            t += &format!("aniso_file={}\n", af.display());
        }
        if let Some(pg) = &self.page {
            t += &format!("page={pg}\n");
        }
        let _ = std::fs::create_dir_all(config_dir());
        let _ = std::fs::write(path(), t);
    }
}
