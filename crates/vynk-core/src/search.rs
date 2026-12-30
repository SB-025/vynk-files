//! Looks for names in folders and everything inside them, by walking the disk with several threads.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use parking_lot::{Condvar, Mutex};

use crate::ask::Ask;
use crate::entry::Entry;
use crate::index::Index;
use crate::listing::list_dir;
use crate::packed;
use crate::places;

const REPARSE: u32 = 0x400;
/// More matches than anyone reads; the search stops there.
pub const MAX_HITS: usize = 20_000;

/// Where to look, one stage after another, and folders to leave out.
pub struct Scope {
    pub stages: Vec<Vec<PathBuf>>,
    pub skip: Vec<PathBuf>,
}

impl Scope {
    pub fn folder(path: PathBuf) -> Self {
        Self { stages: vec![vec![path]], skip: Vec::new() }
    }

    /// The user's own folders only.
    pub fn places() -> Self {
        Self { stages: vec![places::places().into_iter().map(|p| p.path).collect()], skip: Vec::new() }
    }

    /// The whole PC: the user's own folders first, as what is looked for is usually there, then the drives.
    /// Windows' own folder is left out, and so are network drives, which can take very long.
    pub fn this_pc() -> Self {
        let mine: Vec<PathBuf> = places::places().into_iter().map(|p| p.path).collect();
        let drives: Vec<PathBuf> = places::drives().into_iter().filter(|d| d.kind != "network").map(|d| d.path).collect();
        let mut skip = mine.clone();
        skip.extend(std::env::var_os("SystemRoot").map(PathBuf::from));
        Self { stages: vec![mine, drives], skip }
    }
}

fn key(p: &Path) -> String {
    p.to_string_lossy().trim_end_matches('\\').to_lowercase()
}

struct Queue {
    folders: VecDeque<Arc<PathBuf>>,
    /// Folders waiting or being read. At zero the walk is over.
    open: usize,
}

/// Walks `scope`, handing matches over as they are found. `on_hits` runs on the calling thread.
/// Returns true when it stopped at [`MAX_HITS`].
pub fn run(scope: &Scope, index: Option<&Index>, query: &Ask, hidden: bool, cancelled: &(dyn Fn() -> bool + Sync), on_hits: &mut dyn FnMut(Vec<Entry>)) -> bool {
    let skip: Vec<String> = scope.skip.iter().map(|p| key(p)).collect();
    if let Some((file, inside)) = scope.stages.first().and_then(|s| packed::split(s.first()?)) {
        if let Ok(p) = packed::open(&file) {
            on_hits(p.find(&inside, query));
        }
        return false;
    }
    let found = Mutex::new(Vec::new());
    let total = AtomicUsize::new(0);
    let stop = || cancelled() || total.load(Ordering::Relaxed) >= MAX_HITS;
    for stage in &scope.stages {
        // a folder inside another one of the same stage is reached through that one
        let roots: Vec<Arc<PathBuf>> = stage.iter().filter(|a| !stage.iter().any(|b| *a != b && a.starts_with(b))).cloned().map(Arc::new).collect();
        let (known, roots): (Vec<_>, Vec<_>) = roots.into_iter().partition(|r| index.is_some_and(|x| x.covers(r, &skip)));
        for (root, x) in known.iter().zip(index.into_iter().cycle()) {
            // what this stage is itself about is not left out of it
            let skip: Vec<String> = skip.iter().filter(|s| **s != key(root)).cloned().collect();
            let hits = x.find(root, query, hidden, &skip, MAX_HITS - total.load(Ordering::Relaxed).min(MAX_HITS), &stop);
            total.fetch_add(hits.len(), Ordering::Relaxed);
            if !hits.is_empty() && !cancelled() {
                on_hits(hits);
            }
        }
        if roots.is_empty() {
            if stop() {
                break;
            }
            continue;
        }
        let queue = Mutex::new(Queue { open: roots.len(), folders: roots.into() });
        let (work, done) = (Condvar::new(), Condvar::new());
        let worker = || {
            loop {
                let dir = {
                    let mut q = queue.lock();
                    loop {
                        if q.open == 0 {
                            return;
                        }
                        if let Some(d) = q.folders.pop_front() {
                            break d;
                        }
                        work.wait(&mut q);
                    }
                };
                let (mut inside, mut hits) = (Vec::new(), Vec::new());
                if !stop() {
                    // a folder that may not be read is passed over
                    let _ = list_dir(&dir, 1024, &stop, &mut |batch| {
                        for mut e in batch {
                            if !hidden && e.hidden() {
                                continue;
                            }
                            // links are listed but not followed: they can lead round in circles
                            if e.is_dir() && e.attrs & REPARSE == 0 && !e.name.eq_ignore_ascii_case("$Recycle.Bin") {
                                let path = e.path(&dir);
                                if skip.is_empty() || !skip.contains(&key(&path)) {
                                    inside.push(Arc::new(path));
                                }
                            }
                            if let Some(rank) = query.rank(&e) {
                                e.rank = rank;
                                e.folder = Some(dir.clone());
                                hits.push(e);
                            }
                        }
                    });
                }
                if !hits.is_empty() {
                    total.fetch_add(hits.len(), Ordering::Relaxed);
                    found.lock().append(&mut hits);
                }
                let mut q = queue.lock();
                q.open += inside.len();
                q.open -= 1;
                q.folders.extend(inside);
                if q.open == 0 {
                    done.notify_all();
                }
                work.notify_all();
            }
        };
        std::thread::scope(|s| {
            let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8);
            for _ in 0..threads {
                s.spawn(worker);
            }
            loop {
                let over = {
                    let mut q = queue.lock();
                    if q.open > 0 {
                        done.wait_for(&mut q, Duration::from_millis(100));
                    }
                    q.open == 0
                };
                let hits = std::mem::take(&mut *found.lock());
                if !hits.is_empty() && !cancelled() {
                    on_hits(hits);
                }
                if over {
                    break;
                }
            }
        });
        if stop() {
            break;
        }
    }
    total.load(Ordering::Relaxed) >= MAX_HITS
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn names(scope: &Scope, text: &str, hidden: bool) -> Vec<String> {
        let mut out = Vec::new();
        run(scope, None, &Ask::new(text).unwrap(), hidden, &|| false, &mut |h| out.extend(h.into_iter().map(|e| e.name)));
        out.sort();
        out
    }

    #[test]
    fn looks_in_subfolders_once_and_skips() {
        let d = tempfile::tempdir().unwrap();
        for p in ["a/b/c", "win", "mine"] {
            fs::create_dir_all(d.path().join(p)).unwrap();
        }
        for p in ["find0", "a/find1", "a/b/c/find2", "win/find3", "mine/find4", "a/no"] {
            fs::write(d.path().join(p), "").unwrap();
        }
        assert_eq!(names(&Scope::folder(d.path().into()), "find", false), ["find0", "find1", "find2", "find3", "find4"]);
        let mine = d.path().join("mine");
        let pc = Scope { stages: vec![vec![mine.clone()], vec![d.path().into()]], skip: vec![mine, d.path().join("WIN")] };
        assert_eq!(names(&pc, "find", false), ["find0", "find1", "find2", "find4"]);
    }

    #[test]
    fn a_missing_folder_ends_quietly() {
        assert!(names(&Scope::folder(r"C:\no such folder here".into()), "x", false).is_empty());
    }
}
