//! Making zip files. Nothing that exists is ever replaced. Reading archives is in `packed`.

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

/// Packs `items` into a new zip file beside the first of them. Returns its path.
pub fn pack(items: &[PathBuf], progress: Progress) -> Res<PathBuf> {
    let Some(first) = items.first() else { return Err(ZipError::Refused("Nothing is selected.".into())) };
    let dir = first.parent().ok_or_else(|| ZipError::Refused("A whole drive can't be packed.".into()))?;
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
    let stem = if items.len() == 1 && !first.is_dir() { first.file_stem() } else { first.file_name() }.unwrap_or_default().to_string_lossy();
    let (path, file) = unique(dir, &stem, ".zip", create_new)?;
    let make = || -> Res<()> {
        let mut zip = ZipWriter::new(BufWriter::new(file));
        write(&mut zip, &list, progress)?;
        let file = zip.finish().map_err(|e| no("The zip file couldn't be finished", e))?;
        file.into_inner().map_err(|e| no("The zip file couldn't be finished", e))?.sync_all().map_err(|e| no("The zip file couldn't be finished", e))
    };
    let r = make();
    if r.is_err() {
        let _ = std::fs::remove_file(verbatim(&path)); // our own, half made
    }
    r.map(|()| path)
}

/// A time in milliseconds as zip files keep it.
pub(crate) fn date(millis: i64) -> DateTime {
    let date = Local.timestamp_millis_opt(millis).earliest().and_then(|d| {
        DateTime::from_date_and_time(d.year().try_into().ok()?, d.month() as u8, d.day() as u8, d.hour() as u8, d.minute() as u8, d.second().min(59) as u8).ok()
    });
    date.unwrap_or_default()
}

/// Adds files and folders with everything in them, each under the name it is to have.
pub(crate) fn write<W: Write + io::Seek>(zip: &mut ZipWriter<W>, items: &[(PathBuf, String)], progress: Progress) -> Res<()> {
    // path on the disk, path in the zip, size (None for a folder), date
    let mut all: Vec<(PathBuf, String, Option<u64>, i64)> = Vec::new();
    for (item, inside) in items {
        let meta = std::fs::symlink_metadata(verbatim(item)).map_err(|e| no(inside, e))?;
        let modified = crate::library::millis(&meta);
        if !meta.is_dir() {
            all.push((item.clone(), inside.clone(), Some(meta.len()), modified));
            continue;
        }
        let mut folders = vec![(item.clone(), inside.clone(), modified)];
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
    let mut done = 0;
    for (from, name, size, modified) in &all {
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
