//! Changing what is in an archive. A new archive is made beside the old one and read through; only then do they change places.
//! The old one goes to the Recycle Bin, so undo can bring it back.

use std::collections::HashSet;
use std::io::BufReader;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use zip::{ZipArchive, ZipWriter};

use crate::archive::{self, Progress, ZipError, inside, unique};
use crate::ops::{self, OpError, Ui};
use crate::packed::{self, Packed};
use crate::paths::{bad_name, verbatim};

type Res<T> = Result<T, ZipError>;

/// Paths are those inside the archive.
pub enum Change {
    Remove(Vec<PathBuf>),
    Rename(PathBuf, String),
    /// Files and folders from the disk, into a folder.
    Add(Vec<PathBuf>, PathBuf),
    Folder(PathBuf),
    /// A file's new content, from the disk.
    Replace(PathBuf, PathBuf),
}

fn no(why: impl Into<String>) -> ZipError {
    ZipError::Refused(why.into())
}

/// Why an archive can't be changed, or None when it can.
pub fn fixed(file: &Path) -> Option<&'static str> {
    file.to_string_lossy().to_lowercase().ends_with(".rar").then_some("RAR files can only be changed with WinRAR. Use Unpack all, then make a zip file.")
}

/// "name", or "name (2)" and so on when something of that name is there.
pub(crate) fn free(names: &mut HashSet<String>, name: &str) -> String {
    let (stem, dot) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    (1..).map(|n| if n == 1 { name.to_string() } else { format!("{stem} ({n}){dot}") }).find(|n| names.insert(n.to_lowercase())).unwrap_or_default()
}

fn names_in(p: &Packed, dir: &Path) -> HashSet<String> {
    p.list(dir).unwrap_or_default().into_iter().map(|e| e.name.to_lowercase()).collect()
}

fn slashes(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// Makes the change and returns where the archive is and where the one before it went.
pub fn change(file: &Path, change: &Change, ui: Ui, progress: Progress) -> Result<Vec<(PathBuf, PathBuf)>, OpError> {
    let fail = |e: ZipError| match e {
        ZipError::Cancelled => OpError::Cancelled,
        ZipError::Locked => OpError::Refused("password".into()),
        ZipError::Refused(s) => OpError::Refused(s),
    };
    if let Some(why) = fixed(file) {
        return Err(OpError::Refused(why.into()));
    }
    let old = packed::open(file).map_err(fail)?;
    match change {
        Change::Rename(from, name) => {
            if let Some(why) = bad_name(name) {
                return Err(OpError::Refused(why.into()));
            }
            let dir = from.parent().unwrap_or(Path::new(""));
            let same = from.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase() == name.to_lowercase());
            if !same && names_in(&old, dir).contains(&name.to_lowercase()) {
                return Err(OpError::Refused(format!("\"{name}\" already exists in this folder.")));
            }
        }
        Change::Add(..) | Change::Replace(..) if old.secret() => {
            return Err(OpError::Refused("This archive has a password. What you add wouldn't be protected by it, so nothing was changed.".into()));
        }
        _ => {}
    }
    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let dir = file.parent().unwrap_or(Path::new(""));
    // the ending stays last: it says what kind of archive to make
    let (new, made) = unique(dir, "vynk-new", &format!("-{name}"), archive::create_new).map_err(fail)?;
    let made = if name.to_lowercase().ends_with(".zip") {
        zip(file, &old, change, made, progress)
    } else {
        drop(made);
        pack_again(&old, change, &new, progress)
    };
    let checked = made.and_then(|()| packed::check(&new));
    if let Err(e) = checked {
        let _ = std::fs::remove_file(verbatim(&new)); // our own
        return Err(fail(e));
    }
    let (report, result) = ops::recycle(&[file.to_path_buf()], ui);
    if let Err(e) = result
        && file.exists()
    {
        let _ = std::fs::remove_file(verbatim(&new));
        return Err(e);
    }
    std::fs::rename(verbatim(&new), verbatim(file)).map_err(|e| OpError::Refused(format!("The changed archive is called \"{}\", because it couldn't take its old name: {e}", new.file_name().unwrap_or_default().to_string_lossy())))?;
    Ok(report.pairs)
}

