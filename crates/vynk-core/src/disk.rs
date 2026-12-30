//! What fills a drive, and files that are there twice.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::Mutex;
use rayon::prelude::*;
use serde::Serialize;

use crate::entry::Entry;
use crate::kinds::{KINDS, ending, kind};
use crate::library::{ONLINE_ONLY, REPARSE, millis, skipped};
use crate::listing::list_dir;
use crate::paths::verbatim;

/// Asked with the number of files so far; answers whether to go on.
pub type Going<'a> = &'a (dyn Fn(u64) -> bool + Sync);

fn pool() -> Option<rayon::ThreadPool> {
    // not the shared one: it sorts the lists on screen
    rayon::ThreadPoolBuilder::new().num_threads(8).build().ok()
}

struct Node {
    parent: u32,
    name: Box<str>,
    size: u64,
    files: u32,
    dir: bool,
}

/// The sizes of a folder and everything in it.
pub struct Space {
    base: PathBuf,
    nodes: Vec<Node>,
    endings: Vec<Box<str>>,
    /// Per folder: what the files right in it add up to, by ending.
    sums: Vec<Sum>,
}

struct Sum {
    dir: u32,
    ending: u32,
    size: u64,
    files: u32,
}

/// What is gathered while the folders are read.
#[derive(Default)]
struct Found {
    nodes: Vec<Node>,
    endings: HashMap<Box<str>, u32>,
    sums: Vec<Sum>,
}

#[derive(Debug, Serialize)]
pub struct TypeRow {
    /// Empty for files without one.
    pub ending: String,
    pub size: u64,
    pub files: u32,
}

#[derive(Debug, Serialize)]
pub struct LargeFile {
    pub path: PathBuf,
    pub size: u64,
}

#[derive(Debug, Serialize)]
pub struct KindRow {
    pub kind: &'static str,
    pub size: u64,
    pub files: u32,
    /// The endings that take the most.
    pub types: Vec<TypeRow>,
    pub largest: Vec<LargeFile>,
}

#[derive(Debug, Serialize)]
pub struct SpaceRow {
    pub id: u32,
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub files: u32,
}

#[derive(Debug, Serialize)]
pub struct SpaceView {
    pub path: PathBuf,
    pub size: u64,
    pub files: u32,
    pub parent: Option<u32>,
    pub rows: Vec<SpaceRow>,
    /// What is not worth a row of its own.
    pub rest: u64,
}

/// A folder or file in the map, with the larger things inside it.
#[derive(Debug, Serialize)]
pub struct Block {
    pub id: u32,
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub kind: &'static str,
    pub inside: Vec<Block>,
}

/// Files below this are only counted.
const LARGE: u64 = 1 << 20;

