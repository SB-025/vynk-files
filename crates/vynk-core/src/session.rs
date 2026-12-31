//! One open folder (a tab). The whole list lives here; the interface asks only for the rows on screen.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use parking_lot::Mutex;
use rayon::prelude::*;
use serde::Serialize;

use crate::entry::Entry;
use crate::index::Index;
use crate::listing::{ListError, list_dir};
use crate::away;
use crate::packed;
use crate::tags;
use crate::paths::verbatim;
use crate::ask::Ask;
use crate::search::{self, Scope};
use crate::view::{GroupBy, ViewSpec, compute, group_of};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub tab: u32,
    pub path: String,
    /// Changes whenever rows may have changed.
    pub version: u64,
    pub count: usize,
    pub total: usize,
    pub loading: bool,
    pub error: Option<String>,
    /// A search that stopped because it found so much.
    pub limited: bool,
    /// The archive that this is in, if any.
    pub packed: Option<String>,
    /// The connection or phone that this is on, if any: the path to the top of it.
    pub far: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Row {
    pub id: u32,
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub modified: i64,
    pub hidden: bool,
    /// Where a search result is.
    pub folder: Option<String>,
    /// The passage that matched.
    pub note: Option<String>,
    /// Its colour.
    pub tag: Option<&'static str>,
}

/// Where the groups of the list begin.
#[derive(Debug, Serialize)]
pub struct Groups {
    pub version: u64,
    pub groups: Vec<(usize, String)>,
}

#[derive(Debug, Serialize)]
pub struct Rows {
    pub version: u64,
    pub start: usize,
    pub rows: Vec<Row>,
}

/// The selection after a change: what is still on show, and where the focused item went.
#[derive(Debug, Serialize)]
pub struct Resync {
    pub ids: Vec<u32>,
    pub focus: Option<usize>,
}

/// Another way to find files than by walking through folders.
pub type Finder = Box<dyn FnOnce() -> Vec<Entry> + Send>;
pub type Notify = Arc<dyn Fn(Status) + Send + Sync>;

struct Inner {
    /// Which load may write its result; an older one is dropped.
    load: u64,
    path: PathBuf,
    /// For search results, the interface's name for the search; there is no open folder then.
    search: Option<String>,
    packed: Option<PathBuf>,
    limited: bool,
    entries: Arc<Vec<Entry>>,
    view: Arc<Vec<u32>>,
    spec: ViewSpec,
    version: u64,
    loading: bool,
    error: Option<String>,
    cancel: Arc<AtomicBool>,
}

pub struct Session {
    tab: u32,
    notify: Notify,
    next_id: AtomicU32,
    inner: Mutex<Inner>,
    watcher: Mutex<Option<RecommendedWatcher>>,
}

/// A folder read faster than this appears once, already sorted, instead of filling in.
const PARTIAL_AFTER: Duration = Duration::from_millis(150);

impl Session {
    pub fn new(tab: u32, notify: Notify) -> Arc<Self> {
        Arc::new(Self {
            tab,
            notify,
            next_id: AtomicU32::new(1),
            inner: Mutex::new(Inner {
                load: 0,
                path: PathBuf::new(),
                search: None,
                packed: None,
                limited: false,
                entries: Arc::default(),
                view: Arc::default(),
                spec: ViewSpec::default(),
                version: 0,
                loading: false,
                error: None,
                cancel: Arc::default(),
            }),
            watcher: Mutex::new(None),
        })
    }

    fn status_of(&self, i: &Inner) -> Status {
        Status {
            tab: self.tab,
            path: i.search.clone().unwrap_or_else(|| i.path.to_string_lossy().into_owned()),
            limited: i.limited,
            packed: i.packed.as_ref().map(|p| p.to_string_lossy().into_owned()),
            far: away::far(&i.path).map(|p| p.to_string_lossy().into_owned()),
            version: i.version,
            count: i.view.len(),
            total: i.entries.len(),
            loading: i.loading,
            error: i.error.clone(),
        }
    }

    pub fn status(&self) -> Status {
        self.status_of(&self.inner.lock())
    }

