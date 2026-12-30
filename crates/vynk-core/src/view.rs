use std::cmp::Ordering;

use chrono::{DateTime, Datelike, Local};
use rayon::prelude::*;
use serde::Deserialize;

use crate::entry::Entry;

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortKey {
    #[default]
    Name,
    Modified,
    Type,
    Size,
    /// Best match first, for search results.
    Match,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GroupBy {
    #[default]
    None,
    Name,
    Modified,
    Type,
    Size,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewSpec {
    pub sort: SortKey,
    pub desc: bool,
    pub filter: String,
    pub show_hidden: bool,
    #[serde(default)]
    pub group: GroupBy,
}

/// The group an entry belongs to: its place among the groups, and its name. Names of the first kind are words that the
/// interface shows in the user's language; an ending or a letter is shown as it is.
pub fn group_of(e: &Entry, by: GroupBy, now: DateTime<Local>) -> (u32, String) {
    let word = |n: u32, w: &str| (n, w.to_string());
    match by {
        GroupBy::None => word(0, ""),
        GroupBy::Name => match e.name.chars().next() {
            Some(c) if c.is_ascii_digit() => word(1, "0–9"),
            Some(c) if c.is_alphabetic() => (2, c.to_uppercase().to_string()),
            _ => word(0, "#"),
        },
        GroupBy::Type if e.is_dir() => word(0, "folders"),
        GroupBy::Type if e.ext().is_empty() => word(2, "other"),
        GroupBy::Type => (1, e.ext().to_uppercase()),
        GroupBy::Size if e.is_dir() => word(0, "folders"),
        GroupBy::Size => match e.size {
            0 => word(1, "empty"),
            1..=0xF_FFFF => word(2, "small"),
            0x10_0000..=0x7FF_FFFF => word(3, "medium"),
            0x800_0000..=0x3FFF_FFFF => word(4, "large"),
            _ => word(5, "huge"),
        },
        GroupBy::Modified => {
            let Some(at) = DateTime::from_timestamp_millis(e.modified).map(|t| t.with_timezone(&Local).date_naive()) else { return word(8, "long ago") };
            let today = now.date_naive();
            let monday = today - chrono::Days::new(u64::from(today.weekday().num_days_from_monday()));
            let month = today.with_day(1).unwrap_or(today);
            if at > today {
                word(0, "later")
            } else if at == today {
                word(1, "today")
            } else if Some(at) == today.pred_opt() {
                word(2, "yesterday")
            } else if at >= monday {
                word(3, "this week")
            } else if at >= monday - chrono::Days::new(7) {
                word(4, "last week")
            } else if at >= month {
                word(5, "this month")
            } else if at >= month - chrono::Months::new(1) {
                word(6, "last month")
            } else if at.year() == today.year() {
                word(7, "this year")
            } else {
                word(8, "long ago")
            }
        }
    }
}

/// "file2" before "file10", ignoring case. A total order: equal only for identical names.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    natural(a, b).then_with(|| a.cmp(b))
}

fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a, b);
    loop {
        let (Some(x), Some(y)) = (a.chars().next(), b.chars().next()) else {
            return a.len().min(1).cmp(&b.len().min(1));
        };
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let cut = |s: &str| s.bytes().position(|c| !c.is_ascii_digit()).unwrap_or(s.len());
            let (da, ra) = a.split_at(cut(a));
            let (db, rb) = b.split_at(cut(b));
            let (na, nb) = (da.trim_start_matches('0'), db.trim_start_matches('0'));
            let c = na.len().cmp(&nb.len()).then_with(|| na.cmp(nb));
            if c != Ordering::Equal {
                return c;
            }
            (a, b) = (ra, rb);
        } else {
            if x != y {
                let c = x.to_lowercase().cmp(y.to_lowercase());
                if c != Ordering::Equal {
                    return c;
                }
            }
            (a, b) = (&a[x.len_utf8()..], &b[y.len_utf8()..]);
        }
    }
}

