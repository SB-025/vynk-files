//! Making archives. Nothing that exists is ever replaced. Reading archives is in `packed`.

use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use chrono::{Datelike, Local, TimeZone, Timelike};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

use crate::entry::Entry;
use crate::library::REPARSE;
use crate::listing::list_dir;
use crate::paths::{bad_name, verbatim};

#[derive(Debug, thiserror::Error)]
pub enum ZipError {
    #[error("Cancelled")]
    Cancelled,
    /// It needs a password, or another one.
    #[error("password")]
    Locked,
    #[error("{0}")]
    Refused(String),
}

type Res<T> = Result<T, ZipError>;
/// Told how many bytes of how many are done; answers whether to go on.
pub type Progress<'a> = &'a mut dyn FnMut(u64, u64) -> bool;

fn no(what: impl std::fmt::Display, e: impl std::fmt::Display) -> ZipError {
    ZipError::Refused(format!("{what}: {e}"))
}

/// Packed already: trying again only takes time.
const PACKED: &[&str] = &["zip", "7z", "rar", "gz", "xz", "zst", "jpg", "jpeg", "png", "gif", "webp", "heic", "avif", "mp4", "mkv", "mov", "webm", "avi", "mp3", "m4a", "ogg", "opus", "flac", "docx", "xlsx", "pptx"];

/// The first of "name", "name (2)", ... that `make` can create.
pub(crate) fn unique<T>(dir: &Path, stem: &str, dot: &str, make: impl Fn(&Path) -> io::Result<T>) -> Res<(PathBuf, T)> {
    for n in 1..1000 {
        let path = dir.join(if n == 1 { format!("{stem}{dot}") } else { format!("{stem} ({n}){dot}") });
        match make(&verbatim(&path)) {
            Ok(t) => return Ok((path, t)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(no("Can't write here", e)),
        }
    }
    Err(ZipError::Refused("There are too many files of that name already.".into()))
}

pub(crate) fn create_new(p: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(p)
}

fn copy(from: &mut impl Read, to: &mut impl Write, done: &mut u64, total: u64, progress: Progress) -> Result<(), Option<io::Error>> {
    let mut buf = vec![0; 256 << 10];
    loop {
        let n = from.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        to.write_all(&buf[..n])?;
        *done += n as u64;
        if !progress(*done, total) {
            return Err(None);
        }
    }
}

/// Writes a new file into a folder, under the first free name.
pub fn save_new(dir: &Path, stem: &str, dot: &str, content: &[u8]) -> Res<PathBuf> {
    let (path, mut f) = unique(dir, stem, dot, create_new)?;
    f.write_all(content).map_err(|e| no("The file couldn't be written", e))?;
    Ok(path)
}

/// Each item with the name it is to have beside the others.
pub(crate) fn named(items: &[PathBuf]) -> Vec<(PathBuf, String)> {
    let mut names = std::collections::HashSet::new();
    let mut list = Vec::new();
    for item in items {
        // from search results, two items can have the same name
        let name = item.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut inside = name.clone();
        let mut n = 2;
        while !names.insert(inside.to_lowercase()) {
            inside = format!("{n} {name}");
            n += 1;
        }
        list.push((item.clone(), inside));
    }
    list
}

/// Packs `items` into a new archive beside the first of them; `kind` is one of `KINDS`. Returns its path.
pub fn pack(items: &[PathBuf], kind: &str, progress: Progress) -> Res<PathBuf> {
    let Some(first) = items.first() else { return Err(ZipError::Refused("Nothing is selected.".into())) };
    let dir = first.parent().ok_or_else(|| ZipError::Refused("A whole drive can't be packed.".into()))?;
    let list = named(items);
    let stem = if items.len() == 1 && !first.is_dir() { first.file_stem() } else { first.file_name() }.unwrap_or_default().to_string_lossy();
    let dot = KINDS.iter().find(|k| **k == kind).ok_or_else(|| ZipError::Refused("VynK Files doesn't make this kind of archive.".into()))?;
    let (path, file) = unique(dir, &stem, &format!(".{dot}"), create_new)?;
    let cant = |e: io::Error| no("The archive couldn't be finished", e);
    let to = BufWriter::with_capacity(1 << 20, file);
    let r = match kind {
        "zip" => (|| {
            let mut zip = ZipWriter::new(to);
            write(&mut zip, &list, progress)?;
            zip.finish().map_err(|e| no("The archive couldn't be finished", e))
        })(),
        "7z" => write_7z(to, &list, progress),
        "tar" => write_tar(to, &list, progress),
        "tar.gz" => write_tar(flate2::write::GzEncoder::new(to, flate2::Compression::default()), &list, progress).and_then(|z| z.finish().map_err(cant)),
        _ => zstd::Encoder::new(to, 6).and_then(|mut z| z.multithread(cores()).map(|()| z)).map_err(cant).and_then(|z| write_tar(z, &list, progress)).and_then(|z| z.finish().map_err(cant)),
    };
    let r = r.and_then(|to| to.into_inner().map_err(|e| cant(e.into_error()))?.sync_all().map_err(cant));
    if r.is_err() {
        let _ = std::fs::remove_file(verbatim(&path)); // our own, half made
    }
    r.map(|()| path)
}

/// The archives that can be made, by their endings.
pub const KINDS: [&str; 5] = ["zip", "7z", "tar", "tar.gz", "tar.zst"];

fn cores() -> u32 {
    std::thread::available_parallelism().map_or(2, |n| n.get() as u32).min(16)
}

/// A file that is opened only when its turn comes, and reports what was read of it.
struct Reading<'a, 'b> {
    item: &'a Item,
    file: Option<File>,
    told: &'a std::cell::RefCell<Told<'b>>,
}
struct Told<'b> {
    done: u64,
    total: u64,
    progress: Progress<'b>,
    /// Why it stopped, if it did.
    why: Option<ZipError>,
}
impl Read for Reading<'_, '_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut told = self.told.borrow_mut();
        let r = (|| {
            if self.file.is_none() {
                self.file = Some(File::open(verbatim(&self.item.from))?);
            }
            self.file.as_mut().map_or(Ok(0), |f| f.read(buf))
        })();
        let n = r.map_err(|e| {
            told.why = Some(no(format!("\"{}\" can't be read, so no archive was made", self.item.inside), &e));
            e
        })?;
        told.done += n as u64;
        let (done, total) = (told.done, told.total);
        if !(told.progress)(done, total) {
            told.why = Some(ZipError::Cancelled);
            return Err(io::Error::other("cancelled"));
        }
        if n == 0 {
            self.file = None;
        }
        Ok(n)
    }
}

