//! Portable acquisition projects. Ranges count records within a subspecimen,
//! since the instrument interleaves subspecimens in a single run.
use crate::parser::{infer_x_from_tags, load_dataset, Dataset, RemanenceStep, X_PRESETS};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Phase {
    Dc,
    Ac,
    Demag,
    Unknown,
    Skip,
}
impl Phase {
    pub const ALL: [Self; 3] = [Self::Dc, Self::Ac, Self::Demag];
    pub fn label(self) -> &'static str {
        match self {
            Self::Dc => "DC acquisition",
            Self::Ac => "AC acquisition",
            Self::Demag => "AC demagnetisation",
            Self::Unknown => "Choose a stage",
            Self::Skip => "Skip",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Link {
    pub id: String,
    pub specimen: String,
    #[serde(serialize_with = "portable_path")]
    pub path: PathBuf,
    pub start: usize,
    pub end: usize,
    pub phase: Phase,
    pub selected: bool,
    pub tags: Vec<String>,
}

fn portable_path<S: serde::Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
    let parts = path
        .iter()
        .map(|s| {
            s.to_str()
                .ok_or_else(|| serde::ser::Error::custom("Invalid Unicode in source path"))
        })
        .collect::<Result<Vec<_>, S::Error>>()?;
    serializer.serialize_str(&parts.join("/"))
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Project {
    #[serde(default)]
    pub nrm: crate::nrm::Finder,
    pub prefix: String,
    pub preference: String,
    pub layout: String,
    pub links: Vec<Link>,
    #[serde(skip)]
    pub root: PathBuf,
    #[serde(skip)]
    pub data: BTreeMap<PathBuf, Dataset>,
    #[serde(skip)]
    pub warnings: Vec<String>,
    #[serde(skip)]
    original: Option<Vec<u8>>,
}

pub fn valid_prefix(s: &str) -> bool {
    matches!(s.len(), 6 | 9)
        && s.bytes().enumerate().all(|(i, c)| match i {
            0 | 1 | 4 | 5 => c.is_ascii_alphabetic(),
            _ => c.is_ascii_digit(),
        })
}

pub fn project_filename(path: &Path) -> bool {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    [
        "_arm_rockmag_dependancy.json",
        "_arm_dependancy.json",
        "_dependancy.json",
    ]
    .iter()
    .any(|suffix| name.strip_suffix(suffix).is_some_and(valid_prefix))
}

fn identifier(path: &Path, prefix: &str) -> Option<String> {
    for part in path.iter().rev() {
        let s = part.to_str()?.to_ascii_uppercase();
        for (i, w) in s.as_bytes().windows(9).enumerate() {
            if let Ok(id) = std::str::from_utf8(w) {
                if valid_prefix(id) && !s.as_bytes().get(i + 9).is_some_and(u8::is_ascii_digit) {
                    return id.starts_with(prefix).then(|| id.to_owned());
                }
            }
        }
    }
    None
}

fn family(tag: &str) -> Phase {
    let t = tag.to_ascii_uppercase();
    if t.starts_with("AD") || t.starts_with("AF") {
        Phase::Demag
    } else if t.starts_with("DC") {
        Phase::Dc
    } else if t.starts_with("ARM") || t.starts_with("AC") {
        Phase::Ac
    } else {
        Phase::Unknown
    }
}

// A constant ARM tag describes the fixed alternating field during a DC sweep.
// Separate a repeated plateau from an adjacent ramp even with no file boundary.
fn segments(tags: &[String]) -> Vec<(usize, usize, Phase)> {
    let mut out = vec![];
    let mut i = 0;
    while i < tags.len() {
        let mut phase = family(&tags[i]);
        let mut end = i + 1;
        while end < tags.len() && family(&tags[end]) == phase {
            end += 1
        }
        if phase == Phase::Ac {
            let mut j = i;
            while j < end {
                let mut k = j + 1;
                while k < end && tags[k] == tags[j] {
                    k += 1
                }
                if k - j >= 2 && tags[j].to_ascii_uppercase().starts_with("ARM") {
                    if j > i {
                        // A shared endpoint is ambiguous. Keep the ramp's last point.
                        end = j + 1;
                        if k - j == 2 {
                            phase = Phase::Unknown;
                            end = k;
                        }
                    } else {
                        phase = Phase::Dc;
                        end = k;
                    }
                    break;
                }
                j = k;
            }
            if end == i + 1 {
                phase = Phase::Unknown
            }
        }
        out.push((i, end, phase));
        i = end;
    }
    out
}

type Groups = BTreeMap<(String, String, Phase), Vec<usize>>;
impl Project {
    pub fn path(&self) -> PathBuf {
        self.root
            .join(format!("{}_ARM_rockmag_dependancy.json", self.prefix))
    }
    pub fn scan(&mut self) -> Result<(), String> {
        if !valid_prefix(&self.prefix) {
            return Err("Enter a prefix like ER26PB or a full ID like ER26PB002.".into());
        }
        let mut pending = vec![self.root.clone()];
        let mut data = BTreeMap::new();
        let mut warnings = vec![];
        while let Some(dir) = pending.pop() {
            for item in fs::read_dir(&dir).map_err(|e| format!("{} — {e}", dir.display()))? {
                let item = item.map_err(|e| e.to_string())?;
                let path = item.path();
                let kind = item.file_type().map_err(|e| e.to_string())?;
                if kind.is_dir() {
                    pending.push(path);
                    continue;
                }
                if !kind.is_file()
                    || !path
                        .extension()
                        .is_some_and(|x| x.eq_ignore_ascii_case("jr6"))
                {
                    continue;
                }
                let rel = path.strip_prefix(&self.root).unwrap();
                if identifier(rel, &self.prefix).is_none() {
                    continue;
                }
                let lower = rel.to_string_lossy().to_ascii_lowercase();
                if lower.contains("nrm") || lower.contains("natural_remanence") {
                    continue;
                }
                match load_dataset(&path) {
                    Ok(ds) => {
                        data.insert(rel.to_owned(), ds);
                    }
                    Err(e) => warnings.push(format!("{} — {e}", rel.display())),
                }
            }
        }
        if data.is_empty() {
            return Err(format!(
                "No readable .jr6 files for {}. Check the folder and ID. {}",
                self.prefix,
                warnings.join(" ")
            ));
        }
        let mut links = vec![];
        for (path, ds) in &data {
            let id = identifier(path, &self.prefix).unwrap();
            for specimen in &ds.specimen_order {
                let tags: Vec<_> = ds.specimens[specimen]
                    .iter()
                    .map(|s| s.step_tag.clone())
                    .collect();
                let previous: Vec<_> = self
                    .links
                    .iter()
                    .filter(|l| l.path == *path && l.specimen == *specimen)
                    .collect();
                if !previous.is_empty()
                    && previous.iter().flat_map(|l| l.tags.iter()).eq(tags.iter())
                {
                    links.extend(previous.into_iter().cloned());
                    continue;
                }
                for (start, end, phase) in segments(&tags) {
                    links.push(Link {
                        id: id.clone(),
                        specimen: specimen.clone(),
                        path: path.clone(),
                        start,
                        end,
                        phase,
                        selected: false,
                        tags: tags[start..end].to_vec(),
                    });
                }
            }
        }
        for old in self.data.keys().filter(|p| !data.contains_key(*p)) {
            warnings.push(format!("No longer found — {}", old.display()));
        }
        self.data = data;
        self.links = links;
        self.warnings = warnings;
        self.resolve(false);
        Ok(())
    }

    pub fn groups(&self) -> Groups {
        let mut groups = Groups::new();
        for (i, l) in self.links.iter().enumerate() {
            if Phase::ALL.contains(&l.phase) {
                groups
                    .entry((l.id.clone(), l.specimen.clone(), l.phase))
                    .or_default()
                    .push(i);
            }
        }
        groups
    }

    pub fn resolve(&mut self, reset: bool) {
        let token = self.preference.trim().to_lowercase();
        for l in &mut self.links {
            if reset || !Phase::ALL.contains(&l.phase) {
                l.selected = false
            }
        }
        for indices in self.groups().values() {
            if indices.len() == 1 {
                self.links[indices[0]].selected = true;
                continue;
            }
            if indices.iter().filter(|&&i| self.links[i].selected).count() == 1 {
                continue;
            }
            let mut matching = vec![];
            for &i in indices {
                let l = &mut self.links[i];
                l.selected = false;
                if !token.is_empty()
                    && l.path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase()
                        .contains(&token)
                {
                    matching.push(i)
                }
            }
            if let [i] = matching[..] {
                self.links[i].selected = true
            }
        }
    }

    pub fn ready(&self) -> bool {
        let groups = self.groups();
        !groups.is_empty()
            && !self.links.iter().any(|l| l.phase == Phase::Unknown)
            && groups
                .values()
                .all(|v| v.iter().filter(|&&i| self.links[i].selected).count() == 1)
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let mut p: Self = serde_json::from_slice(&bytes)
            .map_err(|_| "Choose an ARM acquisition project JSON.")?;
        p.root = path.parent().ok_or("Missing data folder")?.to_owned();
        if !valid_prefix(&p.prefix) || !p.ready() {
            return Err("Incomplete acquisition project.".into());
        }
        for l in &p.links {
            if !l
                .path
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
                || !l
                    .path
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("jr6"))
                || identifier(&l.path, &p.prefix).as_ref() != Some(&l.id)
                || l.start >= l.end
            {
                return Err("Invalid project link.".into());
            }
            if !p.data.contains_key(&l.path) {
                match load_dataset(&p.root.join(&l.path)) {
                    Ok(ds) => {
                        p.data.insert(l.path.clone(), ds);
                    }
                    Err(e) => {
                        if !p.warnings.contains(&e) {
                            p.warnings.push(e)
                        }
                        continue;
                    }
                }
            }
            if p.records(l).is_none() {
                p.warnings.push(format!(
                    "{} · {} changed. Rescan to review.",
                    l.path.display(),
                    l.specimen
                ))
            }
        }
        let current = p.path();
        if path == current {
            p.original = Some(bytes)
        } else if ["_ARM_dependancy.json", "_dependancy.json"]
            .iter()
            .any(|s| {
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&format!("{}{s}", p.prefix))
            })
        {
            if !path.is_symlink() && fs::hard_link(path, &current).is_ok() {
                fs::remove_file(path).map_err(|e| e.to_string())?;
                p.original = Some(bytes)
            } else {
                p.warnings.push("Couldn’t rename the older project. Check folder permissions and existing projects.".into())
            }
        }
        p.load_nrm();
        Ok(p)
    }

