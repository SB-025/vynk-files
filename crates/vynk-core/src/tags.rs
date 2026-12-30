//! Colour tags on files and folders. They are kept in one small file of our own; the files themselves are not touched.
//! A tag goes along when VynK Files moves or renames its file, also when that is undone.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::RwLock;

use crate::entry::Entry;
use crate::library::millis;
use crate::paths::verbatim;

pub const COLOURS: [&str; 6] = ["red", "orange", "yellow", "green", "blue", "purple"];

#[derive(Default)]
pub struct Tags {
    file: PathBuf,
    /// By the path in small letters: the path as it is, and the colour.
    all: BTreeMap<String, (PathBuf, usize)>,
}

/// The program's own; empty until [`start`].
static TAGS: RwLock<Option<Tags>> = RwLock::new(None);

fn key(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").to_lowercase()
}

impl Tags {
    pub fn read(file: PathBuf) -> Self {
        let list: Vec<(PathBuf, String)> = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let all = list.into_iter().filter_map(|(p, c)| Some((key(&p), (p, COLOURS.iter().position(|x| *x == c)?)))).collect();
        Self { file, all }
    }

    fn save(&self) -> std::io::Result<()> {
        let list: Vec<(&PathBuf, &str)> = self.all.values().map(|(p, c)| (p, COLOURS[*c])).collect();
        let new = self.file.with_extension("new");
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&new, serde_json::to_vec(&list)?)?;
        std::fs::rename(new, &self.file) // in one go: never half a file
    }

    pub fn of(&self, path: &Path) -> Option<&'static str> {
        if self.all.is_empty() { None } else { self.all.get(&key(path)).map(|(_, c)| COLOURS[*c]) }
    }

    pub fn set(&mut self, paths: &[PathBuf], colour: Option<&str>) -> std::io::Result<()> {
        let colour = colour.and_then(|c| COLOURS.iter().position(|x| *x == c));
        for p in paths {
            match colour {
                Some(c) => drop(self.all.insert(key(p), (p.clone(), c))),
                None => drop(self.all.remove(&key(p))),
            }
        }
        self.save()
    }

    /// Something was moved: its tag goes with it, and those of everything in it.
    pub fn moved(&mut self, pairs: &[(PathBuf, PathBuf)]) {
        if self.all.is_empty() {
            return;
        }
        let mut taken = Vec::new();
        for (from, to) in pairs {
            let hit: Vec<String> = self.all.iter().filter(|(_, (p, _))| starts_with(p, from)).map(|(k, _)| k.clone()).collect();
            for k in hit {
                let Some((p, c)) = self.all.remove(&k) else { continue };
                let rest: PathBuf = p.components().skip(from.components().count()).collect();
                taken.push((if rest.as_os_str().is_empty() { to.clone() } else { to.join(rest) }, c));
            }
        }
        // all are taken away before any is put back: names may go round in a chain
        if !taken.is_empty() {
            self.all.extend(taken.into_iter().map(|(p, c)| (key(&p), (p, c))));
            let _ = self.save();
        }
    }

    /// Everything with a colour that is still there, as search results.
    pub fn with(&self, colour: &str) -> Vec<Entry> {
        self.all.values().filter(|(_, c)| COLOURS[*c] == colour).filter_map(|(p, _)| found(p)).collect()
    }
}

/// Without regard to upper and lower case, as Windows sees it.
fn starts_with(p: &Path, dir: &Path) -> bool {
    Path::new(&key(p)).starts_with(key(dir))
}

fn found(p: &Path) -> Option<Entry> {
    let m = std::fs::symlink_metadata(verbatim(p)).ok()?;
    let attrs = std::os::windows::fs::MetadataExt::file_attributes(&m);
    Some(Entry { id: 0, name: p.file_name()?.to_string_lossy().into_owned(), raw: None, size: m.len(), modified: millis(&m), attrs, folder: Some(Arc::new(p.parent()?.into())), rank: 0, note: None })
}

pub fn start(file: PathBuf) {
    *TAGS.write() = Some(Tags::read(file));
}
pub fn of(path: &Path) -> Option<&'static str> {
    TAGS.read().as_ref()?.of(path)
}
pub fn set(paths: &[PathBuf], colour: Option<&str>) -> Result<(), String> {
    let mut t = TAGS.write();
    t.as_mut().ok_or("Tags can't be kept on this PC.")?.set(paths, colour).map_err(|e| format!("The tags couldn't be saved: {e}"))
}
pub fn moved(pairs: &[(PathBuf, PathBuf)]) {
    if let Some(t) = TAGS.write().as_mut() {
        t.moved(pairs);
    }
}
pub fn with(colour: &str) -> Vec<Entry> {
    TAGS.read().as_ref().map_or_else(Vec::new, |t| t.with(colour))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stay_with_their_files() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s);
        std::fs::create_dir(p("New")).unwrap();
        std::fs::write(p("New/a.txt"), "a").unwrap();
        let mut t = Tags::read(p("tags.json"));
        t.set(&[p("old/a.txt"), p("old"), p("older")], Some("red")).unwrap();
        t.set(&[p("OLDER")], Some("blue")).unwrap();
        t.moved(&[(p("Old"), p("New"))]);
        let t = Tags::read(p("tags.json"));
        assert_eq!((t.of(&p("new/A.txt")), t.of(&p("new")), t.of(&p("old")), t.of(&p("older"))), (Some("red"), Some("red"), None, Some("blue")));
        let mut names: Vec<String> = t.with("red").into_iter().map(|e| e.name).collect();
        names.sort();
        assert_eq!(names, ["New", "a.txt"]);
        assert!(t.with("blue").is_empty(), "gone from the disk");
        // two that change places by way of a third name
        let mut t = Tags::default();
        t.file = p("two.json");
        t.set(&[p("1")], Some("red")).unwrap();
        t.set(&[p("2")], Some("green")).unwrap();
        t.moved(&[(p("1"), p("2")), (p("2"), p("3"))]);
        assert_eq!((t.of(&p("1")), t.of(&p("2")), t.of(&p("3"))), (None, Some("red"), Some("green")));
    }
}