/// The positions in `entries` to show, in order. Folders always come first.
pub fn compute(entries: &[Entry], spec: &ViewSpec) -> Vec<u32> {
    let needle = spec.filter.trim().to_lowercase();
    let mut v: Vec<u32> = (0..entries.len() as u32)
        .into_par_iter()
        .filter(|&i| {
            let e = &entries[i as usize];
            (spec.show_hidden || !e.hidden()) && (needle.is_empty() || e.name.to_lowercase().contains(&needle))
        })
        .collect();
    let now = Local::now();
    let groups: Vec<(u32, String)> = if spec.group == GroupBy::None { Vec::new() } else { entries.par_iter().map(|e| group_of(e, spec.group, now)).collect() };
    v.par_sort_unstable_by(|&i, &j| {
        let (a, b) = (&entries[i as usize], &entries[j as usize]);
        if let (Some(x), Some(y)) = (groups.get(i as usize), groups.get(j as usize)) {
            let c = x.0.cmp(&y.0).then_with(|| natural_cmp(&x.1, &y.1));
            if c != Ordering::Equal {
                return c;
            }
        }
        let by_name = || natural_cmp(&a.name, &b.name).then(i.cmp(&j));
        let rank = if spec.sort == SortKey::Match { a.rank.cmp(&b.rank) } else { Ordering::Equal };
        rank.then(b.is_dir().cmp(&a.is_dir())).then_with(|| {
            let key = match spec.sort {
                SortKey::Name | SortKey::Match => Ordering::Equal,
                SortKey::Modified => a.modified.cmp(&b.modified),
                SortKey::Size if a.is_dir() => return by_name(),
                SortKey::Size => a.size.cmp(&b.size),
                SortKey::Type if a.is_dir() => return by_name(),
                SortKey::Type => natural_cmp(&a.ext().to_lowercase(), &b.ext().to_lowercase()),
            };
            let flip = |o: Ordering| if spec.desc { o.reverse() } else { o };
            if spec.sort == SortKey::Name { flip(by_name()) } else { flip(key).then_with(by_name) }
        })
    });
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn e(name: &str, size: u64, attrs: u32) -> Entry {
        Entry { id: 0, name: name.into(), raw: None, size, modified: 0, attrs, folder: None, rank: 0, note: None }
    }
    fn names(es: &[Entry], spec: ViewSpec) -> Vec<&str> {
        compute(es, &spec).iter().map(|&i| es[i as usize].name.as_str()).collect()
    }

    #[test]
    fn order_and_filter() {
        let es = [e("file10.txt", 1, 0), e("File2.txt", 9, 0), e("zoo", 0, 0x10), e("secret", 5, 2), e("Art", 0, 0x10)];
        assert_eq!(names(&es, ViewSpec::default()), ["Art", "zoo", "File2.txt", "file10.txt"]);
        assert_eq!(names(&es, ViewSpec { desc: true, ..Default::default() }), ["zoo", "Art", "file10.txt", "File2.txt"]);
        assert_eq!(names(&es, ViewSpec { sort: SortKey::Size, ..Default::default() }), ["Art", "zoo", "file10.txt", "File2.txt"]);
        assert_eq!(names(&es, ViewSpec { filter: "FILE".into(), ..Default::default() }), ["File2.txt", "file10.txt"]);
        assert!(names(&es, ViewSpec { show_hidden: true, ..Default::default() }).contains(&"secret"));
    }

    #[test]
    fn groups() {
        let now = Local::now();
        let day = 86_400_000;
        let mut es = [e("b.txt", 5, 0), e("a.PDF", 0, 0), e("zoo", 0, 0x10), e("c.pdf", 300 << 20, 0), e("none", 9, 0)];
        for (n, x) in es.iter_mut().enumerate() {
            x.modified = now.timestamp_millis() - n as i64 * 400 * day;
        }
        let by = |group| ViewSpec { group, ..Default::default() };
        assert_eq!(names(&es, by(GroupBy::Type)), ["zoo", "a.PDF", "c.pdf", "b.txt", "none"]);
        assert_eq!(names(&es, by(GroupBy::Size)), ["zoo", "a.PDF", "b.txt", "none", "c.pdf"]);
        assert_eq!(names(&es, by(GroupBy::Name)), ["a.PDF", "b.txt", "c.pdf", "none", "zoo"]);
        assert_eq!(names(&es, by(GroupBy::Modified))[0], "b.txt");
        let word = |days: i64| group_of(&Entry { modified: now.timestamp_millis() - days * day, ..e("x", 0, 0) }, GroupBy::Modified, now).1;
        assert_eq!((word(0).as_str(), word(1).as_str(), word(800).as_str()), ("today", "yesterday", "long ago"));
    }

    proptest! {
        // An inconsistent order can make Rust's sort panic, so any three names have to agree.
        #[test]
        fn is_a_total_order(a in "[aAbB019İıß .]{0,6}", b in "[aAbB019İıß .]{0,6}", c in "[aAbB019İıß .]{0,6}") {
            prop_assert_eq!(natural_cmp(&a, &b), natural_cmp(&b, &a).reverse());
            prop_assert_eq!(natural_cmp(&a, &b) == Ordering::Equal, a == b);
            let mut v = [&a, &b, &c];
            v.sort_by(|x, y| natural_cmp(x, y));
            prop_assert!(natural_cmp(v[0], v[2]) != Ordering::Greater);
        }
    }
}
