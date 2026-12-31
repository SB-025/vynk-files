//! The keyboard shortcuts: what there is, which keys it has at first, and which the user chose.
use std::collections::BTreeMap;

use gpui_kit::Keystroke;

use crate::words::t;

pub type Chosen = BTreeMap<String, Vec<String>>;

pub const ALL: &[(&str, &str, &[&str])] = &[
    ("newTab", "New tab", &["Ctrl+T"]),
    ("closeTab", "Close the tab", &["Ctrl+W"]),
    ("reopenTab", "Reopen the closed tab", &["Ctrl+Shift+T"]),
    ("nextTab", "Next tab", &["Ctrl+Tab"]),
    ("lastTab", "Tab before", &["Ctrl+Shift+Tab"]),
    ("panes", "Two panes side by side", &["Ctrl+\\"]),
    ("otherPane", "Go to the other pane", &["F6"]),
    ("compare", "Compare the two panes", &["Shift+F2"]),
    ("undo", "Undo", &["Ctrl+Z"]),
    ("redo", "Redo", &["Ctrl+Y", "Ctrl+Shift+Z"]),
    ("settings", "Settings", &["Ctrl+,"]),
    ("back", "Back", &["Alt+Left"]),
    ("forward", "Forward", &["Alt+Right"]),
    ("up", "Folder above", &["Alt+Up", "Backspace"]),
    ("home", "Home", &["Alt+Home"]),
    ("address", "Type a folder or path", &["Ctrl+L"]),
    ("search", "Search", &["Ctrl+F"]),
    ("refresh", "Refresh", &["F5"]),
    ("open", "Open", &["Enter"]),
    ("preview", "Preview", &["Space"]),
    ("details", "Show or hide details", &["Alt+P"]),
    ("newFolder", "New folder", &["Ctrl+Shift+N"]),
    ("rename", "Rename", &["F2"]),
    ("copy", "Copy", &["Ctrl+C"]),
    ("cut", "Cut", &["Ctrl+X"]),
    ("paste", "Paste", &["Ctrl+V"]),
    ("duplicate", "Make a copy here", &["Ctrl+D"]),
    ("recycle", "Move to Recycle Bin", &["Delete"]),
    ("selectAll", "Select everything", &["Ctrl+A"]),
    ("list", "Show as a list", &["Ctrl+1"]),
    ("tiles", "Show as pictures", &["Ctrl+2"]),
    ("columns", "Show in columns", &["Ctrl+3"]),
    ("hidden", "Show or hide hidden items", &["Ctrl+H"]),
];

pub fn name_of(c: &str) -> String {
    ALL.iter().find(|a| a.0 == c).map(|a| t(a.1)).unwrap_or_default()
}
pub fn keys_of(chosen: &Chosen, c: &str) -> Vec<String> {
    match chosen.get(c) {
        Some(k) => k.clone(),
        None => ALL.iter().find(|a| a.0 == c).map(|a| a.2.iter().map(|k| k.to_string()).collect()).unwrap_or_default(),
    }
}
/// The first key of a command, to show beside its name.
pub fn key_of(chosen: &Chosen, c: &str) -> String {
    keys_of(chosen, c).into_iter().next().unwrap_or_default()
}
/// The keys that are down, such as "Ctrl+Shift+N"; empty while only Ctrl, Alt or Shift is.
pub fn pressed(k: &Keystroke) -> String {
    if k.modifiers.platform || k.key.is_empty() || ["control", "shift", "alt", "platform", "function"].contains(&k.key.as_str()) {
        return String::new();
    }
    let key = match k.key.as_str() {
        "pageup" => "PageUp".into(),
        "pagedown" => "PageDown".into(),
        k => k[..k.chars().next().map_or(0, char::len_utf8)].to_uppercase() + &k[k.chars().next().map_or(0, char::len_utf8)..],
    };
    let m = &k.modifiers;
    format!("{}{}{}{key}", if m.control { "Ctrl+" } else { "" }, if m.alt { "Alt+" } else { "" }, if m.shift { "Shift+" } else { "" })
}
pub fn command_of(chosen: &Chosen, keys: &str) -> Option<&'static str> {
    if keys.is_empty() { None } else { ALL.iter().map(|a| a.0).find(|c| keys_of(chosen, c).iter().any(|k| k == keys)) }
}
/// Why these keys can't be a shortcut.
pub fn unfit(keys: &str) -> Option<String> {
    let plain = keys.strip_prefix("Shift+").unwrap_or(keys);
    if ["Up", "Down", "Left", "Right", "Home", "End", "PageUp", "PageDown", "Tab", "Escape"].contains(&plain) {
        return Some(t("These keys move around in the list."));
    }
    if !keys.starts_with("Ctrl+") && !keys.starts_with("Alt+") && plain.chars().count() == 1 {
        return Some(t("Letters alone find a file by its name. Add Ctrl or Alt."));
    }
    (keys == "Alt+F4").then(|| t("Alt+F4 closes the window."))
}
/// Gives a command other keys. Whoever had them loses them, and is returned.
pub fn choose(chosen: &mut Chosen, c: &str, keys: &str) -> Option<&'static str> {
    let before = command_of(chosen, keys).filter(|b| *b != c);
    if let Some(b) = before {
        let left = keys_of(chosen, b).into_iter().filter(|k| k != keys).collect();
        chosen.insert(b.into(), left);
    }
    chosen.insert(c.into(), vec![keys.into()]);
    before
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_commands() {
        crate::words::start("de"); // as in the other tests: there is one language for all of them
        let of = |s: &'static str| pressed(&Keystroke::parse(s).unwrap());
        assert_eq!([of("ctrl-shift-n"), of("alt-left"), of("f2"), of("pageup"), of("ctrl-\\"), of("space")], ["Ctrl+Shift+N", "Alt+Left", "F2", "PageUp", "Ctrl+\\", "Space"]);
        let mut chosen = Chosen::new();
        assert_eq!(command_of(&chosen, "Ctrl+Shift+Z"), Some("redo"));
        assert_eq!(choose(&mut chosen, "home", "Ctrl+D"), Some("duplicate"));
        assert_eq!((command_of(&chosen, "Ctrl+D"), command_of(&chosen, "Alt+Home")), (Some("home"), None));
        assert!(unfit("A").is_some() && unfit("Shift+Up").is_some() && unfit("Ctrl+J").is_none() && unfit("F9").is_none());
    }
}
