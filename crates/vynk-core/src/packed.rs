//! Looking into archives as if they were folders: zip, 7z, rar and tar. They are only read, never changed.
//! `C:\a\b.zip\docs` is the folder `docs` in `b.zip`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime};

use chrono::{Local, NaiveDate, TimeZone};
use parking_lot::Mutex;

use crate::ask::Ask;
use crate::archive::{Progress, ZipError, create_new, inside, unique};
use crate::entry::{DIRECTORY, Entry};
use crate::library::{free, millis};
use crate::paths::verbatim;
use crate::places;
use crate::view::natural_cmp;

const ENDINGS: [&str; 8] = [".zip", ".7z", ".rar", ".tar", ".tar.gz", ".tgz", ".tar.zst", ".tzst"];

type Res<T> = Result<T, ZipError>;

fn no(why: impl Into<String>) -> ZipError {
    ZipError::Refused(why.into())
}

pub fn is_archive(name: &str) -> bool {
    let n = name.to_lowercase();
    ENDINGS.iter().any(|e| n.len() > e.len() && n.ends_with(e))
}

/// The archive a path leads into, and the path in it. None for ordinary paths.
pub fn split(path: &Path) -> Option<(PathBuf, PathBuf)> {
    // names are looked at first, so ordinary folders cost nothing
    let at = path.ancestors().filter(|a| a.file_name().is_some_and(|n| is_archive(&n.to_string_lossy()))).filter(|a| std::fs::metadata(verbatim(a)).is_ok_and(|m| m.is_file())).last()?;
    Some((at.into(), path.strip_prefix(at).ok()?.into()))
}

/// Whether the path is of something inside an archive.
pub fn within(path: &Path) -> bool {
    split(path).is_some_and(|(_, inside)| !inside.as_os_str().is_empty())
}

fn when(t: Option<SystemTime>) -> i64 {
    // no date at all shows as none
    t.map_or(i64::MIN / 2, |t| t.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64))
}

struct Member {
    /// In the archive, cleaned: fit for a disk, and never leading out of the folder it is put in.
    path: PathBuf,
    dir: bool,
    size: u64,
    modified: Option<SystemTime>,
}

#[derive(PartialEq, Clone, Copy)]
pub(crate) struct Stamp(pub u64, pub i64);

/// An archive whose list of contents was read.
pub struct Packed {
    file: PathBuf,
    stamp: Stamp,
    members: Vec<Member>,
    /// The member's name in the archive, for each of `members`.
    names: Vec<String>,
    password: Option<String>,
    secret: bool,
    /// It holds links, which are neither shown nor taken out.
    pub(crate) links: bool,
}

/// The archives looked into last, and the passwords given, for as long as the program runs.
static OPEN: Mutex<Vec<Arc<Packed>>> = Mutex::new(Vec::new());
static PASSWORDS: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());

pub(crate) fn stamp(file: &Path) -> Res<Stamp> {
    let m = std::fs::metadata(verbatim(file)).map_err(|_| no("This archive doesn't exist any more, or was moved."))?;
    Ok(Stamp(m.len(), millis(&m)))
}

fn translate(e: rarchive::Error) -> ZipError {
    use rarchive::Error as E;
    match e {
        E::NeedPassword | E::BadPassword => ZipError::Locked,
        E::NotArchive => no("This file isn't an archive, or it is damaged."),
        E::OldFormat | E::Unsupported(_) => no("This archive uses a kind of packing VynK Files can't read. Try the program it was made with."),
        E::Corrupt(_) | E::BadChecksum(_) => no("This archive is damaged, or a part of it is missing."),
        E::Io(e) => no(format!("This archive can't be read: {e}")),
    }
}

fn damaged(e: io::Error) -> ZipError {
    no(format!("This archive can't be read, or is damaged: {e}"))
}

fn is_tar(file: &Path) -> bool {
    let n = file.to_string_lossy().to_lowercase();
    [".tar", ".tar.gz", ".tgz", ".tar.zst", ".tzst"].iter().any(|e| n.ends_with(e))
}

/// Reads until a moment, and fails from then on.
struct Until<R>(R, Option<Instant>);
impl<R: Read> Read for Until<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.1.is_some_and(|t| Instant::now() > t) { Err(io::ErrorKind::TimedOut.into()) } else { self.0.read(buf) }
    }
}

