//! A specimen: its header (site, orientation, rock data) and its records (demagnetization steps, principal
//! components and great circles). This is what a Remasoft specimen file (`.rs3`) holds.

use crate::dir::*;
use crate::orient::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Natural remanent magnetization (first record, ID `N`).
    Nrm,
    /// A demagnetization / magnetization step (ID `M`).
    Step,
    /// A principal component from line-find analysis (ID `C`).
    Component,
    /// The pole to a great circle (ID `G`).
    GreatCircle,
}

impl Kind {
    pub fn id(self) -> char {
        match self {
            Kind::Nrm => 'N',
            Kind::Step => 'M',
            Kind::Component => 'C',
            Kind::GreatCircle => 'G',
        }
    }
    pub fn from_id(c: char) -> Kind {
        match c.to_ascii_uppercase() {
            'N' => Kind::Nrm,
            'C' => Kind::Component,
            'G' => Kind::GreatCircle,
            _ => Kind::Step,
        }
    }
    pub fn is_demag(self) -> bool {
        matches!(self, Kind::Nrm | Kind::Step)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DemagType {
    Af,
    Thermal,
    #[default]
    Unknown,
}

impl DemagType {
    pub fn label(self) -> &'static str {
        match self {
            DemagType::Af => "AF demag",
            DemagType::Thermal => "Thermal demag",
            DemagType::Unknown => "N/A",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub kind: Kind,
    /// The state as written (step value without prefix, e.g. `20`, or a component name).
    pub state: String,
    /// Intensity of magnetization (A/m by default).
    pub m: f64,
    /// Unit vector in specimen coordinates.
    pub dir: V3,
    /// Precision of the measurement (steps) or MAD (components, great circles), degrees.
    pub prec: f64,
    /// Susceptibility after the step (in the file's susceptibility unit), if measured.
    pub k: Option<f64>,
    pub limit1: String,
    pub limit2: String,
    pub note: String,
    /// Directions as read from a specimen file per coordinate system (Spec, Geo, Tilt, Full), 0.1 degree. They are
    /// shown and written back unchanged until the orientation is edited (`Specimen::clear_stored`).
    pub stored: [Option<(f64, f64)>; 4],
}

impl Record {
    pub fn new(kind: Kind, state: &str, vector: V3) -> Record {
        Record {
            kind,
            state: state.to_string(),
            m: norm(vector),
            dir: unit(vector),
            prec: 0.0,
            k: None,
            limit1: String::new(),
            limit2: String::new(),
            note: String::new(),
            stored: [None; 4],
        }
    }

    /// Numerical demagnetization value of the state (`20` for "20", "A20" or "20mT"); `None` for text.
    pub fn value(&self) -> Option<f64> {
        if self.kind == Kind::Nrm {
            return Some(parse_number(&self.state).unwrap_or(0.0));
        }
        if self.kind.is_demag() {
            parse_number(&self.state)
        } else {
            None
        }
    }
    pub fn vector(&self) -> V3 {
        scale(self.dir, self.m)
    }
}

/// First number found in a state label (`AD15` -> 15, `T500` -> 500, `U10` -> 10, `2.5mT` -> 2.5).
pub fn parse_number(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && !(b[i].is_ascii_digit() || (b[i] == b'.' && i + 1 < b.len() && b[i + 1].is_ascii_digit())) {
        i += 1;
    }
    if i == b.len() {
        return None;
    }
    let start = if i > 0 && b[i - 1] == b'-' && (i == 1 || !b[i - 2].is_ascii_alphanumeric()) { i - 1 } else { i };
    let mut j = i;
    let mut dot = false;
    while j < b.len() && (b[j].is_ascii_digit() || (b[j] == b'.' && !dot)) {
        if b[j] == b'.' {
            dot = true;
        }
        j += 1;
    }
    s[start..j].parse().ok()
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Header {
    pub name: String,
    pub site: String,
    pub latitude: String,
    pub longitude: String,
    pub height: String,
    pub rock: String,
    pub age: String,
    pub formation: String,
    pub orient: Orientation,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Specimen {
    pub header: Header,
    pub records: Vec<Record>,
    /// Unit of the demagnetization steps, written in `Step[...]`, e.g. `mT` or `°C` (may be empty).
    pub step_unit: String,
    /// Unit of the intensity, written in `M[...]`, normally `A/m`.
    pub m_unit: String,
    /// Unit of the susceptibility, written in `K[...]`, normally `e-06 SI`.
    pub k_unit: String,
    pub demag: DemagType,
}

impl Specimen {
    pub fn new(name: &str) -> Specimen {
        Specimen {
            header: Header { name: name.to_string(), ..Default::default() },
            m_unit: "A/m".into(),
            k_unit: "e-06 SI".into(),
            ..Default::default()
        }
    }

    /// Direction of record `i` in the coordinate system `c` (falls back to `None` when `c` is not available).
    pub fn dir_in(&self, i: usize, c: Coord) -> Option<V3> {
        if !self.header.orient.available(c) {
            return None;
        }
        if let Some((d, inc)) = self.records[i].stored[c.index()] {
            return Some(from_di(d, inc));
        }
        let m = self.header.orient.matrix(c)?;
        Some(mat_vec(&m, self.records[i].dir))
    }

    /// Forget the directions read from the file, so that they are computed from the orientation (after an edit).
    pub fn clear_stored(&mut self) {
        for r in &mut self.records {
            r.stored = [None; 4];
        }
    }

    /// Vector (intensity times direction) of record `i` in `c`.
    pub fn vec_in(&self, i: usize, c: Coord) -> Option<V3> {
        self.dir_in(i, c).map(|d| scale(d, self.records[i].m))
    }

    pub fn n_demag(&self) -> usize {
        self.records.iter().filter(|r| r.kind.is_demag()).count()
    }

    pub fn n_analyses(&self) -> usize {
        self.records.len() - self.n_demag()
    }

    /// Indices of the demagnetization records (NRM and steps), in file order.
    pub fn demag_indices(&self) -> Vec<usize> {
        (0..self.records.len()).filter(|&i| self.records[i].kind.is_demag()).collect()
    }

    /// The highest coordinate system available.
    pub fn best_coord(&self) -> Coord {
        let o = &self.header.orient;
        *Coord::ALL.iter().rev().find(|&&c| o.available(c)).unwrap_or(&Coord::Spec)
    }

    /// Sort the demagnetization records: NRM first, then by step value (stable, so repeated measurements keep their
    /// order and steps without a number keep theirs); analysis records stay at the end in their order.
    pub fn sort_steps(&mut self) {
        let mut demag: Vec<Record> = self.records.iter().filter(|r| r.kind.is_demag()).cloned().collect();
        let rest: Vec<Record> = self.records.iter().filter(|r| !r.kind.is_demag()).cloned().collect();
        demag.sort_by(|a, b| {
            let ka = (a.kind != Kind::Nrm, a.value().unwrap_or(f64::INFINITY));
            let kb = (b.kind != Kind::Nrm, b.value().unwrap_or(f64::INFINITY));
            ka.partial_cmp(&kb).unwrap_or(std::cmp::Ordering::Equal)
        });
        demag.extend(rest);
        self.records = demag;
    }
}

/// Name of the specimen file made from a specimen name: characters not allowed in file names become `-`.
pub fn file_stem_for(name: &str) -> String {
    let s: String = name.trim().chars().map(|c| if "/\\.:*?\"<>| ".contains(c) { '-' } else { c }).collect();
    if s.is_empty() {
        "specimen".into()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers() {
        assert_eq!(parse_number("AD15"), Some(15.0));
        assert_eq!(parse_number("T500"), Some(500.0));
        assert_eq!(parse_number("2.5mT"), Some(2.5));
        assert_eq!(parse_number("NRM"), None);
        assert_eq!(parse_number("U10"), Some(10.0));
        assert_eq!(file_stem_for("JR109/1A"), "JR109-1A");
    }
}