    /// Opens another folder and returns once it is read (or something newer took its place).
    pub fn open(self: &Arc<Self>, path: &Path, spec: ViewSpec) {
        let packed = packed::split(path).map(|p| p.0);
        let status = {
            let mut i = self.inner.lock();
            i.path = path.to_path_buf();
            i.packed = packed.clone();
            i.search = None;
            i.limited = false;
            i.spec = spec;
            i.entries = Arc::default();
            i.view = Arc::default();
            i.error = None;
            i.loading = true;
            i.version += 1;
            self.status_of(&i)
        };
        (self.notify)(status);
        // watching starts before reading, so a change in between is not missed
        if away::far(path).is_some() {
            *self.watcher.lock() = None; // nobody tells what changes there; F5 does
        } else {
            self.watch(path, packed.as_deref().and_then(Path::parent).unwrap_or(path));
        }
        self.load(false);
    }

    /// Reads the folder again, keeping ids (and so the selection) of files that are still there.
    ///
    /// Search results are not searched for again: those that are gone are taken out.
    pub fn refresh(&self) {
        let (searching, packed, entries, load) = {
            let i = self.inner.lock();
            (i.search.is_some(), i.packed.is_some(), i.entries.clone(), i.load)
        };
        if searching && packed {
            return; // nothing in an archive goes away by itself
        }
        if searching {
            let gone: HashSet<u32> = entries.par_iter().filter(|e| std::fs::symlink_metadata(verbatim(&e.path(Path::new("")))).is_err()).map(|e| e.id).collect();
            if !gone.is_empty() {
                self.change(load, None, |all| all.iter().filter(|e| !gone.contains(&e.id)).cloned().collect());
            }
            return;
        }
        if !self.inner.lock().path.as_os_str().is_empty() {
            self.load(true);
        }
    }

    /// Looks for names and fills the list with what is found. Returns when the search is over or something newer took its place.
    /// `label` is what the interface calls this search. `more`: other ways to find files, run at the same time.
    pub fn search(&self, label: String, scope: &Scope, index: Option<&Index>, query: &Ask, spec: ViewSpec, more: Vec<Finder>) {
        *self.watcher.lock() = None;
        let hidden = spec.show_hidden;
        let packed = scope.stages.first().and_then(|s| packed::split(s.first()?)).map(|p| p.0);
        let (status, load, cancel) = {
            let mut i = self.inner.lock();
            i.cancel.store(true, Ordering::Relaxed);
            i.cancel = Arc::default();
            i.load += 1;
            i.path = PathBuf::new();
            i.packed = packed;
            i.search = Some(label);
            i.limited = false;
            i.spec = spec;
            i.entries = Arc::default();
            i.view = Arc::default();
            i.error = None;
            i.loading = true;
            i.version += 1;
            (self.status_of(&i), i.load, i.cancel.clone())
        };
        (self.notify)(status);
        let known = Mutex::new(HashSet::new());
        let add = |mut hits: Vec<Entry>| {
            {
                // each file once, however it was found
                let mut known = known.lock();
                hits.retain(|e| known.insert(e.path(Path::new("")).to_string_lossy().to_lowercase()));
            }
            if hits.is_empty() || cancel.load(Ordering::Relaxed) {
                return;
            }
            let first = self.next_id.fetch_add(hits.len() as u32, Ordering::Relaxed);
            for (k, e) in hits.iter_mut().enumerate() {
                e.id = first + k as u32;
            }
            // added to what is there, not put in its place: a result deleted meanwhile stays gone
            self.change(load, None, |all| all.iter().chain(&hits).cloned().collect());
        };
        let limited = std::thread::scope(|s| {
            for find in more {
                let add = &add;
                s.spawn(move || add(find()));
            }
            search::run(scope, index, query, hidden, &|| cancel.load(Ordering::Relaxed), &mut |hits| add(hits))
        });
        self.change(load, Some(limited), |all| all.to_vec());
    }

