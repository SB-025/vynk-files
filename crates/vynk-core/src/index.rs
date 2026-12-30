//! The names of everything on the PC's own drives, kept in memory and up to date, so that a search needs no disk.
//! Until it is ready, and for places it doesn't cover, searches walk the disk as before.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use parking_lot::{Mutex, RwLock};
use rayon::prelude::*;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadDirectoryChangesW,
};
use windows::core::PCWSTR;

use crate::ask::Ask;
use crate::entry::Entry;
use crate::library::REPARSE;
use crate::listing::{ListError, list_dir};
use crate::paths::wide;

struct Item {
    size: u64,
    modified: i64,
    attrs: u32,
    /// Where its name ends in `names`; it begins where the one before ends.
    end: u32,
}

struct Dir {
    path: Arc<PathBuf>,
    /// It or a folder above it is hidden.
    hidden: bool,
    names: Box<str>,
    items: Box<[Item]>,
    /// The rare names that are not valid Unicode, by position.
    odd: Vec<(u32, OsString)>,
}

impl Dir {
    fn entries(&self) -> impl Iterator<Item = (usize, &str, &Item)> {
        let mut from = 0;
        self.items.iter().enumerate().map(move |(i, item)| {
            let name = &self.names[from..item.end as usize];
            from = item.end as usize;
            (i, name, item)
        })
    }

    fn entry(&self, i: usize, name: &str, item: &Item) -> Entry {
        let raw = self.odd.iter().find(|(at, _)| *at as usize == i).map(|(_, raw)| raw.clone());
        Entry { id: 0, name: name.into(), raw, size: item.size, modified: item.modified, attrs: item.attrs, folder: Some(self.path.clone()), rank: 0, note: None }
    }

    /// The folders in it that are followed.
    fn inside(&self) -> Vec<(PathBuf, bool)> {
        self.entries()
            .filter(|(_, name, i)| followed(name, i.attrs))
            .map(|(i, name, item)| {
                let e = self.entry(i, name, item);
                (e.path(&self.path), self.hidden || e.hidden())
            })
            .collect()
    }
}

const FOLDER: u32 = 0x10;

fn followed(name: &str, attrs: u32) -> bool {
    attrs & FOLDER != 0 && attrs & REPARSE == 0 && !name.eq_ignore_ascii_case("$Recycle.Bin")
}

/// In small letters and with `\` at the end, so that everything inside a folder begins with its key.
fn key(p: &Path) -> String {
    let mut s = p.to_string_lossy().to_lowercase();
    if !s.ends_with('\\') {
        s.push('\\');
    }
    s
}

#[derive(Default)]
struct Changes {
    /// Folders in which something came or went.
    names: BTreeSet<PathBuf>,
    /// Folders in which something was only written to. It happens all the time, so it is looked up when somebody asks.
    written: BTreeSet<PathBuf>,
    /// Windows could not keep up with telling: all has to be read again.
    lost: bool,
}

pub struct Index {
    dirs: RwLock<BTreeMap<String, Dir>>,
    changes: Mutex<Changes>,
    ready: AtomicBool,
    roots: Vec<PathBuf>,
    /// Folders that are not in it.
    left_out: Vec<String>,
}

impl Index {
    /// Starts reading `roots` in the background and follows what changes from then on.
    pub fn start(roots: Vec<PathBuf>, left_out: Vec<PathBuf>) -> Arc<Self> {
        let me = Arc::new(Self { dirs: RwLock::default(), changes: Mutex::default(), ready: AtomicBool::new(false), roots, left_out: left_out.iter().map(|p| key(p)).collect() });
        for root in &me.roots {
            let (me, root) = (Arc::downgrade(&me), root.clone());
            std::thread::spawn(move || {
                follow(&root, &mut |names, written, lost| {
                    let Some(me) = me.upgrade() else { return false };
                    let mut c = me.changes.lock();
                    c.names.extend(names);
                    c.written.extend(written);
                    c.lost |= lost;
                    true
                });
            });
        }
        let weak = Arc::downgrade(&me);
        std::thread::spawn(move || {
            // the window comes first
            std::thread::sleep(Duration::from_millis(500));
            let Some(me) = weak.upgrade() else { return };
            me.build();
            me.ready.store(true, Ordering::Release);
            drop(me);
            let mut built = Instant::now();
            loop {
                std::thread::sleep(Duration::from_secs(2));
                let Some(me) = weak.upgrade() else { return };
                if me.changes.lock().lost && built.elapsed() > Duration::from_secs(120) {
                    me.changes.lock().lost = false;
                    me.build();
                    built = Instant::now();
                }
                me.catch_up(false);
            }
        });
        me
    }

    fn build(&self) {
        let new = self.walk(self.roots.iter().map(|r| (r.clone(), false)).collect());
        *self.dirs.write() = new;
    }