impl Space {
    pub fn read(base: &Path, going: Going) -> Option<Self> {
        let found = Mutex::new(Found { nodes: vec![Node { parent: 0, name: "".into(), size: 0, files: 0, dir: true }], ..Default::default() });
        let seen = AtomicU64::new(0);
        fn visit<'s>(s: &rayon::Scope<'s>, dir: PathBuf, id: u32, found: &'s Mutex<Found>, seen: &'s AtomicU64, going: Going<'s>) {
            if !going(seen.load(Ordering::Relaxed)) {
                return;
            }
            let (mut size, mut files, mut own) = (0u64, 0u32, Vec::new());
            let mut types: HashMap<String, (u64, u32)> = HashMap::new();
            // a folder that may not be read counts as empty
            let _ = list_dir(&dir, 4096, &|| false, &mut |batch| {
                for e in batch {
                    if e.is_dir() {
                        if e.attrs & REPARSE == 0 {
                            own.push((e.path(&dir), Node { parent: id, name: e.name.into(), size: 0, files: 0, dir: true }));
                        }
                        continue;
                    }
                    files += 1;
                    let sum = types.entry(ending(&e.name)).or_default();
                    sum.1 += 1;
                    if e.attrs & ONLINE_ONLY != 0 {
                        continue; // takes no space here
                    }
                    sum.0 += e.size;
                    if e.size >= LARGE {
                        own.push((PathBuf::new(), Node { parent: id, name: e.name.into(), size: e.size, files: 0, dir: false }));
                    } else {
                        size += e.size;
                    }
                }
            });
            seen.fetch_add(files as u64, Ordering::Relaxed);
            let mut lock = found.lock();
            let Found { nodes: all, endings, sums } = &mut *lock;
            for (e, (size, files)) in types {
                let next = endings.len() as u32;
                let ending = *endings.entry(e.into()).or_insert(next);
                sums.push(Sum { dir: id, ending, size, files });
            }
            all[id as usize].size += size;
            all[id as usize].files += files;
            let mut inside = Vec::new();
            for (path, node) in own {
                if node.dir {
                    inside.push((path, all.len() as u32));
                }
                all.push(node);
            }
            drop(lock);
            for (path, id) in inside {
                s.spawn(move |s| visit(s, path, id, found, seen, going));
            }
        }
        pool()?.scope(|s| visit(s, base.into(), 0, &found, &seen, going));
        if !going(seen.load(Ordering::Relaxed)) {
            return None;
        }
        let Found { mut nodes, endings: numbers, sums } = found.into_inner();
        let mut endings = vec![Box::default(); numbers.len()];
        for (e, i) in numbers {
            endings[i as usize] = e;
        }
        // whatever is inside comes after the folder it is in
        for i in (1..nodes.len()).rev() {
            let (size, files, parent) = (nodes[i].size, nodes[i].files, nodes[i].parent as usize);
            nodes[parent].size += size;
            nodes[parent].files += files;
        }
        Some(Self { base: base.into(), nodes, endings, sums })
    }

    pub fn path(&self, id: u32) -> Option<PathBuf> {
        let mut names = Vec::new();
        let mut at = id as usize;
        while at != 0 {
            let n = self.nodes.get(at)?;
            names.push(&*n.name);
            at = n.parent as usize;
        }
        let mut p = self.base.clone();
        p.extend(names.into_iter().rev());
        Some(p)
    }

    /// What sorts of files fill a folder and everything in it, the largest first.
    pub fn types(&self, id: u32) -> Option<Vec<KindRow>> {
        self.nodes.get(id as usize).filter(|n| n.dir)?;
        // a folder comes before whatever is inside
        let mut inside = vec![false; self.nodes.len()];
        inside[id as usize] = true;
        for i in id as usize + 1..self.nodes.len() {
            inside[i] = inside[self.nodes[i].parent as usize];
        }
        let mut by_ending = vec![(0u64, 0u32); self.endings.len()];
        for s in self.sums.iter().filter(|s| inside[s.dir as usize]) {
            by_ending[s.ending as usize].0 += s.size;
            by_ending[s.ending as usize].1 += s.files;
        }
        let mut rows: Vec<KindRow> = KINDS.iter().map(|&kind| KindRow { kind, size: 0, files: 0, types: Vec::new(), largest: Vec::new() }).collect();
        for (e, (size, files)) in self.endings.iter().zip(by_ending).filter(|(_, s)| s.1 > 0) {
            let row = &mut rows[kind(e)];
            row.size += size;
            row.files += files;
            row.types.push(TypeRow { ending: e.to_string(), size, files });
        }
        let mut large: Vec<usize> = (0..self.nodes.len()).filter(|&i| inside[i] && !self.nodes[i].dir).collect();
        large.sort_by_key(|&i| std::cmp::Reverse(self.nodes[i].size));
        for i in large {
            let n = &self.nodes[i];
            let row = &mut rows[kind(&ending(&n.name))];
            if row.largest.len() < 5 {
                row.largest.push(LargeFile { path: self.path(i as u32)?, size: n.size });
            }
        }
        rows.retain(|r| r.size > 0);
        rows.sort_by_key(|r| std::cmp::Reverse(r.size));
        for r in &mut rows {
            r.types.sort_by_key(|t| std::cmp::Reverse(t.size));
            r.types.truncate(8);
        }
        Some(rows)
    }

    /// A folder with everything in it that is large enough to be seen on a map.
    pub fn map(&self, id: u32) -> Option<Block> {
        let me = self.nodes.get(id as usize).filter(|n| n.dir)?;
        let least = (me.size / 500).max(1);
        // whatever holds something large is itself large, and comes before it
        let mut inside: HashMap<u32, Vec<u32>> = HashMap::from([(id, Vec::new())]);
        for (i, n) in self.nodes.iter().enumerate().skip(id as usize + 1).filter(|(_, n)| n.size >= least) {
            if let Some(list) = inside.get_mut(&n.parent) {
                list.push(i as u32);
                if n.dir {
                    inside.insert(i as u32, Vec::new());
                }
            }
        }
        fn block(s: &Space, id: u32, inside: &HashMap<u32, Vec<u32>>) -> Block {
            let n = &s.nodes[id as usize];
            let mut list: Vec<Block> = inside.get(&id).into_iter().flatten().map(|&i| block(s, i, inside)).collect();
            list.sort_by_key(|b| std::cmp::Reverse(b.size));
            Block { id, name: n.name.to_string(), dir: n.dir, size: n.size, kind: if n.dir { "" } else { KINDS[kind(&ending(&n.name))] }, inside: list }
        }
        Some(block(self, id, &inside))
    }

    /// The largest things in a folder, the largest first.
    pub fn view(&self, id: u32) -> Option<SpaceView> {
        let me = self.nodes.get(id as usize).filter(|n| n.dir)?;
        let mut rows: Vec<(u32, &Node)> = self.nodes.iter().enumerate().skip(1).filter(|(_, n)| n.parent == id && n.size > 0).map(|(i, n)| (i as u32, n)).collect();
        rows.sort_by(|a, b| b.1.size.cmp(&a.1.size));
        rows.truncate(100);
        let shown: u64 = rows.iter().map(|r| r.1.size).sum();
        Some(SpaceView {
            path: self.path(id)?,
            size: me.size,
            files: me.files,
            parent: (id != 0).then_some(me.parent),
            rows: rows.into_iter().map(|(id, n)| SpaceRow { id, name: n.name.to_string(), dir: n.dir, size: n.size, files: n.files }).collect(),
            rest: me.size - shown,
        })
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Twin {
    pub id: u32,
    pub path: PathBuf,
    pub modified: i64,
}

/// Files with the very same content.
#[derive(Clone, Debug, Serialize)]
pub struct Twins {
    pub size: u64,
    pub files: Vec<Twin>,
}

fn hash(p: &Path, limit: u64, stop: &(dyn Fn() -> bool + Sync)) -> Option<blake3::Hash> {
    let mut f = std::fs::File::open(verbatim(p)).ok()?.take(limit);
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0; 256 << 10];
    loop {
        if stop() {
            return None;
        }
        match f.read(&mut buf).ok()? {
            0 => return Some(h.finalize()),
            n => drop(h.update(&buf[..n])),
        }
    }
}