    /// Replaces the entries by what `f` makes of them. `over`: the search has ended, and whether it stopped early.
    fn change(&self, load: u64, over: Option<bool>, f: impl Fn(&[Entry]) -> Vec<Entry>) {
        loop {
            let (old, spec) = {
                let i = self.inner.lock();
                (i.entries.clone(), i.spec.clone())
            };
            let new = f(&old);
            let view = compute(&new, &spec);
            let mut i = self.inner.lock();
            if i.load != load {
                return;
            }
            if i.spec != spec || !Arc::ptr_eq(&i.entries, &old) {
                continue; // changed meanwhile: made again from what is there now
            }
            i.entries = Arc::new(new);
            i.view = Arc::new(view);
            if let Some(limited) = over {
                i.loading = false;
                i.limited = limited;
            }
            i.version += 1;
            let status = self.status_of(&i);
            drop(i);
            (self.notify)(status);
            return;
        }
    }

    /// Gives a search result its new name after a rename. An open folder finds out by itself.
    pub fn renamed(&self, id: u32, name: &str) {
        let (searching, load) = {
            let i = self.inner.lock();
            (i.search.is_some(), i.load)
        };
        if searching {
            self.change(load, None, |all| {
                let mut all = all.to_vec();
                for e in all.iter_mut().filter(|e| e.id == id) {
                    e.name = name.into();
                    e.raw = None;
                }
                all
            });
        }
    }

    /// Stops all work, for a closed tab.
    pub fn close(&self) {
        *self.watcher.lock() = None;
        let mut i = self.inner.lock();
        i.load += 1;
        i.cancel.store(true, Ordering::Relaxed);
        i.path = PathBuf::new();
        i.search = None;
        i.entries = Arc::default();
        i.view = Arc::default();
    }

    fn load(&self, soft: bool) {
        let (load, path, cancel) = {
            let mut i = self.inner.lock();
            i.cancel.store(true, Ordering::Relaxed);
            i.cancel = Arc::default();
            i.load += 1;
            (i.load, i.path.clone(), i.cancel.clone())
        };
        let mut all: Vec<Entry> = Vec::new();
        let mut next_partial = Instant::now() + PARTIAL_AFTER;
        let number = |batch: &mut Vec<Entry>| {
            let first = self.next_id.fetch_add(batch.len() as u32, Ordering::Relaxed);
            for (k, e) in batch.iter_mut().enumerate() {
                e.id = first + k as u32;
            }
        };
        let result = if let Some(read) = away::list(&path) {
            read.map(|mut list| {
                number(&mut list);
                all = list;
            })
        } else {
            let read = list_dir(&path, 1024, &|| cancel.load(Ordering::Relaxed), &mut |mut batch| {
            number(&mut batch);
            all.append(&mut batch);
            if !soft && Instant::now() >= next_partial {
                let began = Instant::now();
                self.publish(load, Arc::new(all.clone()), true, None);
                // showing progress never takes more than a small part of the time
                next_partial = Instant::now() + (began.elapsed() * 8).max(PARTIAL_AFTER);
            }
            });
            if read == Err(ListError::Cancelled) {
                return;
            }
            read.map_err(|e| e.to_string())
        };
        if soft {
            let old = self.inner.lock().entries.clone();
            let known: HashMap<(&str, bool), u32> = old.iter().filter(|e| e.raw.is_none()).map(|e| ((e.name.as_str(), e.is_dir()), e.id)).collect();
            for e in all.iter_mut().filter(|e| e.raw.is_none()) {
                if let Some(&id) = known.get(&(e.name.as_str(), e.is_dir())) {
                    e.id = id;
                }
            }
            if result.is_ok() && all == *old {
                let i = self.inner.lock();
                if i.load == load && !i.loading && i.error.is_none() {
                    return; // nothing changed: nothing to redraw
                }
            }
        }
        if result.is_err() {
            // a list that stopped halfway must not look complete
            all.clear();
        }
        self.publish(load, Arc::new(all), false, result.err());
    }

    fn publish(&self, load: u64, entries: Arc<Vec<Entry>>, loading: bool, error: Option<String>) {
        let mut spec = self.inner.lock().spec.clone();
        loop {
            // sorted outside the lock; done again if the sorting was changed meanwhile
            let view = compute(&entries, &spec);
            let mut i = self.inner.lock();
            if i.load != load {
                return;
            }
            if i.spec != spec {
                spec = i.spec.clone();
                continue;
            }
            i.entries = entries;
            i.view = Arc::new(view);
            i.loading = loading;
            i.error = error;
            i.version += 1;
            let status = self.status_of(&i);
            drop(i);
            (self.notify)(status);
            return;
        }
    }