fn tar(file: &Path, until: Option<Instant>) -> Res<tar::Archive<Box<dyn Read>>> {
    let f = BufReader::with_capacity(256 << 10, Until(File::open(verbatim(file)).map_err(damaged)?, until));
    let n = file.to_string_lossy().to_lowercase();
    Ok(tar::Archive::new(if n.ends_with("gz") {
        Box::new(flate2::read::MultiGzDecoder::new(f))
    } else if n.ends_with("zst") {
        Box::new(zstd::Decoder::new(f).map_err(damaged)?)
    } else {
        Box::new(f)
    }))
}

/// The date of a zip: two halves of 16 bits, in the time of the PC it was made on.
fn dos(t: u32) -> Option<SystemTime> {
    let (d, t) = (t >> 16, t & 0xFFFF);
    let day = NaiveDate::from_ymd_opt(1980 + (d >> 9) as i32, d >> 5 & 15, d & 31)?;
    Some(Local.from_local_datetime(&day.and_hms_opt(t >> 11, t >> 5 & 63, (t & 31) * 2)?).earliest()?.into())
}

/// Reads through a new archive without keeping it in mind.
pub(crate) fn check(file: &Path) -> Res<()> {
    let r = open(file).map(|_| ());
    OPEN.lock().retain(|o| o.file != file);
    // a new one keeps the password of the old
    if matches!(r, Err(ZipError::Locked)) { Ok(()) } else { r }
}

/// Reads what is in an archive, or remembers it. Asks for a password with [`ZipError::Locked`] when even the names are secret.
pub fn open(file: &Path) -> Res<Arc<Packed>> {
    read(file, None).map(|r| r.0)
}

/// What is in an archive, for a quick look. A packed tar has to be read from start to end: after `time` it is
/// what was found until then, and true.
pub fn glance(file: &Path, time: Duration) -> Res<(Arc<Packed>, bool)> {
    read(file, Some(Instant::now() + time))
}

fn read(file: &Path, until: Option<Instant>) -> Res<(Arc<Packed>, bool)> {
    let stamp = stamp(file)?;
    let password = PASSWORDS.lock().iter().find(|(p, _)| p == file).map(|(_, w)| w.clone());
    if let Some(p) = OPEN.lock().iter().find(|p| p.file == file && p.stamp == stamp && p.password == password) {
        return Ok((p.clone(), false));
    }
    let mut cut = false;
    let (mut members, mut names, mut secret) = (Vec::new(), Vec::new(), false);
    let mut links = false;
    let mut add = |name: String, dir: bool, size: u64, modified: Option<SystemTime>| {
        let path = inside(&name).ok_or_else(|| no("This archive holds paths that lead outside its folder, so it wasn't opened. It may be harmful."))?;
        members.push(Member { path, dir, size, modified });
        names.push(name);
        Ok::<(), ZipError>(())
    };
    if is_tar(file) {
        for e in tar(file, until)?.entries().map_err(damaged)? {
            if until.is_some_and(|t| Instant::now() > t) {
                cut = true;
                break;
            }
            let e = e.map_err(damaged)?;
            let kind = e.header().entry_type();
            let name = String::from_utf8_lossy(&e.path_bytes()).into_owned();
            // links could lead anywhere
            links |= kind.is_symlink() || kind.is_hard_link();
            if (kind.is_file() || kind.is_dir()) && !matches!(name.as_str(), "." | "./") {
                let at = e.header().mtime().ok().map(|s| SystemTime::UNIX_EPOCH + Duration::from_secs(s.min(1 << 40)));
                add(name, kind.is_dir(), e.size(), at)?;
            }
        }
    } else {
        let a = rarchive::Archive::open_with_password(verbatim(file), password.as_deref()).map_err(translate)?;
        secret = a.needs_password();
        links = a.entries().iter().any(|e| e.is_link);
        for e in a.entries().iter().filter(|e| !e.is_link) {
            add(e.name.clone(), e.is_dir, e.size, e.mtime.or_else(|| e.dos_time.and_then(dos)))?;
        }
    }
    let p = Arc::new(Packed { file: file.into(), stamp, members, names, password, secret, links });
    if cut {
        return Ok((p, true));
    }
    let mut open = OPEN.lock();
    open.retain(|o| o.file != file);
    open.push(p.clone());
    if open.len() > 8 {
        open.remove(0);
    }
    Ok((p, false))
}