/// Finds files with the same content in `roots`, those that waste the most first. None when stopped.
/// Same size, then same beginning, then all of it: most files need not be read.
pub fn twins(roots: &[PathBuf], going: Going) -> Option<Vec<Twins>> {
    let mut by_size: HashMap<u64, Vec<(PathBuf, i64)>> = HashMap::new();
    let mut folders: Vec<PathBuf> = roots.iter().filter(|a| !roots.iter().any(|b| *a != b && a.starts_with(b))).cloned().collect();
    let mut seen = 0;
    while let Some(dir) = folders.pop() {
        let mut found: Vec<Entry> = Vec::new();
        let _ = list_dir(&dir, 4096, &|| false, &mut |b| found.extend(b));
        for e in found.into_iter().filter(|e| !e.hidden() && !skipped(&e.name)) {
            if e.is_dir() {
                if e.attrs & REPARSE == 0 {
                    folders.push(e.path(&dir));
                }
            } else if e.size > 0 && e.attrs & ONLINE_ONLY == 0 {
                seen += 1;
                by_size.entry(e.size).or_default().push((e.path(&dir), e.modified));
            }
        }
        if !going(seen) {
            return None;
        }
    }
    const START: u64 = 64 << 10;
    let stop = || !going(seen);
    let groups: Vec<(u64, Vec<(PathBuf, i64)>)> = by_size.into_iter().filter(|g| g.1.len() > 1).collect();
    let split = |files: Vec<(PathBuf, i64)>, limit: u64| -> Vec<Vec<(PathBuf, i64)>> {
        let mut same: HashMap<blake3::Hash, Vec<(PathBuf, i64)>> = HashMap::new();
        for f in files {
            if let Some(h) = hash(&f.0, limit, &stop) {
                same.entry(h).or_default().push(f);
            }
        }
        same.into_values().filter(|g| g.len() > 1).collect()
    };
    let mut out: Vec<Twins> = pool()?.install(|| {
        groups
            .into_par_iter()
            .flat_map_iter(|(size, files)| {
                let mut same = split(files, START);
                if size > START {
                    same = same.into_iter().flat_map(|g| split(g, u64::MAX)).collect();
                }
                same.into_iter().map(move |g| Twins { size, files: g.into_iter().map(|(path, modified)| Twin { id: 0, path, modified }).collect() })
            })
            .collect()
    });
    if stop() {
        return None;
    }
    out.sort_by_key(|g| (std::cmp::Reverse(g.size * (g.files.len() as u64 - 1)), g.files[0].path.clone()));
    out.truncate(500);
    let mut id = 0;
    for g in &mut out {
        // the oldest is most likely the original
        g.files.sort_by(|a, b| (a.modified, &a.path).cmp(&(b.modified, &b.path)));
        for f in &mut g.files {
            f.id = id;
            id += 1;
        }
    }
    Some(out)
}