fn write_7z<W: Write + io::Seek>(to: W, items: &[(PathBuf, String)], progress: Progress) -> Res<W> {
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter, SourceReader, encoder_options::Lzma2Options};
    let all = gather(items, progress)?;
    let total = all.iter().filter_map(|a| a.size).sum();
    let told = std::cell::RefCell::new(Told { done: 0, total, progress, why: None });
    let r = (|| {
        let mut z = ArchiveWriter::new(to)?;
        z.set_content_methods(vec![Lzma2Options::from_level_mt(5, cores(), 32 << 20).into()]);
        let entry = |i: &Item| {
            let mut e = if i.size.is_none() { ArchiveEntry::new_directory(&i.inside) } else { ArchiveEntry::new_file(&i.inside) };
            e.has_last_modified_date = true;
            e.last_modified_date = (((i.modified + 11_644_473_600_000).max(0) as u64) * 10_000).into();
            e.has_stream = i.size.is_some_and(|s| s > 0);
            e
        };
        // small files are packed together: much smaller, and quicker
        let (mut group, mut bytes) = (Vec::new(), 0);
        for i in &all {
            if i.size.is_none_or(|s| s == 0) {
                z.push_archive_entry::<Reading>(entry(i), None)?;
                continue;
            }
            group.push(i);
            bytes += i.size.unwrap_or(0);
            if bytes > 256 << 20 {
                z.push_archive_entries(group.iter().map(|i| entry(i)).collect(), group.drain(..).map(|item| SourceReader::new(Reading { item, file: None, told: &told })).collect())?;
                bytes = 0;
            }
        }
        if !group.is_empty() {
            z.push_archive_entries(group.iter().map(|i| entry(i)).collect(), group.drain(..).map(|item| SourceReader::new(Reading { item, file: None, told: &told })).collect())?;
        }
        Ok::<W, sevenz_rust2::Error>(z.finish()?)
    })();
    r.map_err(|e| told.into_inner().why.unwrap_or_else(|| no("The archive couldn't be made", e)))
}