/// Tries a password and keeps it when it is the right one.
pub fn unlock(file: &Path, password: &str) -> Res<()> {
    let a = rarchive::Archive::open_with_password(verbatim(file), Some(password)).map_err(translate)?;
    a.verify_password().map_err(|e| match e {
        // a wrong password makes nonsense of the data
        rarchive::Error::Corrupt(_) | rarchive::Error::BadChecksum(_) => ZipError::Locked,
        e => translate(e),
    })?;
    let mut all = PASSWORDS.lock();
    all.retain(|(p, _)| p != file);
    all.push((file.into(), password.into()));
    Ok(())
}

/// A line of everything that is in an archive.
pub struct Leaf {
    pub name: String,
    pub deep: usize,
    pub dir: bool,
    pub size: u64,
}

impl Packed {
    /// Everything in it, each folder followed by what is in it; not more than `most` lines.
    pub fn tree(&self, most: usize) -> Vec<Leaf> {
        #[derive(Default)]
        struct Node {
            name: String,
            dir: bool,
            size: u64,
            within: Vec<usize>,
        }
        let mut all = vec![Node::default()];
        let mut known = HashMap::<(usize, String), usize>::new();
        for m in &self.members {
            let mut at = 0;
            let mut parts = m.path.components().peekable();
            while let Some(p) = parts.next() {
                let name = p.as_os_str().to_string_lossy().into_owned();
                let next = *known.entry((at, name.to_lowercase())).or_insert_with(|| {
                    all.push(Node { name, ..Default::default() });
                    let n = all.len() - 1;
                    all[at].within.push(n);
                    n
                });
                at = next;
                if parts.peek().is_some() || m.dir {
                    all[at].dir = true;
                } else {
                    all[at].size = m.size;
                }
            }
        }
        let (mut out, mut left) = (Vec::new(), vec![(0usize, 0usize)]);
        while let Some((i, deep)) = left.pop() {
            if i > 0 {
                if out.len() == most {
                    break;
                }
                out.push(Leaf { name: std::mem::take(&mut all[i].name), deep: deep - 1, dir: all[i].dir, size: all[i].size });
            }
            let mut within = std::mem::take(&mut all[i].within);
            within.sort_by(|a, b| all[*b].dir.cmp(&all[*a].dir).then_with(|| natural_cmp(&all[*a].name, &all[*b].name)));
            left.extend(within.into_iter().rev().map(|n| (n, deep + 1)));
        }
        out
    }
    /// How many files are in it, and their size when unpacked.
    pub fn sum(&self) -> (usize, u64) {
        self.members.iter().filter(|m| !m.dir).fold((0, 0), |(n, size), m| (n + 1, size.saturating_add(m.size)))
    }

    /// Whether something in it is protected by a password.
    pub fn secret(&self) -> bool {
        self.secret || self.password.is_some()
    }

    /// What is in the folder `dir` of the archive. None when there is no such folder.
    pub fn list(&self, dir: &Path) -> Option<Vec<Entry>> {
        let (mut out, mut at) = (Vec::<Entry>::new(), HashMap::<String, usize>::new());
        let mut there = dir.as_os_str().is_empty();
        for m in &self.members {
            let Ok(rest) = m.path.strip_prefix(dir) else { continue };
            there |= !rest.as_os_str().is_empty() || m.dir;
            let mut parts = rest.components();
            let Some(first) = parts.next() else { continue };
            // a folder may only show in the paths of what is in it
            let deeper = parts.next().is_some();
            let name = first.as_os_str().to_string_lossy().into_owned();
            let folder = deeper || m.dir;
            let modified = if deeper { None } else { m.modified };
            let modified = when(modified);
            let i = *at.entry(name.to_lowercase()).or_insert_with(|| {
                out.push(Entry { id: 0, name, raw: None, size: 0, modified, attrs: 0, folder: None, rank: 0, note: None });
                out.len() - 1
            });
            if folder {
                out[i].attrs |= DIRECTORY;
            } else {
                out[i].size = m.size;
            }
            out[i].modified = out[i].modified.max(modified);
        }
        there.then_some(out)
    }

