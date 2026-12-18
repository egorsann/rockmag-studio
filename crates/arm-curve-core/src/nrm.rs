//! NRM demagnetisation is an independent measurement, never a fit input.
use crate::parser::{load_dataset, RemanenceStep};
use crate::project::{valid_prefix, Project};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Run {
    pub id: String,
    pub specimen: String,
    pub file: String,
    pub source_name: String,
    pub selected: bool,
    #[serde(default)]
    pub manual: bool,
    #[serde(skip)]
    pub points: Vec<(f64, f64)>,
}

impl Run {
    pub fn flagged(&self) -> bool {
        let name = self.file.to_ascii_lowercase();
        ["fail", "no_hood", "conflict", "reject", "bad"]
            .iter()
            .any(|s| name.contains(s))
    }
    pub fn residual(&self) -> Option<f64> {
        let mut measured = self.points.iter().filter(|p| p.0 == 200.);
        let first = measured.next()?.1;
        measured.next().is_none().then_some(first)
    }
    pub fn scaled(
        &self,
        volume: f64,
        arm_max: Option<f64>,
    ) -> Option<(Option<f64>, Vec<(f64, f64)>)> {
        let divisor = arm_max.unwrap_or(1.);
        if !divisor.is_finite() || divisor <= 0. {
            return None;
        }
        let scale = volume / divisor;
        Some((
            self.residual().map(|m| m * scale),
            self.points.iter().map(|&(x, m)| (x, m * scale)).collect(),
        ))
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Finder {
    pub folder: Option<String>,
    pub runs: Vec<Run>,
    #[serde(skip)]
    pub notes: Vec<String>,
}

fn coordinates(steps: &[RemanenceStep]) -> Vec<(f64, f64)> {
    let mut points = vec![];
    for step in steps {
        let tag = step.step_tag.trim().to_ascii_uppercase();
        let x = if tag == "NRM" {
            0.
        } else if let Some(field) = tag.strip_prefix("AD").or_else(|| tag.strip_prefix("AF")) {
            let Ok(x) = field.trim().parse::<f64>() else {
                return vec![];
            };
            if !x.is_finite() || x < 0. {
                return vec![];
            }
            x
        } else {
            return vec![];
        };
        if !step.modulus.is_finite() || points.last().is_some_and(|&(prev, _)| x < prev) {
            return vec![];
        }
        points.push((x, step.modulus))
    }
    if points.iter().all(|p| p.0 == 0.) {
        points.clear()
    }
    points
}

fn matches(path: &Path, name: &str, id: &str, specimen: &str) -> bool {
    if !valid_prefix(id) || id.len() != 9 {
        return false;
    }
    let n = name.to_ascii_uppercase();
    let raw = specimen.to_ascii_uppercase();
    let short = &id[6..];
    let s = raw
        .strip_prefix(&format!("{short}_"))
        .or_else(|| raw.strip_prefix(&format!("{id}_")))
        .unwrap_or(&raw);
    let qualified = n == format!("{short}_{s}") || n == format!("{id}_{s}");
    if !qualified && n != s {
        return false;
    }
    for part in path.iter().rev() {
        let part = part.to_string_lossy().to_ascii_uppercase();
        for (i, w) in part.as_bytes().windows(9).enumerate() {
            let Ok(found) = std::str::from_utf8(w) else {
                continue;
            };
            if !valid_prefix(found) || part.as_bytes().get(i + 9).is_some_and(u8::is_ascii_digit) {
                continue;
            }
            if !found.starts_with(&id[..6]) {
                return false;
            }
            let mut numbers = vec![&found[6..]];
            let mut tail = &part[i + 9..];
            while let Some(more) = tail.strip_prefix('+') {
                let Some(num) = more.get(..3) else { break };
                if !num.bytes().all(|b| b.is_ascii_digit()) {
                    break;
                }
                numbers.push(num);
                tail = &more[3..]
            }
            return numbers.contains(&short) && (numbers.len() == 1 || qualified);
        }
    }
    n == format!("{id}_{s}")
}

fn portable(path: &Path) -> String {
    path.to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/")
}

impl Project {
    pub fn set_nrm_folder(&mut self, dir: &Path) {
        let folder = if let Ok(rel) = dir.strip_prefix(&self.root) {
            portable(rel)
        } else if let Some(rel) = self.root.parent().and_then(|d| dir.strip_prefix(d).ok()) {
            format!("../{}", portable(rel))
        } else {
            portable(dir)
        };
        if self.nrm.folder.as_ref() != Some(&folder) {
            self.nrm = Finder {
                folder: Some(folder),
                ..Default::default()
            }
        }
    }
    pub fn nrm_folder(&self) -> Option<PathBuf> {
        self.nrm.folder.as_ref().map(|s| self.root.join(s))
    }
    /// Offer the valid runs from one explicitly chosen file. Never guess a replacement.
    pub fn offer_nrm_file(&mut self, id: &str, specimen: &str, path: &Path) -> Result<(), String> {
        let root = self.nrm_folder().ok_or("Choose an NRM folder first.")?;
        if !path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("jr6"))
        {
            return Err("Choose a .jr6 file.".into());
        }
        let full = path.canonicalize().map_err(|e| e.to_string())?;
        if self
            .data
            .values()
            .any(|d| d.source_path.canonicalize().is_ok_and(|f| f == full))
        {
            return Err("That file is already an ARM measurement. Choose an NRM file.".into());
        }
        let ds = load_dataset(path).map_err(|e| e.to_string())?;
        let file = portable(path.strip_prefix(&root).unwrap_or(path));
        let mut found = false;
        for (name, steps) in &ds.specimens {
            let points = coordinates(steps);
            if points.is_empty() {
                continue;
            }
            found = true;
            if let Some(old) = self.nrm.runs.iter_mut().find(|r| {
                r.id == id && r.specimen == specimen && r.file == file && r.source_name == *name
            }) {
                old.points = points;
                continue;
            }
            self.nrm.runs.push(Run {
                id: id.into(),
                specimen: specimen.into(),
                file: file.clone(),
                source_name: name.clone(),
                points,
                selected: false,
                manual: true,
            });
        }
        if !found {
            return Err("No usable AF demagnetisation steps in this file.".into());
        }
        Ok(())
    }

    pub fn discover_nrm(&mut self) {
        if self.nrm.folder.is_none() {
            let parent = self.root.parent().unwrap_or(&self.root);
            let dirs = [
                self.root.join("NRM"),
                self.root.join("core_samples_NRM"),
                parent.join("core_samples_NRM"),
                parent.join("NRM"),
            ];
            let dir = dirs
                .iter()
                .find(|d| d.is_dir())
                .unwrap_or(&self.root)
                .clone();
            self.set_nrm_folder(&dir);
        }
        let root = self.nrm_folder().unwrap();
        let mut pending = vec![root.clone()];
        let mut runs = vec![];
        let arm_paths: BTreeSet<_> = self
            .data
            .values()
            .filter_map(|d| d.source_path.canonicalize().ok())
            .collect();
        let mut notes = vec![];
        let keys: BTreeSet<_> = self
            .links
            .iter()
            .filter(|l| l.selected)
            .map(|l| (&l.id, &l.specimen))
            .collect();
        while let Some(dir) = pending.pop() {
            let Ok(items) = fs::read_dir(&dir) else {
                notes.push(format!("Couldn’t open {}", dir.display()));
                continue;
            };
            for item in items.flatten() {
                let path = item.path();
                if path.is_symlink() {
                    continue;
                }
                if path.is_dir() {
                    pending.push(path);
                    continue;
                }
                if !path
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("jr6"))
                {
                    continue;
                }
                let rel = path.strip_prefix(&root).unwrap();
                if path.canonicalize().is_ok_and(|p| arm_paths.contains(&p)) {
                    continue;
                }
                let file = portable(rel);
                let Ok(ds) = load_dataset(&path) else {
                    notes.push(format!("{file} — unreadable"));
                    continue;
                };
                let before = runs.len();
                for (name, steps) in &ds.specimens {
                    for &(id, specimen) in &keys {
                        if !matches(rel, name, id, specimen) {
                            continue;
                        }
                        let points = coordinates(steps);
                        if points.is_empty() {
                            continue;
                        }
                        let selected = self.nrm.runs.iter().any(|r| {
                            r.selected
                                && r.file == file
                                && r.id == *id
                                && r.specimen == *specimen
                                && r.source_name == *name
                        });
                        runs.push(Run {
                            id: id.clone(),
                            specimen: specimen.clone(),
                            file: file.clone(),
                            source_name: name.clone(),
                            selected,
                            manual: false,
                            points,
                        });
                    }
                }
                if runs.len() == before {
                    notes.push(format!(
                        "{file} — no matching subspecimen with labelled AF steps"
                    ))
                }
            }
        }
        // Explicit choices can be outside the scan folder or use a different specimen label.
        for old in self.nrm.runs.iter().filter(|r| r.manual && r.selected) {
            if keys.contains(&(&old.id, &old.specimen))
                && !runs.iter().any(|r| {
                    r.id == old.id
                        && r.specimen == old.specimen
                        && r.file == old.file
                        && r.source_name == old.source_name
                })
            {
                runs.push(old.clone());
            }
        }
        runs.sort_by_key(|r| {
            (
                r.id.clone(),
                r.specimen.clone(),
                r.file.clone(),
                r.source_name.clone(),
            )
        });
        for (id, specimen) in keys {
            let mut candidates = runs
                .iter_mut()
                .filter(|r| r.id == *id && r.specimen == *specimen);
            if let (Some(r), None) = (candidates.next(), candidates.next()) {
                if !r.flagged()
                    && !self
                        .nrm
                        .runs
                        .iter()
                        .any(|old| old.id == *id && old.specimen == *specimen)
                {
                    r.selected = true;
                }
            }
        }
        self.nrm.runs = runs;
        self.nrm.notes = notes;
    }

