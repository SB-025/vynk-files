use std::cmp::Ordering;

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

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewSpec {
    pub sort: SortKey,
    pub desc: bool,
    pub filter: String,
    pub show_hidden: bool,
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
    v.par_sort_unstable_by(|&i, &j| {
        let (a, b) = (&entries[i as usize], &entries[j as usize]);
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