fn write_tar<W: Write>(to: W, items: &[(PathBuf, String)], progress: Progress) -> Res<W> {
    let all = gather(items, progress)?;
    let total = all.iter().filter_map(|a| a.size).sum();
    let told = std::cell::RefCell::new(Told { done: 0, total, progress, why: None });
    let r = (|| {
        let mut t = tar::Builder::new(to);
        for i in &all {
            let mut h = tar::Header::new_gnu();
            h.set_mtime((i.modified / 1000).max(0) as u64);
            h.set_mode(if i.size.is_none() { 0o755 } else { 0o644 });
            h.set_size(i.size.unwrap_or(0));
            if i.size.is_none() {
                h.set_entry_type(tar::EntryType::Directory);
                t.append_data(&mut h, format!("{}/", i.inside), io::empty())?;
                continue;
            }
            // the size stands before the content, so a file that is being written to is taken as long as it was
            let mut from = Reading { item: i, file: None, told: &told }.take(i.size.unwrap_or(0));
            t.append_data(&mut h, &i.inside, &mut from)?;
            if from.limit() > 0 {
                return Err(io::Error::other(format!("\"{}\" became shorter meanwhile", i.inside)));
            }
        }
        t.into_inner()
    })();
    r.map_err(|e| told.into_inner().why.unwrap_or_else(|| no("The archive couldn't be made", e)))
}

/// A time in milliseconds as zip files keep it.
pub(crate) fn date(millis: i64) -> DateTime {
    let date = Local.timestamp_millis_opt(millis).earliest().and_then(|d| {
        DateTime::from_date_and_time(d.year().try_into().ok()?, d.month() as u8, d.day() as u8, d.hour() as u8, d.minute() as u8, d.second().min(59) as u8).ok()
    });
    date.unwrap_or_default()
}

pub(crate) struct Item {
    pub from: PathBuf,
    /// Its path in the archive.
    pub inside: String,
    /// None for a folder.
    pub size: Option<u64>,
    pub modified: i64,
}

/// Files and folders with everything in them, each under the name it is to have.
pub(crate) fn gather(items: &[(PathBuf, String)], progress: Progress) -> Res<Vec<Item>> {
    let mut all = Vec::new();
    let mut add = |from: PathBuf, inside: String, size: Option<u64>, modified: i64| all.push(Item { from, inside, size, modified });
    for (item, inside) in items {
        let meta = std::fs::symlink_metadata(verbatim(item)).map_err(|e| no(inside, e))?;
        let modified = crate::library::millis(&meta);
        if !meta.is_dir() {
            add(item.clone(), inside.clone(), Some(meta.len()), modified);
            continue;
        }
        let mut folders = vec![(item.clone(), inside.clone(), modified)];
        while let Some((folder, inside, modified)) = folders.pop() {
            let mut found: Vec<Entry> = Vec::new();
            list_dir(&folder, 1024, &|| false, &mut |b| found.extend(b)).map_err(|e| no(&inside, e))?;
            add(folder.clone(), inside.clone(), None, modified);
            for e in found.into_iter().filter(|e| e.attrs & REPARSE == 0 || !e.is_dir()) {
                let (path, to) = (e.path(&folder), format!("{inside}/{}", e.name));
                if e.is_dir() { folders.push((path, to, e.modified)) } else { add(path, to, Some(e.size), e.modified) }
            }
            if !progress(0, 0) {
                return Err(ZipError::Cancelled);
            }
        }
    }
    Ok(all)
}

/// Adds files and folders with everything in them to a zip.
pub(crate) fn write<W: Write + io::Seek>(zip: &mut ZipWriter<W>, items: &[(PathBuf, String)], progress: Progress) -> Res<()> {
    let all = gather(items, progress)?;
    let total = all.iter().filter_map(|a| a.size).sum();
    let mut done = 0;
    for Item { from, inside: name, size, modified } in &all {
        let ext = from.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        let how = if PACKED.contains(&ext.as_str()) { CompressionMethod::Stored } else { CompressionMethod::Deflated };
        let o = SimpleFileOptions::default().compression_method(how).large_file(size.unwrap_or(0) >= 0xF000_0000).last_modified_time(date(*modified));
        if size.is_none() {
            zip.add_directory(name.as_str(), o).map_err(|e| no(name, e))?;
            continue;
        }
        // one that can't be read stops it all: a zip that silently lacks a file is worse than none
        let mut f = File::open(verbatim(from)).map_err(|e| no(format!("\"{name}\" can't be read, so no zip file was made"), e))?;
        zip.start_file(name.as_str(), o).map_err(|e| no(name, e))?;
        copy(&mut f, zip, &mut done, total, progress).map_err(|e| e.map_or(ZipError::Cancelled, |e| no(format!("\"{name}\" couldn't be packed"), e)))?;
    }
    Ok(())
}