    pub fn set_spec(&self, spec: ViewSpec) {
        let mut entries = {
            let mut i = self.inner.lock();
            if i.spec == spec {
                return;
            }
            i.spec = spec.clone();
            i.entries.clone()
        };
        loop {
            let view = compute(&entries, &spec);
            let mut i = self.inner.lock();
            if i.spec != spec {
                return; // a newer choice is on its way
            }
            if !Arc::ptr_eq(&i.entries, &entries) {
                entries = i.entries.clone();
                continue;
            }
            i.view = Arc::new(view);
            i.version += 1;
            let status = self.status_of(&i);
            drop(i);
            (self.notify)(status);
            return;
        }
    }

    fn shown(&self) -> (Arc<Vec<Entry>>, Arc<Vec<u32>>, u64) {
        let i = self.inner.lock();
        (i.entries.clone(), i.view.clone(), i.version)
    }

    pub fn rows(&self, start: usize, end: usize) -> Rows {
        let (entries, view, version) = self.shown();
        let dir = self.folder().unwrap_or_default();
        let end = end.min(view.len()).min(start.saturating_add(1000));
        let start = start.min(end);
        let rows = view[start..end]
            .iter()
            .map(|&i| {
                let e = &entries[i as usize];
                Row { id: e.id, name: e.name.clone(), dir: e.is_dir(), size: e.size, modified: e.modified, hidden: e.hidden(), folder: e.folder.as_ref().map(|f| f.to_string_lossy().into_owned()), note: e.note.clone(), tag: tags::of(&e.path(&dir)) }
            })
            .collect();
        Rows { version, start, rows }
    }

    pub fn groups(&self) -> Groups {
        let (entries, view, version) = self.shown();
        let by = self.inner.lock().spec.group;
        let mut groups: Vec<(usize, String)> = Vec::new();
        if by != GroupBy::None {
            let now = chrono::Local::now();
            for (at, &i) in view.iter().enumerate() {
                let g = group_of(&entries[i as usize], by, now).1;
                if groups.last().is_none_or(|l| l.1 != g) {
                    groups.push((at, g));
                }
            }
        }
        Groups { version, groups }
    }

    /// The rows look different now, though the files are the same.
    pub fn redraw(&self) {
        let status = {
            let mut i = self.inner.lock();
            i.version += 1;
            self.status_of(&i)
        };
        (self.notify)(status);
    }

    /// How each item on show differs from the one of the same name in another folder: "only" here, "newer", "older",
    /// "differs" or "same". Folders are the same when there is one of that name; what is in them isn't looked at.
    pub fn compare(&self, other: &Self) -> Vec<(u32, &'static str)> {
        let (mine, view, _) = self.shown();
        let theirs = other.shown().0;
        let there: HashMap<(String, bool), &Entry> = theirs.iter().map(|e| ((e.name.to_lowercase(), e.is_dir()), e)).collect();
        view.iter()
            .map(|&i| {
                let e = &mine[i as usize];
                let how = match there.get(&(e.name.to_lowercase(), e.is_dir())) {
                    None => "only",
                    Some(_) if e.is_dir() => "same",
                    // USB sticks keep the time only to two seconds
                    Some(o) if e.modified > o.modified + 2000 => "newer",
                    Some(o) if e.modified < o.modified - 2000 => "older",
                    Some(o) if e.size != o.size => "differs",
                    _ => "same",
                };
                (e.id, how)
            })
            .collect()
    }

    /// Ids of the rows `a..=b`, either way round.
    pub fn range(&self, a: usize, b: usize) -> Vec<u32> {
        let (entries, view, _) = self.shown();
        view.iter().skip(a.min(b)).take(a.abs_diff(b).saturating_add(1)).map(|&i| entries[i as usize].id).collect()
    }

    pub fn resync(&self, ids: Vec<u32>, focus: Option<u32>) -> Resync {
        let (entries, view, _) = self.shown();
        let wanted: HashSet<u32> = ids.into_iter().collect();
        let mut out = Resync { ids: Vec::new(), focus: None };
        for (at, &i) in view.iter().enumerate() {
            let id = entries[i as usize].id;
            if wanted.contains(&id) {
                out.ids.push(id);
            }
            if focus == Some(id) {
                out.focus = Some(at);
            }
        }
        out
    }