    pub fn ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    /// How many files and folders it knows.
    pub fn len(&self) -> usize {
        self.dirs.read().values().map(|d| d.items.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn read(path: &Path, hidden: bool) -> Result<Dir, ListError> {
        let (mut names, mut items, mut odd) = (String::new(), Vec::new(), Vec::new());
        list_dir(path, 4096, &|| false, &mut |batch| {
            for e in batch {
                names.push_str(&e.name);
                if let Some(raw) = e.raw {
                    odd.push((items.len() as u32, raw));
                }
                items.push(Item { size: e.size, modified: e.modified, attrs: e.attrs, end: names.len() as u32 });
            }
        })?;
        Ok(Dir { path: Arc::new(path.into()), hidden, names: names.into(), items: items.into(), odd })
    }

    /// Reads folders and everything in them.
    fn walk(&self, from: Vec<(PathBuf, bool)>) -> BTreeMap<String, Dir> {
        let all = Mutex::new(BTreeMap::new());
        fn visit<'s>(s: &rayon::Scope<'s>, me: &'s Index, path: PathBuf, hidden: bool, all: &'s Mutex<BTreeMap<String, Dir>>) {
            let key = key(&path);
            if me.left_out.contains(&key) {
                return;
            }
            // a folder that may not be read is passed over
            let Ok(dir) = Index::read(&path, hidden) else { return };
            for (p, h) in dir.inside() {
                s.spawn(move |s| visit(s, me, p, h, all));
            }
            all.lock().insert(key, dir);
        }
        // few threads: this is never in a hurry
        if let Ok(pool) = rayon::ThreadPoolBuilder::new().num_threads(4).build() {
            pool.scope(|s| from.into_iter().for_each(|(p, h)| visit(s, self, p, h, &all)));
        }
        all.into_inner()
    }

    /// Reads the folders again in which something changed. `all`: also where files were only written to.
    fn catch_up(&self, all: bool) {
        let dirty = {
            let mut c = self.changes.lock();
            let mut d = std::mem::take(&mut c.names);
            if all {
                d.append(&mut c.written);
            }
            d
        };
        // in order, so a folder comes before what is in it
        for path in dirty {
            let key = key(&path);
            let Some(hidden) = self.dirs.read().get(&key).map(|d| d.hidden) else { continue };
            let new = match Self::read(&path, hidden) {
                Ok(d) => d,
                Err(ListError::NotFound) => {
                    self.forget(&key);
                    continue;
                }
                Err(_) => continue,
            };
            let old: HashSet<String> = self.dirs.read().get(&key).map(|d| d.inside().iter().map(|(p, _)| self::key(p)).collect()).unwrap_or_default();
            let now = new.inside();
            let kept: HashSet<String> = now.iter().map(|(p, _)| self::key(p)).collect();
            old.difference(&kept).for_each(|k| self.forget(k));
            let fresh: Vec<_> = {
                let dirs = self.dirs.read();
                now.into_iter().filter(|(p, _)| !old.contains(&self::key(p)) || !dirs.contains_key(&self::key(p))).collect()
            };
            let mut more = if fresh.is_empty() { BTreeMap::new() } else { self.walk(fresh) };
            more.insert(key, new);
            self.dirs.write().append(&mut more);
        }
    }

    /// Drops a folder and everything in it.
    fn forget(&self, key: &str) {
        let mut dirs = self.dirs.write();
        let gone: Vec<String> = dirs.range(key.to_string()..).take_while(|(k, _)| k.starts_with(key)).map(|(k, _)| k.clone()).collect();
        for k in gone {
            dirs.remove(&k);
        }
    }

    /// Whether a search in `base` can be answered from here alone. `skip`: folders the search leaves out anyway.
    pub fn covers(&self, base: &Path, skip: &[String]) -> bool {
        let key = key(base);
        self.ready() && !self.changes.lock().lost && self.left_out.iter().all(|l| !l.starts_with(&key) || skip.iter().any(|s| s.trim_end_matches('\\') == l.trim_end_matches('\\'))) && self.dirs.read().get(&key).is_some_and(|d| !d.hidden)
    }

    /// Everything in `base` that fits, at most `most`. `skip`: folders to leave out, as keys.
    pub fn find(&self, base: &Path, query: &Ask, hidden: bool, skip: &[String], most: usize, stop: &(dyn Fn() -> bool + Sync)) -> Vec<Entry> {
        self.catch_up(true);
        let key = key(base);
        let skip: Vec<String> = skip.iter().map(|s| format!("{}\\", s.trim_end_matches('\\'))).collect();
        let dirs = self.dirs.read();
        let inside: Vec<&Dir> = dirs.range(key.clone()..).take_while(|(k, _)| k.starts_with(&key)).filter(|(k, d)| (hidden || !d.hidden) && !skip.iter().any(|s| k.starts_with(s))).map(|(_, d)| d).collect();
        let mut found: Vec<Entry> = inside
            .par_iter()
            .flat_map_iter(|d| {
                let mut out = Vec::new();
                if !stop() {
                    let mut e = Entry { id: 0, name: String::new(), raw: None, size: 0, modified: 0, attrs: 0, folder: None, rank: 0, note: None };
                    for (i, name, item) in d.entries() {
                        e.name.clear();
                        e.name.push_str(name);
                        (e.size, e.modified, e.attrs) = (item.size, item.modified, item.attrs);
                        if (hidden || !e.hidden())
                            && let Some(rank) = query.rank(&e)
                        {
                            out.push(Entry { rank, ..d.entry(i, name, item) });
                        }
                    }
                }
                out
            })
            .collect();
        if found.len() > most {
            found.sort_by_key(|e| e.rank);
            found.truncate(most);
        }
        found
    }
}

/// Tells of changes in `root` and everything in it, for as long as `tell` returns true.
fn follow(root: &Path, tell: &mut dyn FnMut(Vec<PathBuf>, Vec<PathBuf>, bool) -> bool) {
    struct Open(HANDLE);
    impl Drop for Open {
        fn drop(&mut self) {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
    let name = wide(root);
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    let Ok(dir) = (unsafe { CreateFileW(PCWSTR(name.as_ptr()), FILE_LIST_DIRECTORY.0, share, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None) }) else { return };
    let dir = Open(dir);
    let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE;
    // of u32, as the records in it start at multiples of four
    let mut buf = vec![0u32; 256 << 10];
    loop {
        let mut len = 0u32;
        let ok = unsafe { ReadDirectoryChangesW(dir.0, buf.as_mut_ptr().cast(), (buf.len() * 4) as u32, true, what, Some(&mut len), None, None) };
        if ok.is_err() {
            tell(Vec::new(), Vec::new(), true);
            return;
        }
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), (len as usize).min(buf.len() * 4)) };
        let (mut names, mut written) = (BTreeSet::new(), BTreeSet::new());
        let mut at = 0;
        // next record, action, length of the name, name
        while let Some(head) = bytes.get(at..at + 12) {
            let n = |i: usize| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
            let units: Vec<u16> = bytes.get(at + 12..at + 12 + n(8) as usize).unwrap_or_default().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            let path = root.join(OsString::from_wide(&units));
            if let Some(parent) = path.parent() {
                if n(4) == 3 { written.insert(parent.to_path_buf()) } else { names.insert(parent.to_path_buf()) };
            }
            if n(0) == 0 {
                break;
            }
            at += n(0) as usize;
        }
        // nothing at all means there was too much to tell
        if !tell(names.into_iter().collect(), written.into_iter().collect(), len == 0) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn knows_names_and_keeps_up() {
        let d = tempfile::tempdir().unwrap();
        let root = std::path::absolute(d.path()).unwrap();
        let p = |s: &str| root.join(s.replace('/', "\\"));
        fs::create_dir_all(p("a/b")).unwrap();
        fs::create_dir_all(p("ab")).unwrap();
        fs::create_dir_all(p("out")).unwrap();
        for f in ["a/find1", "a/b/find2", "ab/find3", "out/find4", "no"] {
            fs::write(p(f), "").unwrap();
        }
        let x = Index::start(vec![root.clone()], vec![p("out")]);
        let wait = |f: &dyn Fn() -> bool| {
            let t = Instant::now();
            while !f() {
                assert!(t.elapsed() < Duration::from_secs(10), "too slow");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        wait(&|| x.ready());
        let find = |base: &Path, text: &str| {
            let mut n: Vec<String> = x.find(base, &Ask::new(text).unwrap(), false, &[], 100, &|| false).into_iter().map(|e| e.path(Path::new("")).strip_prefix(&root).unwrap().to_string_lossy().into_owned()).collect();
            n.sort();
            n
        };
        assert_eq!(find(&root, "find"), [r"a\b\find2", r"a\find1", r"ab\find3"]);
        assert_eq!(find(&p("a"), "find"), [r"a\b\find2", r"a\find1"], "not the folder whose name only begins the same");
        assert!(!x.covers(&root, &[]) && x.covers(&root, &[p("out").to_string_lossy().to_lowercase()]) && x.covers(&p("a"), &[]));

        fs::write(p("a/find5"), "").unwrap();
        wait(&|| find(&p("a"), "find5").len() == 1);
        fs::rename(p("a"), p("z")).unwrap();
        wait(&|| find(&root, "find") == [r"ab\find3", r"z\b\find2", r"z\find1", r"z\find5"]);
        fs::remove_dir_all(p("z")).unwrap();
        wait(&|| find(&root, "find") == [r"ab\find3"]);
        fs::write(p("no"), "12345").unwrap();
        wait(&|| x.find(&root, &Ask::new("no").unwrap(), false, &[], 9, &|| false)[0].size == 5);
    }
}