/// Whatever isn't changed is taken over as it is, still packed: quick, and nothing can get lost in between.
fn zip(file: &Path, old: &Packed, change: &Change, made: std::fs::File, progress: Progress) -> Res<()> {
    let bad = |e: zip::result::ZipError| no(format!("This zip file can't be changed: {e}"));
    let open = std::fs::File::open(verbatim(file)).map_err(|e| no(format!("This zip file can't be read: {e}")))?;
    let mut from = ZipArchive::new(BufReader::new(open)).map_err(bad)?;
    let mut to = ZipWriter::new(std::io::BufWriter::new(made));
    for i in 0..from.len() {
        if !progress(0, 0) {
            return Err(ZipError::Cancelled);
        }
        let f = from.by_index_raw(i).map_err(bad)?;
        let path = f.name().ok().and_then(|n| inside(&n)).ok_or_else(|| no("This zip file holds a name that can't be read, so it wasn't changed."))?;
        match change {
            Change::Remove(gone) if gone.iter().any(|g| path.starts_with(g)) => {}
            Change::Replace(at, _) if path == *at => {}
            Change::Rename(item, name) if path.starts_with(item) => {
                let rest = path.strip_prefix(item).unwrap_or(Path::new(""));
                let new = item.with_file_name(name);
                let new = if rest.as_os_str().is_empty() { new } else { new.join(rest) };
                let end = if f.is_dir() { "/" } else { "" };
                to.raw_copy_file_rename(f, format!("{}{end}", slashes(&new))).map_err(bad)?;
            }
            _ => to.raw_copy_file(f).map_err(bad)?,
        }
    }
    match change {
        Change::Add(items, dir) => {
            let mut names = names_in(old, dir);
            let at = if dir.as_os_str().is_empty() { String::new() } else { format!("{}/", slashes(dir)) };
            let items: Vec<(PathBuf, String)> = items.iter().map(|p| (p.clone(), format!("{at}{}", free(&mut names, &p.file_name().unwrap_or_default().to_string_lossy())))).collect();
            archive::write(&mut to, &items, progress)?;
        }
        Change::Replace(at, with) => archive::write(&mut to, &[(with.clone(), slashes(at))], progress)?,
        Change::Folder(p) => to.add_directory(slashes(p), zip::write::SimpleFileOptions::default().last_modified_time(archive::date(chrono::Local::now().timestamp_millis()))).map_err(bad)?,
        _ => {}
    }
    let done = to.finish().map_err(bad)?;
    done.into_inner().map_err(|e| no(e.to_string()))?.sync_all().map_err(|e| no(e.to_string()))
}

/// 7z and tar can't be changed in place: everything is taken out, changed, and packed again by Windows' own tar.
fn pack_again(old: &Packed, change: &Change, new: &Path, progress: Progress) -> Res<()> {
    if old.secret() {
        return Err(no("A 7z file with a password can't be changed here: the new one would have no password."));
    }
    if old.links {
        return Err(no("This archive holds links to other files. They would be lost if it were packed again, so it wasn't changed. Unpack it to change its files."));
    }
    let dir = packed::new_room()?;
    let r = (|| {
        if !old.list(Path::new("")).is_none_or(|l| l.is_empty()) {
            old.take_out(&[PathBuf::new()], &dir, progress)?;
        }
        let io = |e: std::io::Error| no(format!("The archive couldn't be changed: {e}"));
        match change {
            Change::Remove(gone) => {
                for g in gone {
                    let p = verbatim(&dir.join(g));
                    if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) }.map_err(io)?;
                }
            }
            Change::Rename(from, name) => std::fs::rename(verbatim(&dir.join(from)), verbatim(&dir.join(from.with_file_name(name)))).map_err(io)?,
            Change::Folder(p) => std::fs::create_dir_all(verbatim(&dir.join(p))).map_err(io)?,
            Change::Replace(at, with) => drop(std::fs::copy(verbatim(with), verbatim(&dir.join(at))).map_err(io)?),
            Change::Add(items, at) => {
                let mut names = names_in(old, at);
                for i in items {
                    copy_all(i, &dir.join(at).join(free(&mut names, &i.file_name().unwrap_or_default().to_string_lossy())), progress)?;
                }
            }
        }
        if !progress(0, 0) {
            return Err(ZipError::Cancelled);
        }
        let tops: Vec<std::ffi::OsString> = std::fs::read_dir(&dir).map_err(io)?.flatten().map(|e| e.file_name()).collect();
        if tops.is_empty() {
            return Err(no("Nothing would be left in this archive. Delete the archive itself instead."));
        }
        let tar = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join("System32").join("tar.exe");
        let mut cmd = Command::new(tar);
        cmd.current_dir(&dir).creation_flags(0x0800_0000).arg("-a").arg("-c").arg("-f").arg(new);
        // names that would mean something else to it, and lists too long for one line
        let plain = tops.len() < 200 && tops.iter().all(|t| !t.to_string_lossy().starts_with(['-', '@']));
        if plain { cmd.args(&tops) } else { cmd.arg(".") };
        let mut child = cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().map_err(io)?;
        loop {
            if let Some(status) = child.try_wait().map_err(io)? {
                return if status.success() { Ok(()) } else { Err(no("Windows couldn't make the changed archive, so nothing was changed.")) };
            }
            if !progress(0, 0) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ZipError::Cancelled);
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    })();
    let _ = std::fs::remove_dir_all(verbatim(&dir)); // our own copy
    r
}

