//! The Recycle Bin. Each drive has a folder of its own for every user; an item is `$Rxxxxxx.txt` there, beside a small
//! `$Ixxxxxx.txt` that says what it was called, where it was and when it was deleted.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{PCWSTR, PWSTR};

use crate::archive::Progress;
use crate::entry::{DIRECTORY, Entry};
use crate::ops::{OpError, Ui};
use crate::paths::{verbatim, wide};
use crate::undo::{Report, restore};

#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    /// Full or empty, as it is now.
    fn SHUpdateRecycleBinIcon() -> i32;
}

pub const PLACE: &str = r"\\vynk.bin\Recycle Bin";

pub fn is(path: &Path) -> bool {
    path.to_string_lossy().trim_end_matches('\\').eq_ignore_ascii_case(PLACE)
}

/// This user's number, by which Windows names their folder.
fn user() -> Option<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let mut buf = [0u64; 32];
        let mut n = 0;
        let got = GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr().cast()), 256, &mut n);
        let _ = CloseHandle(token);
        got.ok()?;
        let mut s = PWSTR::null();
        ConvertSidToStringSidW((*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut s).ok()?;
        let out = s.to_string().ok();
        LocalFree(Some(HLOCAL(s.0.cast())));
        out
    }
}

fn folders() -> Vec<PathBuf> {
    let Some(user) = user() else { return Vec::new() };
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| format!("{}:\\", char::from(b'A' + i)))
        // a removable or a fixed drive; there is no Recycle Bin on a network
        .filter(|d| matches!(unsafe { GetDriveTypeW(PCWSTR(wide(d).as_ptr())) }, 2 | 3))
        .map(|d| Path::new(&d).join("$Recycle.Bin").join(&user))
        .filter(|p| p.is_dir())
        .collect()
}

struct Was {
    path: PathBuf,
    size: u64,
    /// Milliseconds since 1970.
    deleted: i64,
}

fn read(record: &[u8]) -> Option<Was> {
    let number = |at: usize| Some(u64::from_le_bytes(record.get(at..at + 8)?.try_into().ok()?));
    // before Windows 10 the name had a fixed length and no count before it
    let name = match number(0)? {
        1 => record.get(24..)?,
        2 => record.get(28..)?,
        _ => return None,
    };
    let units: Vec<u16> = name.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|&u| u != 0).collect();
    let path = PathBuf::from(<std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(&units));
    path.is_absolute().then_some(Was { path, size: number(8)?, deleted: (number(16)? / 10_000) as i64 - 11_644_473_600_000 })
}

fn record_of(item: &Path) -> Option<PathBuf> {
    let name = item.file_name()?.to_str()?;
    Some(item.with_file_name(format!("$I{}", name.strip_prefix("$R")?)))
}

/// What is in the bin. When trying things out, only what came from the practice folder.
pub fn list() -> Vec<Entry> {
    let only = crate::places::practice();
    let mut out = Vec::new();
    for folder in folders() {
        let dir = Arc::new(folder);
        for f in std::fs::read_dir(verbatim(&dir)).into_iter().flatten().flatten() {
            let record = f.file_name().to_string_lossy().into_owned();
            let Some(rest) = record.strip_prefix("$I") else { continue };
            let item = format!("$R{rest}");
            let Ok(meta) = std::fs::symlink_metadata(verbatim(&dir.join(&item))) else { continue };
            let Some(was) = std::fs::read(f.path()).ok().and_then(|b| read(&b)) else { continue };
            if only.as_ref().is_some_and(|o| !was.path.starts_with(std::path::absolute(o).unwrap_or_default())) {
                continue;
            }
            out.push(Entry {
                id: 0,
                name: was.path.file_name().unwrap_or(was.path.as_os_str()).to_string_lossy().into_owned(),
                raw: Some(item.into()),
                size: was.size,
                modified: was.deleted,
                attrs: if meta.is_dir() { DIRECTORY } else { 0 },
                folder: Some(dir.clone()),
                rank: 0,
                note: Some(was.path.parent().unwrap_or(Path::new("")).to_string_lossy().into_owned()),
            });
        }
    }
    out
}

