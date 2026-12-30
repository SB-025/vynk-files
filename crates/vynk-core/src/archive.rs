//! Making and unpacking zip files. Nothing that exists is ever replaced, and nothing lands outside the new folder.

use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use chrono::{Datelike, Local, NaiveDate, TimeZone, Timelike};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

use crate::entry::Entry;
use crate::library::{REPARSE, free};
use crate::listing::list_dir;
use crate::paths::{bad_name, verbatim};

#[derive(Debug, thiserror::Error)]
pub enum ZipError {
    #[error("Cancelled")]
    Cancelled,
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
fn unique<T>(dir: &Path, stem: &str, dot: &str, make: impl Fn(&Path) -> io::Result<T>) -> Res<(PathBuf, T)> {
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

fn create_new(p: &Path) -> io::Result<File> {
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

/// Packs `items` into a new zip file beside the first of them. Returns its path.
pub fn pack(items: &[PathBuf], progress: Progress) -> Res<PathBuf> {
    let Some(first) = items.first() else { return Err(ZipError::Refused("Nothing is selected.".into())) };
    let dir = first.parent().ok_or_else(|| ZipError::Refused("A whole drive can't be packed.".into()))?;
    // path on the disk, path in the zip, size (None for a folder), date
    let mut all: Vec<(PathBuf, String, Option<u64>, i64)> = Vec::new();
    let mut names = std::collections::HashSet::new();
    for item in items {
        let name = item.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let meta = std::fs::symlink_metadata(verbatim(item)).map_err(|e| no(&name, e))?;
        // from search results, two items can have the same name
        let mut inside = name.clone();
        let mut n = 2;
        while !names.insert(inside.to_lowercase()) {
            inside = format!("{n} {name}");
            n += 1;
        }
        let modified = crate::library::millis(&meta);
        if !meta.is_dir() {
            all.push((item.clone(), inside, Some(meta.len()), modified));
            continue;
        }
        let mut folders = vec![(item.clone(), inside, modified)];
        while let Some((folder, inside, modified)) = folders.pop() {
            let mut found: Vec<Entry> = Vec::new();
            list_dir(&folder, 1024, &|| false, &mut |b| found.extend(b)).map_err(|e| no(&inside, e))?;
            all.push((folder.clone(), inside.clone(), None, modified));
            for e in found.into_iter().filter(|e| e.attrs & REPARSE == 0 || !e.is_dir()) {
                let (path, to) = (e.path(&folder), format!("{inside}/{}", e.name));
                if e.is_dir() { folders.push((path, to, e.modified)) } else { all.push((path, to, Some(e.size), e.modified)) }
            }
            if !progress(0, 0) {
                return Err(ZipError::Cancelled);
            }
        }
    }
    let total = all.iter().filter_map(|a| a.2).sum();
    let stem = if items.len() == 1 && all[0].2.is_some() { first.file_stem() } else { first.file_name() }.unwrap_or_default().to_string_lossy();
    let (path, file) = unique(dir, &stem, ".zip", create_new)?;
    let write = || -> Res<()> {
        let mut zip = ZipWriter::new(BufWriter::new(file));
        let mut done = 0;
        for (from, name, size, modified) in &all {
            let date = Local.timestamp_millis_opt(*modified).earliest().and_then(|d| {
                DateTime::from_date_and_time(d.year().try_into().ok()?, d.month() as u8, d.day() as u8, d.hour() as u8, d.minute() as u8, d.second().min(59) as u8).ok()
            });
            let ext = from.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
            let how = if PACKED.contains(&ext.as_str()) { CompressionMethod::Stored } else { CompressionMethod::Deflated };
            let o = SimpleFileOptions::default().compression_method(how).large_file(size.unwrap_or(0) >= 0xF000_0000).last_modified_time(date.unwrap_or_default());
            if size.is_none() {
                zip.add_directory(name.as_str(), o).map_err(|e| no(name, e))?;
                continue;
            }
            // one that can't be read stops it all: a zip that silently lacks a file is worse than none
            let mut f = File::open(verbatim(from)).map_err(|e| no(format!("\"{name}\" can't be read, so no zip file was made"), e))?;
            zip.start_file(name.as_str(), o).map_err(|e| no(name, e))?;
            copy(&mut f, &mut zip, &mut done, total, progress).map_err(|e| e.map_or(ZipError::Cancelled, |e| no(format!("\"{name}\" couldn't be packed"), e)))?;
        }
        let file = zip.finish().map_err(|e| no("The zip file couldn't be finished", e))?;
        file.into_inner().map_err(|e| no("The zip file couldn't be finished", e))?.sync_all().map_err(|e| no("The zip file couldn't be finished", e))
    };
    let r = write();
    if r.is_err() {
        let _ = std::fs::remove_file(verbatim(&path)); // our own, half made
    }
    r.map(|()| path)
}

fn unzip_error(e: zip::result::ZipError) -> ZipError {
    let text = e.to_string();
    if text.to_lowercase().contains("password") {
        return ZipError::Refused("This zip file has a password, which VynK Files can't open yet. Use More options, then Extract All.".into());
    }
    no("This zip file can't be read", text)
}

/// A name from a zip as a path inside the new folder: no way up, no drive, nothing Windows can't store.
fn inside(name: &str) -> Option<PathBuf> {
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

/// Unpacks a zip file into a new folder beside it. Returns the folder.
pub fn unpack(path: &Path, progress: Progress) -> Res<PathBuf> {
    let dir = path.parent().unwrap_or(Path::new(""));
    let mut zip = ZipArchive::new(BufReader::new(File::open(verbatim(path)).map_err(|e| no("This zip file can't be opened", e))?)).map_err(unzip_error)?;
    let mut files: Vec<(usize, PathBuf, bool)> = Vec::new();
    let mut total = 0u64;
    for i in 0..zip.len() {
        let f = zip.by_index(i).map_err(unzip_error)?;
        if f.is_symlink() {
            continue;
        }
        let to = f.name().ok().and_then(|n| inside(&n)).ok_or_else(|| ZipError::Refused("This zip file holds paths that lead outside its folder, so it wasn't unpacked. It may be harmful.".into()))?;
        total = total.saturating_add(f.size());
        files.push((i, to, f.is_dir()));
    }
    if total.saturating_add(200 << 20) > free(dir) {
        return Err(ZipError::Refused("There isn't enough free space to unpack this zip file.".into()));
    }
    // when everything is in one folder already, that folder is made, not a folder in a folder
    let top = files.first().and_then(|f| f.1.components().next()).map(|c| PathBuf::from(c.as_os_str()));
    let top = top.filter(|t| files.iter().all(|(_, p, dir)| p.starts_with(t) && (*dir || p != t)));
    let stem = top.as_deref().and_then(Path::file_name).or(path.file_stem()).unwrap_or_default().to_string_lossy().into_owned();
    let (folder, ()) = unique(dir, &stem, "", |p| std::fs::create_dir(p))?;
    // where the zip came from, so Windows goes on warning about programs from the internet
    let zone = |p: &Path| { let mut s = verbatim(p).into_os_string(); s.push(":Zone.Identifier"); PathBuf::from(s) };
    let mark = std::fs::read(zone(path)).ok();
    let mut write = || -> Res<()> {
        let mut done = 0;
        for (i, to, is_dir) in &files {
            let to = folder.join(top.as_ref().and_then(|t| to.strip_prefix(t).ok()).unwrap_or(to));
            let parent = if *is_dir { &*to } else { to.parent().unwrap_or(&folder) };
            std::fs::create_dir_all(verbatim(parent)).map_err(|e| no(to.display(), e))?;
            if *is_dir {
                continue;
            }
            let mut f = zip.by_index(*i).map_err(unzip_error)?;
            let (stem, dot) = (to.file_stem().unwrap_or_default().to_string_lossy(), to.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default());
            let (to, mut out) = unique(parent, &stem, &dot, create_new)?;
            // no more than it said: sizes can be made up to fill the drive
            let said = f.size();
            let date = f.last_modified().and_then(|d| {
                let day = NaiveDate::from_ymd_opt(d.year() as i32, d.month() as u32, d.day() as u32)?;
                Local.from_local_datetime(&day.and_hms_opt(d.hour() as u32, d.minute() as u32, d.second() as u32)?).earliest()
            });
            copy(&mut (&mut f).take(said.saturating_add(1)), &mut out, &mut done, total, progress).map_err(|e| e.map_or(ZipError::Cancelled, |e| no(format!("\"{stem}{dot}\" couldn't be unpacked"), e)))?;
            if out.metadata().is_ok_and(|m| m.len() > said) {
                return Err(ZipError::Refused("This zip file is damaged: a file in it is larger than it says.".into()));
            }
            if let Some(d) = date {
                let _ = out.set_modified(d.into());
            }
            drop(out);
            if let Some(m) = &mark {
                let _ = std::fs::write(zone(&to), m);
            }
        }
        Ok(())
    };
    let r = write();
    if r.is_err() {
        let _ = std::fs::remove_dir_all(verbatim(&folder)); // made by us just now, with only our files in it
    }
    r.map(|()| folder)
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let zip = pack(&[p("a"), p("b.txt")], &mut |a, b| { last = (a, b); true }).unwrap();
        assert_eq!((zip.clone(), last), (p("a.zip"), (5001, 5001)));
        assert_eq!(pack(&[p("a")], &mut |_, _| true).unwrap(), p("a (2).zip"));
        let out = unpack(&zip, &mut |_, _| true).unwrap();
        assert_eq!(out, p("a (2)"), "beside the folder that is there, not over it");
        assert_eq!(fs::read_to_string(out.join("a/deep/ünï.txt")).unwrap().len(), 5000);
        assert!(out.join("a/empty").is_dir());
        assert_eq!(fs::metadata(out.join("b.txt")).unwrap().modified().unwrap(), when);
        // a single folder in it is not put in another one
        assert!(unpack(&p("a (2).zip"), &mut |_, _| true).unwrap().join("deep").is_dir());
        assert!(matches!(pack(&[p("a")], &mut |_, _| false), Err(ZipError::Cancelled)) && !p("a (3).zip").exists());
        assert!(matches!(unpack(&zip, &mut |_, _| false), Err(ZipError::Cancelled)) && !p("a (4)").exists());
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