/// The files to delete, if that is safe: of every group one file stays that is there and unchanged.
pub fn spare(groups: &[Twins], ids: &[u32]) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    for g in groups {
        let same = |f: &&Twin| std::fs::metadata(verbatim(&f.path)).is_ok_and(|m| m.len() == g.size && millis(&m) == f.modified);
        let (go, stay): (Vec<&Twin>, Vec<&Twin>) = g.files.iter().partition(|f| ids.contains(&f.id));
        if go.is_empty() {
            continue;
        }
        let name = go[0].path.file_name().unwrap_or_default().to_string_lossy();
        if !stay.iter().any(same) {
            return Err(format!("Nothing was deleted: no copy of \"{name}\" would be left. Keep at least one."));
        }
        if !go.iter().all(same) {
            return Err(format!("Nothing was deleted: \"{name}\" has changed since the search. Search again."));
        }
        out.extend(go.iter().map(|f| f.path.clone()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn adds_up_sizes() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("a/b")).unwrap();
        fs::write(d.path().join("a/b/big"), vec![0; 3 << 20]).unwrap();
        fs::write(d.path().join("a/small"), vec![0; 100]).unwrap();
        fs::write(d.path().join("top"), vec![0; 50]).unwrap();
        let s = Space::read(d.path(), &|_| true).unwrap();
        let v = s.view(0).unwrap();
        assert_eq!((v.size, v.files, v.rest, v.rows.len()), ((3 << 20) + 150, 3, 50, 1));
        let b = s.view(v.rows[0].id).unwrap();
        assert_eq!((b.path.clone(), b.size, b.rest, b.parent), (d.path().join("a"), (3 << 20) + 100, 100, Some(0)));
        let big = s.view(b.rows[0].id).unwrap().rows[0].id;
        assert_eq!(s.path(big).unwrap(), d.path().join("a").join("b").join("big"));
        assert!(Space::read(d.path(), &|_| false).is_none());
    }

    #[test]
    fn adds_up_types() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("a/b")).unwrap();
        fs::create_dir_all(d.path().join("c")).unwrap();
        fs::write(d.path().join("a/b/film.MP4"), vec![0; 3 << 20]).unwrap();
        fs::write(d.path().join("a/clip.mkv"), vec![0; 100]).unwrap();
        fs::write(d.path().join("c/film.mp4"), vec![0; 10]).unwrap();
        fs::write(d.path().join("c/none"), vec![0; 7]).unwrap();
        let s = Space::read(d.path(), &|_| true).unwrap();
        let all = s.types(0).unwrap();
        let v = s.view(0).unwrap();
        assert_eq!((all.iter().map(|k| k.size).sum::<u64>(), all.iter().map(|k| k.files).sum::<u32>()), (v.size, v.files));
        assert_eq!((all[0].kind, all[0].size, all[0].files, all[0].types[0].ending.as_str(), all[0].types[0].files), ("video", (3 << 20) + 110, 3, "mp4", 2));
        assert_eq!((all[0].largest.len(), &all[0].largest[0].path), (1, &d.path().join("a").join("b").join("film.MP4")));
        assert_eq!((all[1].kind, all[1].size), ("other", 7));
        let a = s.types(v.rows.iter().find(|r| r.name == "a").unwrap().id).unwrap();
        assert_eq!((a.len(), a[0].size, a[0].types.len()), (1, (3 << 20) + 100, 2), "only what is in that folder");
    }

    #[test]
    fn finds_twins_and_keeps_one() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s);
        fs::create_dir_all(p("sub")).unwrap();
        let mut long = vec![7u8; 200_000];
        fs::write(p("a"), &long).unwrap();
        fs::write(p("sub/b"), &long).unwrap();
        long[199_999] = 8; // the same size and the same beginning
        fs::write(p("c"), &long).unwrap();
        fs::write(p("e1"), "").unwrap();
        fs::write(p("e2"), "").unwrap();
        let g = twins(&[d.path().into()], &|_| true).unwrap();
        assert_eq!((g.len(), g[0].files.len()), (1, 2), "{g:?}");
        let ids: Vec<u32> = g[0].files.iter().map(|f| f.id).collect();
        assert!(spare(&g, &ids).unwrap_err().contains("Keep at least one"));
        assert_eq!(spare(&g, &ids[1..]).unwrap(), [g[0].files[1].path.clone()]);
        fs::write(&g[0].files[0].path, "changed").unwrap();
        assert!(spare(&g, &ids[1..]).is_err(), "the one that would stay is no longer the same");
    }
}