    pub fn load_nrm(&mut self) {
        let Some(root) = self.nrm_folder() else {
            return;
        };
        for run in self.nrm.runs.iter_mut().filter(|r| r.selected) {
            let path = root.join(&run.file);
            if path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("jr6"))
                && (run.manual
                    || matches(
                        Path::new(&run.file),
                        &run.source_name,
                        &run.id,
                        &run.specimen,
                    ))
            {
                if let Ok(ds) = load_dataset(&path) {
                    if let Some(steps) = ds.specimens.get(&run.source_name) {
                        run.points = coordinates(steps)
                    }
                }
            }
            if run.points.is_empty() {
                self.warnings.push(format!(
                    "NRM unavailable for {} / {} — {}",
                    run.id, run.specimen, run.file
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combined_nrm_matches_only_the_right_core_and_reopens() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("tests");
        let nrm = tmp.path().join("core_samples_NRM");
        fs::create_dir(&folder).unwrap();
        fs::create_dir(&nrm).unwrap();
        let row = |name: &str, tag: &str| format!("{name:<10}{tag:<8}  0.00  0.00  0.30  -2\n");
        for id in ["002", "012"] {
            fs::write(
                folder.join(format!("ER26PB{id}_demag.jr6")),
                row("A11", "AD0") + &row("A11", "AD200"),
            )
            .unwrap();
        }
        let file = nrm.join("ER26PB002+004_fail.jr6");
        let bytes = row("002_A11", "AD0")
            + &row("004_A11", "AD0")
            + &row("002_A11", "AD200")
            + &row("004_A11", "AD200");
        fs::write(&file, &bytes).unwrap();
        fs::write(
            nrm.join("ER26PB012_NRM.jr6"),
            row("A11", "NRM") + &row("A11", "NRM"),
        )
        .unwrap();
        let mut p = Project::default();
        p.prefix = "ER26PB".into();
        p.root = folder;
        p.scan().unwrap();
        p.discover_nrm();
        assert_eq!(p.nrm.runs.len(), 1);
        let run = &mut p.nrm.runs[0];
        assert_eq!(run.id, "ER26PB002");
        assert!(!run.selected);
        run.selected = true;
        p.save().unwrap();
        let restored = Project::open(&p.path()).unwrap();
        let run = &restored.nrm.runs[0];
        assert_eq!(run.points.len(), 2);
        assert_eq!(run.scaled(2., Some(0.06)).unwrap().0, Some(0.1));
        assert_eq!(run.scaled(2., None).unwrap().0, Some(0.006));
        assert_eq!(fs::read_to_string(&file).unwrap(), bytes);
        let alternate = tmp.path().join("different.JR6");
        fs::write(&alternate, row("OTHER", "AD0") + &row("OTHER", "AD200")).unwrap();
        p.offer_nrm_file("ER26PB012", "A11", &alternate).unwrap();
        assert!(!p.nrm.runs[1].selected);
        p.nrm.runs[1].selected = true;
        p.save().unwrap();
        let mut review = Project::open(&p.path()).unwrap();
        review.discover_nrm();
        assert_eq!(review.nrm.runs.len(), 2);
        assert!(review
            .nrm
            .runs
            .iter()
            .all(|r| r.selected && r.points.len() == 2));
        assert_eq!(review.nrm.runs[1].source_name, "OTHER");
        fs::write(&file, row("002_A11", "AD0") + &row("002_A11", "AD160")).unwrap();
        let restored = Project::open(&p.path()).unwrap();
        assert!(restored.nrm.runs[0].residual().is_none());
        fs::write(&file, bytes + &row("002_A11", "AD200")).unwrap();
        assert!(Project::open(&p.path()).unwrap().nrm.runs[0]
            .residual()
            .is_none());
    }
}