    /// Members in the folder `dir` and below that fit `query`.
    pub fn find(&self, dir: &Path, query: &Ask) -> Vec<Entry> {
        let mut out = Vec::new();
        for m in self.members.iter().filter(|m| m.path.starts_with(dir) && m.path != dir) {
            let name = m.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let mut e = Entry { id: 0, name, raw: None, size: m.size, modified: when(m.modified), attrs: if m.dir { DIRECTORY } else { 0 }, folder: None, rank: 0, note: None };
            if let Some(rank) = query.rank(&e) {
                e.rank = rank;
                e.folder = Some(Arc::new(match m.path.parent() {
                    Some(p) if !p.as_os_str().is_empty() => self.file.join(p),
                    _ => self.file.clone(),
                }));
                out.push(e);
            }
        }
        out
    }

    /// Takes `items` (paths in the archive; an empty one is everything) out into the folder `to`, which has to be new and empty.
    /// Answers with where each one is now.
    pub fn take_out(&self, items: &[PathBuf], to: &Path, progress: Progress) -> Res<Vec<PathBuf>> {
        let mut wanted: Vec<Option<PathBuf>> = Vec::with_capacity(self.members.len());
        let mut total = 0u64;
        for m in &self.members {
            let part = items.iter().find_map(|i| {
                let above = i.parent().unwrap_or(Path::new(""));
                m.path.starts_with(i).then(|| m.path.strip_prefix(above).unwrap_or(&m.path).to_path_buf())
            });
            if part.is_some() {
                total = total.saturating_add(m.size);
            }
            wanted.push(part);
        }
        if wanted.iter().all(Option::is_none) {
            return Err(no("That isn't in the archive any more."));
        }
        if total.saturating_add(200 << 20) > free(to) {
            return Err(no("There isn't enough free space to unpack this."));
        }
        // where the archive came from, so Windows goes on warning about programs from the internet
        let mark = std::fs::read(zone(&self.file)).ok();
        let mut w = Writer { me: self, to, wanted: &wanted, order: HashMap::new(), left: 0, now: None, mark, done: 0, total, progress, cancelled: false, failed: None };
        for (i, m) in self.members.iter().enumerate() {
            let Some(part) = &wanted[i] else { continue };
            if m.dir {
                std::fs::create_dir_all(verbatim(&to.join(part))).map_err(|e| no(format!("Can't write here: {e}")))?;
            } else {
                w.order.entry(&self.names[i]).or_default().push_back(i);
                w.left += 1;
            }
        }
        if w.left > 0 {
            let r = if is_tar(&self.file) { w.from_tar() } else { w.from_rest() };
            if w.cancelled {
                return Err(ZipError::Cancelled);
            }
            if let Some(why) = w.failed.take() {
                return Err(no(why));
            }
            // it is stopped on purpose once it has everything
            if w.left > 0 {
                r?;
                return Err(no("This archive is damaged: not everything in it could be unpacked."));
            }
        }
        Ok(items.iter().map(|i| i.file_name().map_or(to.to_path_buf(), |n| to.join(n))).collect())
    }
}

fn zone(p: &Path) -> PathBuf {
    let mut s = verbatim(p).into_os_string();
    s.push(":Zone.Identifier");
    s.into()
}

struct Writer<'a> {
    me: &'a Packed,
    to: &'a Path,
    wanted: &'a [Option<PathBuf>],
    /// The wanted members of each name, in their order.
    order: HashMap<&'a str, VecDeque<usize>>,
    left: usize,
    now: Option<(usize, PathBuf, File, u64)>,
    mark: Option<Vec<u8>>,
    done: u64,
    total: u64,
    progress: Progress<'a>,
    cancelled: bool,
    failed: Option<String>,
}

fn stop() -> io::Error {
    io::Error::other("stopped")
}