/// Puts items back where they were. The report says where they are now.
pub fn put_back(items: &[PathBuf], ui: Ui) -> (Report, Result<(), OpError>) {
    let (mut pairs, mut wrong) = (Vec::new(), None);
    for item in items {
        let was = record_of(item).and_then(|r| std::fs::read(verbatim(&r)).ok()).and_then(|b| read(&b));
        let r = match was {
            None => Err(OpError::Refused("It isn't in the Recycle Bin any more.".into())),
            Some(w) => {
                // the folder may have been deleted as well
                if let Some(dir) = w.path.parent() {
                    let _ = std::fs::create_dir_all(verbatim(dir));
                }
                restore(&w.path, item, ui).map(|()| pairs.push((w.path.clone(), w.path)))
            }
        };
        if let Err(e) = r {
            wrong.get_or_insert(e);
        }
    }
    let _ = unsafe { SHUpdateRecycleBinIcon() };
    let done = pairs.len();
    let r = match wrong {
        None => Ok(()),
        Some(e) if done == 0 => Err(e),
        Some(e) => Err(OpError::Refused(format!("{done} of {} restored. {e}", items.len()))),
    };
    (Report::of(pairs), r)
}

fn erase(p: &Path) -> std::io::Result<()> {
    let p = verbatim(p);
    let meta = std::fs::symlink_metadata(&p)?;
    let go = || if meta.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
    go().or_else(|_| {
        writable(&p);
        go()
    })
}

/// Read-only files can't be deleted.
fn writable(p: &Path) {
    let Ok(meta) = std::fs::symlink_metadata(p) else { return };
    let mut may = meta.permissions();
    if may.readonly() {
        #[allow(clippy::permissions_set_readonly_false)]
        may.set_readonly(false);
        let _ = std::fs::set_permissions(p, may);
    }
    if meta.is_dir() && !meta.is_symlink() {
        std::fs::read_dir(p).into_iter().flatten().flatten().for_each(|e| writable(&e.path()));
    }
}

/// Deletes items in the bin for good. Refuses anything that isn't one.
pub fn erase_all(items: &[PathBuf], progress: Progress) -> Result<(), OpError> {
    let known = folders();
    if items.iter().any(|i| record_of(i).is_none() || !i.parent().is_some_and(|p| known.iter().any(|k| k == p))) {
        return Err(OpError::Refused("This isn't in the Recycle Bin.".into()));
    }
    let mut left = 0;
    for (n, item) in items.iter().enumerate() {
        if !progress(n as u64, items.len() as u64) {
            let _ = unsafe { SHUpdateRecycleBinIcon() };
            return Err(OpError::Cancelled);
        }
        match erase(item) {
            Ok(()) => drop(record_of(item).map(|r| std::fs::remove_file(verbatim(&r)))),
            Err(_) => left += 1,
        }
    }
    let _ = unsafe { SHUpdateRecycleBinIcon() };
    if left == 0 { Ok(()) } else { Err(OpError::Refused(format!("{left} of {} couldn't be deleted. Another program may be using them.", items.len()))) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn there_and_back_and_gone() {
        let d = tempfile::tempdir().unwrap();
        let base = std::path::absolute(d.path()).unwrap();
        let p = |s: &str| base.join(s);
        fs::create_dir_all(p("dir/in")).unwrap();
        fs::write(p("dir/in/ünï.txt"), "deep").unwrap();
        let mut ro = fs::metadata(p("dir/in/ünï.txt")).unwrap().permissions();
        ro.set_readonly(true);
        fs::set_permissions(p("dir/in/ünï.txt"), ro).unwrap();
        fs::write(p("a.txt"), "hello").unwrap();
        crate::ops::recycle(&[p("dir"), p("a.txt")], Ui::Silent).1.unwrap();
        let mine = || -> Vec<Entry> { list().into_iter().filter(|e| e.note.as_deref().is_some_and(|n| Path::new(n).starts_with(&base))).collect() };
        let mut all = mine();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(all.iter().map(|e| (e.name.as_str(), e.is_dir(), e.size)).collect::<Vec<_>>(), [("a.txt", false, 5), ("dir", true, 4)]);
        assert!(all[0].modified > 1_700_000_000_000);
        let at: Vec<PathBuf> = all.iter().map(|e| e.path(Path::new(""))).collect();
        assert_eq!(fs::read_to_string(&at[0]).unwrap(), "hello");
        // something of that name is there now: it isn't replaced
        fs::write(p("a.txt"), "new").unwrap();
        assert!(put_back(&at[..1], Ui::Silent).1.is_err());
        assert_eq!(fs::read_to_string(p("a.txt")).unwrap(), "new");
        fs::remove_file(p("a.txt")).unwrap();
        let (r, ok) = put_back(&at[..1], Ui::Silent);
        ok.unwrap();
        assert_eq!(r.pairs, [(p("a.txt"), p("a.txt"))]);
        assert_eq!(fs::read_to_string(p("a.txt")).unwrap(), "hello");
        assert!(erase_all(&[p("a.txt")], &mut |_, _| true).is_err() && p("a.txt").exists(), "only what is in the bin");
        erase_all(&at[1..], &mut |_, _| true).unwrap();
        assert!(mine().is_empty() && !at[1].exists());
    }
}
