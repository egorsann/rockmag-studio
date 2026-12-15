//! The collection selection model, pure part: which cubes of the selected file are listed, in which order they are
//! hidden or shown, and how stepping moves through them (the AMS Studio sub-specimen behaviour).

/// Indexes of `names` sorted case-insensitively, reversed for `rev`.
pub fn order(names: &[String], rev: bool) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..names.len()).collect();
    idx.sort_by(|&a, &b| names[a].to_lowercase().cmp(&names[b].to_lowercase()));
    if rev {
        idx.reverse();
    }
    idx
}

/// Whether `name` passes the filter box: a case-insensitive substring test; an empty filter shows everything.
pub fn matches(name: &str, filter: &str) -> bool {
    filter.is_empty() || name.to_lowercase().contains(&filter.to_lowercase())
}

/// The index `d` steps away from `cur`, clamped to the list; an empty list stays at 0.
pub fn step(cur: usize, n: usize, d: i32) -> usize {
    if n == 0 {
        return 0;
    }
    (cur as i64 + d as i64).clamp(0, n as i64 - 1) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn order_is_case_insensitive_and_reversible() {
        let names = s(&["b", "A", "c"]);
        assert_eq!(order(&names, false), vec![1, 0, 2]);
        assert_eq!(order(&names, true), vec![2, 0, 1]);
    }

    #[test]
    fn matches_is_a_substring_test_with_an_open_filter() {
        assert!(matches("DEMO01A", ""));
        assert!(matches("DEMO01A", "emo"));
        assert!(!matches("DEMO01A", "xyz"));
    }

    #[test]
    fn step_clamps_at_both_ends_and_survives_an_empty_list() {
        assert_eq!(step(0, 3, -1), 0);
        assert_eq!(step(2, 3, 9), 2);
        assert_eq!(step(1, 3, 1), 2);
        assert_eq!(step(4, 0, 1), 0);
    }
}
