//! Up to 0.3 the window was a browser's, and what the user chose lay in its storage. The first start takes it over.
use std::path::{Path, PathBuf};

use rusty_leveldb::{DB, LdbIterator, Options};
use serde_json::Value;

use crate::store::Store;

pub fn read() -> Option<Store> {
    let old = crate::engine::data_dir().parent()?.join(r"EBWebView\Default\Local Storage\leveldb");
    if !old.is_dir() {
        return None;
    }
    // from a copy: opening it changes it
    let copy = std::env::temp_dir().join(format!("vynk-moved-{}", std::process::id()));
    let found = take(&old, &copy);
    let _ = std::fs::remove_dir_all(&copy);
    found
}

fn take(old: &Path, copy: &PathBuf) -> Option<Store> {
    std::fs::create_dir_all(copy).ok()?;
    for f in std::fs::read_dir(old).ok()?.flatten().filter(|f| f.file_name() != "LOCK") {
        std::fs::copy(f.path(), copy.join(f.file_name())).ok()?;
    }
    let mut db = DB::open(copy, Options { create_if_missing: false, ..Options::default() }).ok()?;
    let mut all = db.new_iter().ok()?;
    let mut s = Store::default();
    let mut any = false;
    while let Some((k, v)) = all.next() {
        // "_", the page, 0, 1, the name; the value begins with how it is written
        let Some(name) = k.starts_with(b"_http").then(|| k.split(|b| *b == 0).nth(1)).flatten().and_then(|n| n.strip_prefix(&[1])) else { continue };
        let text = match v.split_first() {
            Some((1, rest)) => rest.iter().map(|b| *b as char).collect(),
            Some((0, rest)) => String::from_utf16_lossy(&rest.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>()),
            _ => continue,
        };
        any |= put(&mut s, &String::from_utf8_lossy(name), &text);
    }
    any.then_some(s)
}

fn put(s: &mut Store, name: &str, text: &str) -> bool {
    let json: Value = serde_json::from_str(text).unwrap_or_default();
    match name {
        "language" => s.language = text.into(),
        "look" if text != "dark" => s.theme = text.into(),
        "look" => {}
        "motion" => s.still = text == "off",
        "recent" => s.recent = text != "off",
        "details" => s.details = text == "1",
        "layout" => s.layout = text.into(),
        "keep-tabs" => s.keep_tabs = text != "no",
        "favourites" => s.favourites = serde_json::from_value(json).unwrap_or_default(),
        "smart" => s.smart = serde_json::from_value(json).ok(),
        "keys" => s.keys = serde_json::from_value(json).unwrap_or_default(),
        "tabs" => {
            s.active = json["active"].as_u64().unwrap_or(0) as usize;
            s.tabs = serde_json::from_value(json["tabs"].clone()).unwrap_or_default();
        }
        "view" => {
            let word = |k: &str, or: &str| json[k].as_str().unwrap_or(or).to_string();
            (s.sort, s.group) = (word("sort", "name"), word("group", "none"));
            (s.desc, s.hidden) = (json["desc"] == true, json["showHidden"] == true);
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_over_what_was_chosen() {
        let dir = std::env::temp_dir().join(format!("vynk-moved-test-{}", std::process::id()));
        let (old, copy) = (dir.join("old"), dir.join("copy"));
        std::fs::create_dir_all(&old).unwrap();
        let mut db = DB::open(&old, Options::default()).unwrap();
        let mut set = |k: &str, v: Vec<u8>| db.put(&[b"_http://tauri.localhost\0\x01".as_slice(), k.as_bytes()].concat(), &v).unwrap();
        let latin = |t: &str| [&[1], t.as_bytes()].concat();
        let wide = |t: &str| std::iter::once(0).chain(t.encode_utf16().flat_map(u16::to_le_bytes)).collect::<Vec<u8>>();
        set("look", latin("light"));
        set("favourites", wide(r#"["C:\\Fotos\\Ćwiczenia"]"#));
        set("tabs", latin(r#"{"tabs":[{"paths":["C:\\a"]},{"paths":["C:\\b","C:\\c"],"pinned":true}],"active":1}"#));
        set("keys", latin(r#"{"rename":["Ctrl+D"]}"#));
        set("view", latin(r#"{"sort":"size","desc":true,"showHidden":false,"group":"type"}"#));
        db.close().unwrap();
        drop(db);
        let s = take(&old, &copy).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!((s.theme.as_str(), s.favourites, s.active, s.tabs[1].pinned, s.tabs[1].paths.len()), ("light", vec![r"C:\Fotos\Ćwiczenia".to_string()], 1, true, 2));
        assert_eq!((s.sort.as_str(), s.desc, s.group.as_str(), s.keys["rename"][0].as_str(), s.recent), ("size", true, "type", "Ctrl+D", true));
    }
}
