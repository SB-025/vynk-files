//! Renaming many items at once. Every new name is worked out and checked before the first one changes.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::ops::{OpError, Ui};
use crate::paths::{bad_name, verbatim};
use crate::undo::{Report, put_back};

/// What to change. The ending of a file (`.jpg`) always stays.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Rule {
    /// A new name for all, followed by a number.
    pub base: Option<String>,
    pub start: u32,
    pub find: String,
    pub replace: String,
    pub before: String,
    pub after: String,
    /// "lower", "upper" or nothing.
    pub case: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Plan {
    pub old: String,
    pub new: String,
    pub problem: Option<String>,
}

/// Replaces `find` whatever its letters' size. Positions are of the original, as small letters can be longer.
fn swap(text: &str, find: &str, with: &str) -> String {
    let find: Vec<char> = find.chars().flat_map(char::to_lowercase).collect();
    if find.is_empty() {
        return text.into();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut out, mut i) = (String::new(), 0);
    while i < chars.len() {
        let (mut seen, mut j) = (0, i);
        while seen < find.len() && j < chars.len() {
            let low: Vec<char> = chars[j].to_lowercase().collect();
            if !find[seen..].starts_with(&low) {
                break;
            }
            (seen, j) = (seen + low.len(), j + 1);
        }
        if seen == find.len() {
            out.push_str(with);
            i = j;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// The new names of `items` (path, whether a folder), in the order given.
pub fn plan(items: &[(PathBuf, bool)], rule: &Rule) -> Vec<Plan> {
    let digits = (rule.start as usize + items.len()).saturating_sub(1).to_string().len();
    let mut out: Vec<Plan> = items
        .iter()
        .enumerate()
        .map(|(i, (path, dir))| {
            let old = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let (stem, ending) = match old.rfind('.').filter(|&at| at > 0 && !dir) {
                Some(at) => old.split_at(at),
                None => (old.as_str(), ""),
            };
            let mut stem = match &rule.base {
                Some(b) => format!("{} {:0digits$}", b.trim(), rule.start as usize + i).trim_start().to_string(),
                None => swap(stem, &rule.find, &rule.replace),
            };
            match rule.case.as_str() {
                "lower" => stem = stem.to_lowercase(),
                "upper" => stem = stem.to_uppercase(),
                _ => {}
            }
            let stem = format!("{}{stem}{}", rule.before, rule.after);
            let new = if stem.trim().is_empty() { String::new() } else { format!("{stem}{ending}") };
            let problem = if new == old { None } else { bad_name(&new).map(String::from) };
            Plan { old, new, problem }
        })
        .collect();
    let target = |i: usize, name: &str| items[i].0.with_file_name(name).to_string_lossy().to_lowercase();
    let mut wanted: HashMap<String, usize> = HashMap::new();
    for (i, p) in out.iter().enumerate() {
        *wanted.entry(target(i, &p.new)).or_default() += 1;
    }
    // a name that is taken now is fine if its owner gets another
    let leaving: HashSet<String> = out.iter().enumerate().filter(|(_, p)| p.new.to_lowercase() != p.old.to_lowercase()).map(|(i, p)| target(i, &p.old)).collect();
    for i in 0..out.len() {
        if out[i].problem.is_some() || out[i].new == out[i].old {
            continue;
        }
        let t = target(i, &out[i].new);
        if wanted[&t] > 1 {
            out[i].problem = Some("Two items would get this name.".into());
        } else if out[i].new.to_lowercase() != out[i].old.to_lowercase() && !leaving.contains(&t) && std::fs::symlink_metadata(verbatim(&items[i].0.with_file_name(&out[i].new))).is_ok() {
            out[i].problem = Some("There is already something with this name.".into());
        }
    }
    out
}

/// Renames them all, or nothing when a name has a problem.
pub fn rename(items: &[(PathBuf, bool)], rule: &Rule, ui: Ui) -> (Report, Result<(), OpError>) {
    let mut report = Report::default();
    let plans = plan(items, rule);
    if let Some(p) = plans.iter().find(|p| p.problem.is_some()) {
        return (report, Err(OpError::Refused(format!("\"{}\": {}", p.old, p.problem.as_deref().unwrap_or_default()))));
    }
    let mut left: Vec<(PathBuf, PathBuf)> = items.iter().zip(&plans).filter(|(_, p)| p.old != p.new).map(|((path, _), p)| (path.clone(), path.with_file_name(&p.new))).collect();
    // what is inside a folder that is renamed too goes first, while its path still holds
    left.sort_by_key(|(from, _)| std::cmp::Reverse(from.components().count()));
    let key = |p: &PathBuf| p.to_string_lossy().to_lowercase();
    while !left.is_empty() {
        // only into names that are free by now: "2" makes way before "1" becomes "2"
        let taken: HashSet<String> = left.iter().map(|(from, _)| key(from)).collect();
        let (now, later): (Vec<_>, Vec<_>) = left.into_iter().partition(|(from, to)| key(from) == key(to) || !taken.contains(&key(to)));
        if now.is_empty() {
            return (report, Err(OpError::Refused("Some of these names would be swapped with each other. Rename them in two goes.".into())));
        }
        for (from, to) in now {
            if let Err(e) = put_back(&to, &from, ui) {
                return (report, Err(e));
            }
            report.pairs.push((from, to));
        }
        left = later;
    }
    (report, Ok(()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::undo::{History, Kind};
    use std::fs;

    #[test]
    fn plans_and_renames_and_goes_back() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s);
        for n in ["Trip 1.jpg", "Trip 2.jpg", "other.txt"] {
            fs::write(p(n), n).unwrap();
        }
        let two = [(p("Trip 1.jpg"), false), (p("Trip 2.jpg"), false)];
        // each takes the name of the next
        let next = Rule { base: Some("Trip".into()), start: 2, ..Default::default() };
        assert_eq!(plan(&two, &next).iter().map(|p| p.new.as_str()).collect::<Vec<_>>(), ["Trip 2.jpg", "Trip 3.jpg"]);
        let (r, ok) = rename(&two, &next, Ui::Silent);
        ok.unwrap();
        assert_eq!((fs::read_to_string(p("Trip 2.jpg")).unwrap(), fs::read_to_string(p("Trip 3.jpg")).unwrap()), ("Trip 1.jpg".into(), "Trip 2.jpg".into()));
        let h = History::default();
        h.add(Kind::Rename, r.pairs);
        h.undo(Ui::Silent).unwrap();
        assert_eq!(fs::read_to_string(p("Trip 1.jpg")).unwrap(), "Trip 1.jpg");
        h.redo(Ui::Silent).unwrap();
        assert_eq!(fs::read_to_string(p("Trip 3.jpg")).unwrap(), "Trip 2.jpg");
        h.undo(Ui::Silent).unwrap();

        let swap = Rule { find: "TRIP".into(), replace: "Goa".into(), before: "x ".into(), after: "!".into(), ..Default::default() };
        assert_eq!(plan(&two, &swap)[1].new, "x Goa 2!.jpg");
        assert!(plan(&two, &Rule { find: " 1".into(), ..Default::default() })[0].problem.is_none());
        let same = plan(&[two[0].clone(), (p("Trip 2.jpg"), false)], &Rule { find: "2".into(), replace: "1".into(), ..Default::default() });
        assert!(same[1].problem.is_some(), "a name twice: {same:?}");
        let taken = [(p("Trip 1.jpg"), false)];
        let r = Rule { find: "1".into(), replace: "2".into(), ..Default::default() };
        assert!(plan(&taken, &r)[0].problem.is_some() && rename(&taken, &r, Ui::Silent).1.is_err());
        assert_eq!(fs::read_to_string(p("Trip 2.jpg")).unwrap(), "Trip 2.jpg");
        assert!(plan(&two, &Rule { replace: "?".into(), find: "t".into(), ..Default::default() })[0].problem.is_some());
    }
}