impl Writer<'_> {
    fn begin(&mut self, name: &str) -> io::Result<bool> {
        if self.left == 0 {
            return Err(stop());
        }
        let Some(i) = self.order.get_mut(name).and_then(VecDeque::pop_front) else { return Ok(false) };
        let to = self.to.join(self.wanted[i].as_deref().unwrap_or(Path::new("")));
        let parent = to.parent().unwrap_or(self.to);
        let (stem, dot) = (to.file_stem().unwrap_or_default().to_string_lossy(), to.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default());
        // two names can be the same to Windows
        let made = std::fs::create_dir_all(verbatim(parent)).map_err(|e| no(e.to_string())).and_then(|_| unique(parent, &stem, &dot, create_new));
        match made {
            Ok((path, file)) => self.now = Some((i, path, file, 0)),
            Err(e) => {
                self.failed = Some(format!("\"{stem}{dot}\" couldn't be unpacked. {e}"));
                return Err(stop());
            }
        }
        Ok(true)
    }

    fn data(&mut self, bytes: &[u8]) -> io::Result<()> {
        if let Some((i, path, file, len)) = &mut self.now {
            *len += bytes.len() as u64;
            // no more than it said: sizes can be made up to fill the drive
            if *len > self.me.members[*i].size {
                self.failed = Some("This archive is damaged: a file in it is larger than it says.".into());
                return Err(stop());
            }
            if let Err(e) = file.write_all(bytes) {
                self.failed = Some(format!("\"{}\" couldn't be unpacked: {e}", path.file_name().unwrap_or_default().to_string_lossy()));
                return Err(stop());
            }
            self.done += bytes.len() as u64;
        }
        if !(self.progress)(self.done, self.total) {
            self.cancelled = true;
            return Err(stop());
        }
        Ok(())
    }

    fn end(&mut self) {
        let Some((i, path, file, _)) = self.now.take() else { return };
        if let Some(t) = self.me.members[i].modified {
            let _ = file.set_modified(t);
        }
        drop(file);
        if let Some(m) = &self.mark {
            let _ = std::fs::write(zone(&path), m);
        }
        self.left -= 1;
    }

    fn from_rest(&mut self) -> Res<()> {
        let me = self.me;
        let a = rarchive::Archive::open_with_password(verbatim(&me.file), me.password.as_deref()).map_err(translate)?;
        let secret: HashSet<&str> = a.entries().iter().filter(|e| e.encrypted).map(|e| e.name.as_str()).collect();
        if me.password.is_none() && self.order.keys().any(|n| secret.contains(n)) {
            return Err(ZipError::Locked);
        }
        a.extract(self).map_err(|e| {
            use rarchive::Error as E;
            // some old kinds of zip can only tell a wrong password by the nonsense that comes out
            if me.password.is_some() && !secret.is_empty() && matches!(e, E::BadPassword | E::Corrupt(_) | E::BadChecksum(_)) {
                PASSWORDS.lock().retain(|(p, _)| *p != me.file);
                return ZipError::Locked;
            }
            translate(e)
        })
    }

    fn from_tar(&mut self) -> Res<()> {
        let me = self.me;
        let mut buf = vec![0; 256 << 10];
        for e in tar(&me.file, None)?.entries().map_err(damaged)? {
            let mut e = e.map_err(damaged)?;
            let name = String::from_utf8_lossy(&e.path_bytes()).into_owned();
            if !e.header().entry_type().is_file() || !self.begin(&name).map_err(damaged)? {
                self.data(&[]).map_err(damaged)?;
                continue;
            }
            loop {
                let n = e.read(&mut buf).map_err(damaged)?;
                if n == 0 {
                    break;
                }
                self.data(&buf[..n]).map_err(damaged)?;
            }
            self.end();
        }
        Ok(())
    }
}

impl rarchive::Sink for Writer<'_> {
    fn begin(&mut self, e: &rarchive::Entry) -> io::Result<bool> {
        if e.is_dir || e.is_link { Ok(false) } else { Writer::begin(self, &e.name) }
    }
    fn data(&mut self, bytes: &[u8]) -> io::Result<()> {
        Writer::data(self, bytes)
    }
    fn end(&mut self, _: &rarchive::Entry) -> io::Result<()> {
        Writer::end(self);
        Ok(())
    }
}