    /// The row and id of the item called `name`.
    pub fn locate(&self, name: &str) -> Option<(usize, u32)> {
        let (entries, view, _) = self.shown();
        view.iter().enumerate().map(|(at, &i)| (at, &entries[i as usize])).find(|(_, e)| e.name == name).map(|(at, e)| (at, e.id))
    }

    /// The next row from `from` on whose name starts with `text`, going round at the end.
    pub fn find_prefix(&self, text: &str, from: usize) -> Option<(usize, u32)> {
        let (entries, view, _) = self.shown();
        let text = text.to_lowercase();
        let n = view.len();
        (0..n).map(|k| (from + k) % n).map(|at| (at, &entries[view[at] as usize])).find(|(_, e)| e.name.to_lowercase().starts_with(&text)).map(|(at, e)| (at, e.id))
    }

    /// The open folder. None for search results.
    pub fn folder(&self) -> Option<PathBuf> {
        let i = self.inner.lock();
        (!i.path.as_os_str().is_empty()).then(|| i.path.clone())
    }

    /// Full paths of items. Only for items on show: something hidden by a filter is never acted on by surprise.
    pub fn paths(&self, ids: &[u32]) -> Option<Vec<PathBuf>> {
        let (dir, entries, view) = {
            let i = self.inner.lock();
            (i.path.clone(), i.entries.clone(), i.view.clone())
        };
        let wanted: HashSet<u32> = ids.iter().copied().collect();
        let found: Vec<PathBuf> = view.iter().map(|&i| &entries[i as usize]).filter(|e| wanted.contains(&e.id)).map(|e| e.path(&dir)).collect();
        (!found.is_empty() && found.len() == wanted.len()).then_some(found)
    }