/// A name from a zip as a path inside the new folder: no way up, no drive, nothing Windows can't store.
pub(crate) fn inside(name: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in name.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".") {
        if part == ".." {
            return None;
        }
        let mut n: String = part.chars().map(|c| if c < ' ' || r#":*?"<>|"#.contains(c) { '_' } else { c }).collect();
        n.truncate(n.trim_end_matches(['.', ' ']).len());
        if bad_name(&n).is_some() {
            n.insert(0, '_');
        }
        out.push(n);
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packed::unpack;
    use std::fs;

    fn zip_of(path: &Path, files: &[(&str, &str)]) {
        let mut z = ZipWriter::new(File::create(path).unwrap());
        for (n, t) in files {
            z.start_file(*n, SimpleFileOptions::default()).unwrap();
            z.write_all(t.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn there_and_back() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s);
        fs::create_dir_all(p("a/deep")).unwrap();
        fs::create_dir_all(p("a/empty")).unwrap();
        fs::write(p("a/deep/ünï.txt"), "text ".repeat(1000)).unwrap();
        fs::write(p("b.txt"), "b").unwrap();
        let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
        fs::File::options().write(true).open(p("b.txt")).unwrap().set_modified(when).unwrap();
        let mut last = (0, 0);
        let zip = pack(&[p("a"), p("b.txt")], "zip", &mut |a, b| { last = (a, b); true }).unwrap();
        assert_eq!((zip.clone(), last), (p("a.zip"), (5001, 5001)));
        assert_eq!(pack(&[p("a")], "zip", &mut |_, _| true).unwrap(), p("a (2).zip"));
        let out = unpack(&zip, &mut |_, _| true).unwrap();
        assert_eq!(out, p("a (2)"), "beside the folder that is there, not over it");
        assert_eq!(fs::read_to_string(out.join("a/deep/ünï.txt")).unwrap().len(), 5000);
        assert!(out.join("a/empty").is_dir());
        assert_eq!(fs::metadata(out.join("b.txt")).unwrap().modified().unwrap(), when);
        // a single folder in it is not put in another one
        assert!(unpack(&p("a (2).zip"), &mut |_, _| true).unwrap().join("deep").is_dir());
        assert!(matches!(pack(&[p("a")], "zip", &mut |_, _| false), Err(ZipError::Cancelled)) && !p("a (3).zip").exists());
        assert!(matches!(unpack(&zip, &mut |_, _| false), Err(ZipError::Cancelled)) && !p("a (4)").exists());
    }

    #[test]
    fn makes_every_kind() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s);
        fs::create_dir_all(p("a/deep/empty")).unwrap();
        fs::write(p("a/deep/ünï.txt"), "text ".repeat(50_000)).unwrap();
        let noise: Vec<u8> = (0..3_000_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        fs::write(p("a/noise.bin"), &noise).unwrap();
        fs::write(p("a/zero"), "").unwrap();
        fs::write(p("b.txt"), "b").unwrap();
        for kind in KINDS {
            let made = pack(&[p("a"), p("b.txt")], kind, &mut |_, _| true).unwrap_or_else(|e| panic!("{kind}: {e}"));
            assert_eq!(made, p(&format!("a.{kind}")));
            let out = unpack(&made, &mut |_, _| true).unwrap_or_else(|e| panic!("{kind}: {e}"));
            assert_eq!(fs::read_to_string(out.join("a/deep/ünï.txt")).unwrap().len(), 250_000, "{kind}");
            assert!(fs::read(out.join("a/noise.bin")).unwrap() == noise && out.join("a/deep/empty").is_dir() && fs::read(out.join("a/zero")).unwrap().is_empty());
            // Windows itself can read it too
            let listed = std::process::Command::new(r"C:\Windows\System32\tar.exe").arg("-tf").arg(&made).output().unwrap();
            assert!(listed.status.success() && String::from_utf8_lossy(&listed.stdout).contains("a/noise.bin"), "{kind}");
            fs::remove_file(&made).unwrap();
            assert!(matches!(pack(&[p("a")], kind, &mut |done, _| done == 0), Err(ZipError::Cancelled)), "{kind}");
            assert!(!made.exists());
        }
    }

    #[test]
    fn harmful_names() {
        let d = tempfile::tempdir().unwrap();
        let z = d.path().join("x.zip");
        zip_of(&z, &[("ok.txt", "1"), ("../../evil.txt", "2")]);
        let r = unpack(&z, &mut |_, _| true);
        assert!(!d.path().join("evil.txt").exists() && !d.path().parent().unwrap().join("evil.txt").exists());
        assert!(r.is_err() && !d.path().join("x").exists());
        zip_of(&z, &[("CON.txt", "1"), ("a:b.txt", "2"), ("Same.txt", "3"), ("same.txt", "4")]);
        let out = unpack(&z, &mut |_, _| true).unwrap();
        let mut names: Vec<String> = fs::read_dir(out).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names, ["Same.txt", "_CON.txt", "a_b.txt", "same (2).txt"]);
        fs::write(&z, "nonsense").unwrap();
        assert!(unpack(&z, &mut |_, _| true).is_err());
    }
}