/// Unpacks an archive into a new folder beside it. Returns the folder.
pub fn unpack(path: &Path, progress: Progress) -> Res<PathBuf> {
    let dir = path.parent().unwrap_or(Path::new(""));
    let p = open(path)?;
    // when everything is in one folder already, that folder is made, not a folder in a folder
    let tops: HashSet<PathBuf> = p.members.iter().filter_map(|m| m.path.components().next()).map(|c| c.as_os_str().into()).collect();
    let top = tops.iter().next().filter(|t| tops.len() == 1 && p.members.iter().all(|m| m.dir || m.path != **t));
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let stem = ENDINGS.iter().rev().find(|e| name.to_lowercase().ends_with(*e)).map_or(name.as_str(), |e| &name[..name.len() - e.len()]);
    let stem = top.map_or(stem.into(), |t| t.to_string_lossy());
    let (folder, ()) = unique(dir, &stem, "", |p| std::fs::create_dir(p))?;
    let r = if p.members.is_empty() {
        Ok(Vec::new())
    } else if let Some(t) = top {
        // it is taken out into our own folder first, and what is in it then moved up
        p.take_out(std::slice::from_ref(t), &folder, progress).and_then(|_| {
            let aside = folder.join(t);
            let hold = unique(&folder, "vynk", ".tmp", |h| std::fs::rename(verbatim(&aside), h)).map(|h| h.0)?;
            let up = || -> io::Result<()> {
                for e in std::fs::read_dir(verbatim(&hold))? {
                    let e = e?;
                    std::fs::rename(e.path(), verbatim(&folder).join(e.file_name()))?;
                }
                std::fs::remove_dir(verbatim(&hold))
            };
            up().map_err(|e| no(format!("Can't write here: {e}")))?;
            Ok(Vec::new())
        })
    } else {
        p.take_out(&[PathBuf::new()], &folder, progress)
    };
    if r.is_err() {
        let _ = std::fs::remove_dir_all(verbatim(&folder)); // made by us just now, with only our files in it
    }
    r.map(|_| folder)
}

/// Where files are kept that were opened or copied out of an archive.
fn room() -> PathBuf {
    places::practice().map_or_else(|| std::env::temp_dir().join("VynK Files"), |p| p.join("data").join("unpacked"))
}

/// Whether a file lies among the copies we made, which are removed some days later.
pub fn is_ours(p: &Path) -> bool {
    p.starts_with(room())
}