fn copy_all(from: &Path, to: &Path, progress: Progress) -> Res<()> {
    let io = |e: std::io::Error| no(format!("\"{}\" couldn't be added: {e}", from.file_name().unwrap_or_default().to_string_lossy()));
    if !progress(0, 0) {
        return Err(ZipError::Cancelled);
    }
    let meta = std::fs::symlink_metadata(verbatim(from)).map_err(io)?;
    if meta.is_symlink() {
        return Ok(());
    }
    if !meta.is_dir() {
        return std::fs::copy(verbatim(from), verbatim(to)).map(drop).map_err(io);
    }
    std::fs::create_dir_all(verbatim(to)).map_err(io)?;
    for e in std::fs::read_dir(verbatim(from)).map_err(io)? {
        let e = e.map_err(io)?;
        copy_all(&from.join(e.file_name()), &to.join(e.file_name()), progress)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::undo::{History, Kind};
    use std::fs;

    #[test]
    fn changes_every_kind_and_takes_it_back() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s);
        fs::create_dir_all(p("top/deep")).unwrap();
        fs::write(p("top/deep/ünï.txt"), "one").unwrap();
        fs::write(p("top/b.txt"), "two").unwrap();
        fs::write(p("b.txt"), "three").unwrap();
        for name in ["a.zip", "a.7z", "a.tar.gz"] {
            let file = p(name);
            assert!(Command::new(r"C:\Windows\System32\tar.exe").current_dir(d.path()).args(["-a", "-c", "-f", name, "top"]).status().unwrap().success());
            let before = fs::read(&file).unwrap();
            let h = History::default();
            let binned = std::cell::RefCell::new(Vec::new());
            let go = |c: Change| {
                let pairs = change(&file, &c, Ui::Silent, &mut |_, _| true).unwrap_or_else(|e| panic!("{name}: {e}"));
                binned.borrow_mut().push(pairs[0].1.parent().unwrap().to_path_buf());
                h.add(Kind::Edit, pairs);
            };
            let list = |dir: &str| {
                let mut n: Vec<String> = packed::open(&file).unwrap().list(Path::new(dir)).unwrap_or_default().into_iter().map(|e| e.name).collect();
                n.sort();
                n
            };
            let text = |at: &str| fs::read_to_string(&crate::away::borrow(&[file.join(at)], &mut |_, _| true).unwrap()[0]).unwrap();
            go(Change::Add(vec![p("b.txt"), p("top")], "top".into()));
            assert_eq!(list("top"), ["b (2).txt", "b.txt", "deep", "top"], "{name}");
            assert_eq!((text(r"top\b.txt"), text(r"top\b (2).txt"), text(r"top\top\deep\ünï.txt")), ("two".into(), "three".into(), "one".into()));
            go(Change::Rename(r"top\deep".into(), "Tief ü".into()));
            assert_eq!(list(r"top\Tief ü"), ["ünï.txt"]);
            go(Change::Remove(vec![r"top\top".into(), r"top\b (2).txt".into()]));
            assert_eq!(list("top"), ["Tief ü", "b.txt"]);
            go(Change::Replace(r"top\b.txt".into(), p("b.txt")));
            assert_eq!(text(r"top\b.txt"), "three");
            go(Change::Folder(r"top\new".into()));
            assert_eq!(list("top"), ["Tief ü", "b.txt", "new"]);
            assert!(packed::open(&file).unwrap().list(Path::new("top")).unwrap().iter().all(|e| e.modified > 1_700_000_000_000), "{name}: dates");
            assert!(change(&file, &Change::Rename(r"top\new".into(), "B.TXT".into()), Ui::Silent, &mut |_, _| true).is_err());
            assert!(matches!(change(&file, &Change::Folder("x".into()), Ui::Silent, &mut |_, _| false), Err(OpError::Cancelled)));
            for _ in 0..5 {
                h.undo(Ui::Silent).unwrap();
            }
            assert_eq!(fs::read(&file).unwrap(), before, "{name} is back as it was");
            h.redo(Ui::Silent).unwrap();
            assert_eq!(list("top").len(), 4);
            h.undo(Ui::Silent).unwrap();
            assert!(!fs::read_dir(d.path()).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with("vynk-new")));
            // what this test left in the Recycle Bin, told by the original path in each item's record
            let mark: Vec<u8> = file.as_os_str().to_string_lossy().encode_utf16().flat_map(u16::to_le_bytes).collect();
            for e in fs::read_dir(&binned.borrow()[0]).unwrap().flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.starts_with("$I") && fs::read(e.path()).is_ok_and(|b| b.windows(mark.len()).any(|w| w == mark)) {
                    let _ = fs::remove_file(e.path().with_file_name(n.replacen("$I", "$R", 1)));
                    let _ = fs::remove_file(e.path());
                }
            }
        }
        // links can't be packed again, so nothing may be changed
        let mut t = tar::Builder::new(fs::File::create(p("links.tar")).unwrap());
        t.append_path_with_name(p("b.txt"), "b.txt").unwrap();
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(tar::EntryType::Symlink);
        h.set_size(0);
        t.append_link(&mut h, "link", "b.txt").unwrap();
        t.into_inner().unwrap();
        let before = fs::read(p("links.tar")).unwrap();
        let e = change(&p("links.tar"), &Change::Folder("x".into()), Ui::Silent, &mut |_, _| true).unwrap_err().to_string();
        assert!(e.contains("links") && fs::read(p("links.tar")).unwrap() == before, "{e}");
        assert!(change(&p("a.rar"), &Change::Folder("x".into()), Ui::Silent, &mut |_, _| true).is_err());
    }
}
