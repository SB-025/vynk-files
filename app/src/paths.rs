//! Where a pane can be: a folder, Home (""), or search results ("search:words\nfolder").
use crate::words::{t, tf};

pub const BIN: &str = r"\\vynk.bin\Recycle Bin";

pub fn is_archive(name: &str) -> bool {
    let n = name.to_lowercase();
    [".zip", ".7z", ".rar", ".tar", ".tgz", ".tzst", ".tar.gz", ".tar.zst"].iter().any(|e| n.len() > e.len() && n.ends_with(e))
}
pub fn is_far(path: &str) -> bool {
    let p = path.to_lowercase();
    [r"\\vynk.remote\", r"\\vynk.phone\", r"\\vynk.bin\"].iter().any(|r| p.starts_with(r))
}
/// Not a plain folder on the disk.
pub fn is_place(path: &str) -> bool {
    is_far(path) || path.split('\\').any(is_archive)
}
pub fn ext(name: &str) -> String {
    match name.rfind('.') {
        Some(i) if i > 0 => name[i + 1..].to_lowercase(),
        _ => String::new(),
    }
}
pub fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('\\') { format!("{dir}{name}") } else { format!("{dir}\\{name}") }
}

/// Folders from the top down: name and full path.
pub fn crumbs(path: &str) -> Vec<(String, String)> {
    let share = path.starts_with(r"\\");
    let parts: Vec<&str> = path.split('\\').filter(|p| !p.is_empty()).collect();
    let Some(first) = parts.first() else { return Vec::new() };
    let top = if share { format!(r"\\{}", parts[..parts.len().min(2)].join("\\")) } else { format!("{first}\\") };
    let name = if top == BIN { t("Recycle Bin") } else if is_far(path) { parts.get(1).unwrap_or(first).to_string() } else if share { top.clone() } else { first.to_string() };
    let mut out = vec![(name, top)];
    for p in parts.iter().skip(if share { 2 } else { 1 }) {
        let at = join(&out[out.len() - 1].1, p);
        out.push((p.to_string(), at));
    }
    out
}

pub fn search_path(base: &str, text: &str) -> String {
    format!("search:{text}\n{base}")
}
/// What is looked for, and where; "" is the whole PC.
pub fn parse_search(path: &str) -> Option<(&str, &str)> {
    path.strip_prefix("search:").map(|r| r.split_once('\n').unwrap_or((r, "")))
}
/// The folder above, or "" at the top. Above search results is the folder that was searched.
pub fn parent(path: &str) -> String {
    if let Some((_, base)) = parse_search(path) {
        return base.into();
    }
    let c = crumbs(path);
    if c.len() > 1 { c[c.len() - 2].1.clone() } else { String::new() }
}
pub fn colour_name(c: &str) -> String {
    t(&format!("{}{}", c[..1].to_uppercase(), &c[1..]))
}
pub fn title(path: &str) -> String {
    match parse_search(path) {
        Some((text, _)) => match text.strip_prefix("tag:").filter(|c| !c.is_empty() && c.is_ascii()) {
            Some(c) => tf("{0} tag", &[&colour_name(c)]),
            None => tf("Search: {0}", &[text]),
        },
        None => crumbs(path).pop().map_or_else(|| t("Home"), |c| c.0),
    }
}

pub fn group_name(word: &str) -> String {
    let text = match word {
        "folders" => "Folders", "empty" => "Empty", "small" => "Small (under 1 MB)", "medium" => "Medium (1 to 128 MB)", "large" => "Large (128 MB to 1 GB)", "huge" => "Huge (over 1 GB)", "other" => "Other files",
        "later" => "In the future", "today" => "Today", "yesterday" => "Yesterday", "this week" => "Earlier this week", "last week" => "Last week", "this month" => "Earlier this month", "last month" => "Last month",
        "this year" => "Earlier this year", "long ago" => "Long ago",
        w => return w.into(),
    };
    t(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_its_way() {
        assert_eq!(parent(r"C:\a\b"), r"C:\a");
        assert_eq!(parent(r"C:\a"), r"C:\");
        assert_eq!(parent(r"C:\"), "");
        assert_eq!(parent(r"\\server\share\x"), r"\\server\share");
        assert_eq!(parent(&search_path(r"C:\a", "bill")), r"C:\a");
        assert_eq!(title(r"\\vynk.phone\My phone\DCIM"), "DCIM");
        assert_eq!(title(r"\\vynk.phone\My phone"), "My phone");
        assert!(is_place(r"C:\a\x.zip\y") && !is_place(r"C:\a") && !is_archive(".zip") && is_archive("a.tar.gz"));
        assert_eq!(ext(".gitignore"), "");
    }
}