/// A new, empty folder of our own for passing use.
pub(crate) fn new_room() -> Res<PathBuf> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let to = room().join(format!("{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    // left by a program that had the same number
    let _ = std::fs::remove_dir_all(&to);
    std::fs::create_dir_all(&to).map_err(|e| no(format!("Can't write here: {e}")))?;
    Ok(to)
}

/// Removes what was taken out days ago.
pub fn tidy() {
    let old = |e: &std::fs::DirEntry| e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|d| d > Duration::from_secs(3 * 86400)));
    for e in std::fs::read_dir(room()).into_iter().flatten().flatten().filter(old) {
        let _ = std::fs::remove_dir_all(e.path());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::away::borrow;
    use std::fs;
    use std::process::Command;

    fn names(p: &Packed, dir: &str) -> Vec<(String, bool, u64)> {
        let mut n: Vec<_> = p.list(Path::new(dir)).unwrap().into_iter().map(|e| (e.name.clone(), e.is_dir(), e.size)).collect();
        n.sort();
        n
    }

    /// Made with other programs, as those that people get are.
    #[test]
    fn looks_into_every_kind() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s);
        fs::create_dir_all(p("top/deep")).unwrap();
        fs::write(p("top/deep/ünï.txt"), "text ".repeat(1000)).unwrap();
        fs::write(p("top/b.txt"), "b").unwrap();
        let bsdtar = Path::new(r"C:\Windows\System32\tar.exe");
        let rar = Path::new(r"C:\Program Files\WinRAR\Rar.exe");
        let mut made = Vec::new();
        for name in ["a.zip", "a.7z", "a.tar", "a.tar.gz", "a.tar.zst"] {
            let done = Command::new(bsdtar).current_dir(d.path()).args(["-a", "-c", "-f", name, "top"]).output();
            if done.is_ok_and(|o| o.status.success()) {
                made.push(name);
            }
        }
        if rar.exists() {
            assert!(Command::new(rar).current_dir(d.path()).args(["a", "-r", "-idq", "a.rar", "top"]).status().unwrap().success());
            assert!(Command::new(rar).current_dir(d.path()).args(["a", "-r", "-idq", "-hpsecret", "locked.rar", "top"]).status().unwrap().success());
            made.push("a.rar");
            assert!(matches!(open(&p("locked.rar")), Err(ZipError::Locked)));
            assert!(matches!(unlock(&p("locked.rar"), "wrong"), Err(ZipError::Locked)));
            unlock(&p("locked.rar"), "secret").unwrap();
            assert_eq!(names(&open(&p("locked.rar")).unwrap(), "top").len(), 2);
        }
        println!("{made:?}");
        assert!(made.len() >= 3, "{made:?}");
        for name in made {
            let (file, dir) = split(&p(name).join("top").join("deep")).unwrap();
            assert_eq!((&file, dir), (&p(name), PathBuf::from("top").join("deep")));
            let a = open(&file).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(names(&a, ""), [("top".into(), true, 0)], "{name}");
            assert_eq!(names(&a, "top"), [("b.txt".into(), false, 1), ("deep".into(), true, 0)], "{name}");
            assert!(a.list(Path::new("nowhere")).is_none());
            // one file, then a folder
            let out = borrow(&[file.join("top").join("deep").join("ünï.txt")], &mut |_, _| true).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(fs::read_to_string(&out[0]).unwrap().len(), 5000, "{name}");
            fs::remove_dir_all(out[0].parent().unwrap()).unwrap();
            let out = borrow(&[file.join("top").join("deep"), file.join("top").join("b.txt")], &mut |_, _| true).unwrap();
            assert!(out[0].join("ünï.txt").is_file() && out[1].is_file(), "{name}: {out:?}");
            fs::remove_dir_all(out[0].parent().unwrap()).unwrap();
            let whole = unpack(&file, &mut |_, _| true).unwrap();
            assert!(whole.join("deep").join("ünï.txt").is_file() && whole.join("b.txt").is_file(), "{name}");
            assert_eq!(fs::read_dir(&whole).unwrap().count(), 2);
        }
        assert!(split(&p("top")).is_none());
    }

    #[test]
    fn shows_all_of_it() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s);
        fs::create_dir_all(p("top/deep")).unwrap();
        fs::create_dir_all(p("top/none")).unwrap();
        for (n, size) in [("top/deep/10.txt", 10), ("top/deep/9.txt", 9), ("top/a.txt", 1), ("z.txt", 2)] {
            fs::write(p(n), "x".repeat(size)).unwrap();
        }
        for name in ["a.zip", "a.tar.gz"] {
            assert!(Command::new(r"C:\Windows\System32\tar.exe").current_dir(d.path()).args(["-a", "-c", "-f", name, "z.txt", "top"]).status().unwrap().success());
            // no time at all: nothing is found, and nothing is remembered
            let (none, cut) = glance(&p(name), Duration::ZERO).map_or((0, true), |(a, c)| (a.sum().0, c));
            assert!(name == "a.zip" || (none, cut) == (0, true));
            let (a, cut) = glance(&p(name), Duration::from_secs(20)).unwrap();
            assert!(!cut);
            let seen: Vec<_> = a.tree(99).iter().map(|l| format!("{}{}{} {}", " ".repeat(l.deep), l.name, if l.dir { "/" } else { "" }, l.size)).collect();
            assert_eq!(seen, ["top/ 0", " deep/ 0", "  9.txt 9", "  10.txt 10", " none/ 0", " a.txt 1", "z.txt 2"]);
            assert_eq!(a.sum(), (4, 22));
            assert_eq!(a.tree(2).len(), 2);
        }
    }

    #[test]
    fn refuses_nonsense() {
        let d = tempfile::tempdir().unwrap();
        for n in ["x.zip", "x.7z", "x.rar", "x.tar.gz"] {
            fs::write(d.path().join(n), "nonsense ".repeat(300)).unwrap();
            assert!(open(&d.path().join(n)).is_err(), "{n}");
        }
    }
}