    fn watch(self: &Arc<Self>, path: &Path, dir: &Path) {
        *self.watcher.lock() = None;
        let (tx, rx) = mpsc::channel::<()>();
        let made = notify::recommended_watcher(move |_| {
            let _ = tx.send(());
        });
        let Ok(mut w) = made else { return };
        if w.watch(dir, RecursiveMode::NonRecursive).is_err() {
            return; // some network drives can't be watched; F5 still works
        }
        let weak = Arc::downgrade(self);
        let watched = path.to_path_buf();
        std::thread::spawn(move || {
            // ends when the watcher (and with it the sender) is dropped
            while rx.recv().is_ok() {
                let began = Instant::now();
                while began.elapsed() < Duration::from_secs(1) && rx.recv_timeout(Duration::from_millis(200)).is_ok() {}
                let Some(s) = weak.upgrade() else { return };
                if s.folder().as_ref() != Some(&watched) {
                    return;
                }
                s.refresh();
            }
        });
        // a newer folder may have been opened while this one was being set up
        if self.folder().as_deref() == Some(path) {
            *self.watcher.lock() = Some(w);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::SortKey;
    use std::fs;

    fn session() -> Arc<Session> {
        Session::new(1, Arc::new(|_| {}))
    }
    #[test]
    fn compares_two_folders() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        for (dir, name, text, time) in [(&a, "same.txt", "1", 50), (&b, "SAME.txt", "1", 51), (&a, "new.txt", "1", 90), (&b, "new.txt", "1", 50), (&a, "size.txt", "12", 50), (&b, "size.txt", "1", 50), (&a, "mine.txt", "", 1)] {
            fs::create_dir_all(dir.join("sub")).unwrap();
            fs::write(dir.join(name), text).unwrap();
            fs::File::options().write(true).open(dir.join(name)).unwrap().set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + time)).unwrap();
        }
        let (x, y) = (session(), session());
        x.open(&a, ViewSpec::default());
        y.open(&b, ViewSpec::default());
        let how = |a: &Session, b: &Session| a.compare(b).into_iter().map(|c| c.1).collect::<Vec<_>>();
        assert_eq!(how(&x, &y), ["same", "only", "newer", "same", "differs"]);
        assert_eq!(how(&y, &x), ["same", "older", "same", "differs"]);
    }

    fn names(s: &Session) -> Vec<String> {
        s.rows(0, 1000).rows.into_iter().map(|r| r.name).collect()
    }

    #[test]
    fn opens_sorts_and_keeps_ids_over_a_refresh() {
        let d = tempfile::tempdir().unwrap();
        for n in ["a10.txt", "a2.txt", "b.txt"] {
            fs::write(d.path().join(n), n).unwrap();
        }
        fs::create_dir(d.path().join("z")).unwrap();
        let s = session();
        s.open(d.path(), ViewSpec::default());
        assert_eq!(names(&s), ["z", "a2.txt", "a10.txt", "b.txt"]);
        let b = s.locate("b.txt").unwrap().1;
        let a2 = s.locate("a2.txt").unwrap().1;
        fs::remove_file(d.path().join("a2.txt")).unwrap();
        fs::write(d.path().join("a1.txt"), "").unwrap();
        s.refresh();
        assert_eq!(names(&s), ["z", "a1.txt", "a10.txt", "b.txt"]);
        let r = s.resync(vec![a2, b], Some(b));
        assert_eq!((r.ids, r.focus), (vec![b], Some(3)));
        assert_eq!(s.paths(&[a2, b]), None, "an item that is gone stops the action");
        assert_eq!(s.paths(&[b]), Some(vec![d.path().join("b.txt")]));
    }

    #[test]
    fn filtered_out_items_cannot_be_acted_on() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("keep.txt"), "").unwrap();
        fs::write(d.path().join("other.txt"), "").unwrap();
        let s = session();
        s.open(d.path(), ViewSpec::default());
        let keep = s.locate("keep.txt").unwrap().1;
        s.set_spec(ViewSpec { filter: "other".into(), ..Default::default() });
        assert_eq!(names(&s), ["other.txt"]);
        assert_eq!(s.paths(&[keep]), None);
        assert_eq!(s.paths(&[]), None);
    }

    #[test]
    fn old_ids_mean_nothing_in_another_folder() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fs::write(a.path().join("x"), "").unwrap();
        fs::write(b.path().join("x"), "").unwrap();
        let s = session();
        s.open(a.path(), ViewSpec::default());
        let id = s.locate("x").unwrap().1;
        s.open(b.path(), ViewSpec::default());
        assert_eq!(s.paths(&[id]), None);
    }

    #[test]
    fn search_results_can_be_acted_on() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("deep/er/bleach")).unwrap();
        fs::write(d.path().join("deep/my bleach.txt"), "").unwrap();
        fs::write(d.path().join("bleach.txt"), "").unwrap();
        let s = session();
        let spec = ViewSpec { sort: SortKey::Match, ..Default::default() };
        s.search("label".into(), &Scope::folder(d.path().into()), None, &Ask::new("bleach").unwrap(), spec, Vec::new());
        assert_eq!(names(&s), ["bleach", "bleach.txt", "my bleach.txt"], "best match first, folders before files");
        let st = s.status();
        assert!(st.path == "label" && !st.loading && !st.limited && s.folder().is_none());
        let id = s.locate("my bleach.txt").unwrap().1;
        let file = d.path().join("deep").join("my bleach.txt");
        assert_eq!(s.paths(&[id]), Some(vec![file.clone()]));
        fs::rename(&file, d.path().join("deep/renamed.txt")).unwrap();
        s.renamed(id, "renamed.txt");
        fs::remove_file(d.path().join("bleach.txt")).unwrap();
        s.refresh();
        assert_eq!(names(&s), ["bleach", "renamed.txt"]);
        s.open(d.path(), ViewSpec::default());
        assert_eq!(names(&s), ["deep"]);
    }

    #[test]
    fn a_missing_folder_says_so() {
        let d = tempfile::tempdir().unwrap();
        let s = session();
        s.open(&d.path().join("nope"), ViewSpec::default());
        let st = s.status();
        assert!(!st.loading && st.count == 0);
        assert_eq!(st.error, Some(ListError::NotFound.to_string()));
    }

    #[test]
    fn notices_changes_made_by_other_programs() {
        let d = tempfile::tempdir().unwrap();
        let s = session();
        s.open(d.path(), ViewSpec { sort: SortKey::Name, ..Default::default() });
        fs::write(d.path().join("new.txt"), "").unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while names(&s) != ["new.txt"] {
            assert!(Instant::now() < until, "the watcher never refreshed the list");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