    pub fn save(&mut self) -> Result<(), String> {
        if !valid_prefix(&self.prefix) || !self.ready() {
            return Err("Check the stage assignments and duplicate choices.".into());
        }
        let path = self.path();
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let mut tmp = tempfile::NamedTempFile::new_in(&self.root).map_err(|e| e.to_string())?;
        std::io::Write::write_all(&mut tmp, &bytes).map_err(|e| e.to_string())?;
        if let Some(original) = &self.original {
            if fs::read(&path).as_ref().ok() != Some(original) {
                return Err("The project changed on disk. Reopen it before saving.".into());
            }
            tmp.persist(&path)
        } else {
            tmp.persist_noclobber(&path)
        }
        .map_err(|e| format!("Couldn’t save {} — {e}", path.display()))?;
        self.original = Some(bytes);
        Ok(())
    }

    fn records(&self, l: &Link) -> Option<&[RemanenceStep]> {
        let records = self
            .data
            .get(&l.path)?
            .specimens
            .get(&l.specimen)?
            .get(l.start..l.end)?;
        records
            .iter()
            .map(|s| &s.step_tag)
            .eq(&l.tags)
            .then_some(records)
    }

    pub fn curve(&self, l: &Link) -> Option<(Vec<RemanenceStep>, &'static str, &'static str)> {
        let mut steps = self.records(l)?.to_vec();
        let (fields, _) = infer_x_from_tags(&steps);
        let (xs, unit, note) = if let Some(xs) = fields.filter(|_| steps.len() > 1) {
            if l.phase == Phase::Dc
                && steps
                    .iter()
                    .any(|s| !s.step_tag.to_uppercase().starts_with("DC"))
            {
                (vec![], "step", "DC bias unknown")
            } else {
                (
                    xs,
                    if l.phase == Phase::Dc { "µT" } else { "mT" },
                    "Treatment tags",
                )
            }
        } else if let Some(preset) = X_PRESETS.iter().find(|p| {
            l.phase == Phase::Dc
                && p.unit == "µT"
                && p.values.is_some_and(|v| v.len() == steps.len())
        }) {
            (preset.values.unwrap().to_vec(), "µT", preset.name)
        } else {
            (vec![], "step", "Field unknown")
        };
        for (i, s) in steps.iter_mut().enumerate() {
            s.index = i;
            s.x_field = xs.get(i).copied().unwrap_or((i + 1) as f64)
        }
        Some((steps, unit, note))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(name: &str, tag: &str) -> String {
        format!("{name:<10}{tag:<8}  0.01  0.00  0.30  -2\r\n")
    }
    #[test]
    fn interleaved_stages_duplicates_and_portable_links() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("data");
        fs::create_dir_all(root.join("nested")).unwrap();
        let mut input = String::new();
        for tag in [
            "ARM180", "ARM180", "ARM180", "ARM0", "ARM10", "ARM180", "AD0", "AD10",
        ] {
            for name in ["A11", "A23"] {
                input += &row(name, tag);
            }
        }
        let source = root.join("nested/ER26PB002_run.JR6");
        fs::write(&source, &input).unwrap();
        for fname in [
            "ER26PB002_use.jr6",
            "ER26PB012.jr6",
            "ER26PB0123.jr6",
            "XX26PB002.jr6",
        ] {
            fs::write(root.join(fname), row("A11", "AD0")).unwrap();
        }
        let mut p = Project {
            prefix: "ER26PB".into(),
            root: root.clone(),
            layout: "separate".into(),
            ..Default::default()
        };
        p.scan().unwrap();
        assert_eq!(p.data.len(), 3);
        assert!(!p.ready());
        p.preference = "_use".into();
        p.resolve(true);
        assert!(p.ready());
        assert_eq!(p.groups().len(), 7);
        let ac = p
            .links
            .iter()
            .find(|l| l.phase == Phase::Ac)
            .unwrap()
            .clone();
        let (steps, unit, _) = p.curve(&ac).unwrap();
        assert_eq!(unit, "mT");
        assert_eq!(
            steps.iter().map(|s| s.x_field).collect::<Vec<_>>(),
            [0., 10., 180.]
        );
        assert_eq!(
            p.links
                .iter()
                .filter(|l| l.selected
                    && l.phase == Phase::Demag
                    && l.specimen == "A11"
                    && l.id == "ER26PB002")
                .next()
                .unwrap()
                .path,
            Path::new("ER26PB002_use.jr6")
        );
        p.save().unwrap();
        assert_eq!(fs::read_to_string(source).unwrap(), input);
        let moved = dir.path().join("moved");
        fs::rename(root, &moved).unwrap();
        let legacy = moved.join("ER26PB_DEPENDANCY.JSON");
        let new = moved.join(p.path().file_name().unwrap());
        fs::rename(&new, &legacy).unwrap();
        let mut restored = Project::open(&legacy).unwrap();
        assert!(new.exists() && !legacy.exists());
        assert!(restored.warnings.is_empty());
        assert_eq!(restored.curve(&ac).unwrap().0, steps);
        fs::write(&new, "changed externally").unwrap();
        assert!(restored.save().is_err());
        assert_eq!(fs::read_to_string(new).unwrap(), "changed externally");
    }
}
