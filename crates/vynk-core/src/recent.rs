//! The files used last: what Windows remembers being opened, and what is new in the user's own folders.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use serde::Serialize;
use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ};
use windows::Win32::UI::Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink};
use windows::core::{Interface, PCWSTR};

use crate::entry::Entry;
use crate::kinds::ending;
use crate::library::skipped;
use crate::listing::list_dir;
use crate::ops::on_shell_thread;
use crate::paths::wide;
use crate::places::{places, practice};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Recent {
    pub path: PathBuf,
    /// When it was opened or changed, whichever came last.
    pub at: i64,
}

/// One click opens a file from this list, so nothing in it may run as a program. Half-finished downloads are no use either.
const LEFT_OUT: &str = "exe msi msp msix appx msixbundle appxbundle bat cmd com ps1 psm1 vbs vbe js jse wsf wsh hta scr pif cpl reg jar py pyw msc lnk url scf appref-ms application gadget dll sys tmp part partial crdownload download opdownload ini db";

fn welcome(name: &str) -> bool {
    let e = ending(name);
    !skipped(name) && !name.starts_with("~$") && !LEFT_OUT.split(' ').any(|x| x == e)
}

/// Asking a server that is off about a file takes many seconds.
fn far(p: &Path) -> bool {
    let s = p.as_os_str().to_string_lossy();
    let Some(drive) = s.get(..2).filter(|d| d.ends_with(':')) else { return true };
    let root = wide(format!("{drive}\\"));
    unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) == 4 }
}

/// Where the shortcuts lead, without looking for targets that have moved.
fn targets(links: Vec<(PathBuf, i64)>) -> Vec<(PathBuf, i64)> {
    on_shell_thread(move || {
        let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }?;
        let file: IPersistFile = link.cast()?;
        let mut out = Vec::new();
        for (path, at) in links {
            let name = wide(&path);
            let mut buf = [0u16; 1024];
            let read = unsafe { file.Load(PCWSTR(name.as_ptr()), STGM_READ).and_then(|_| link.GetPath(&mut buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)) };
            let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
            if read.is_ok() && len > 0 {
                out.push((PathBuf::from(std::ffi::OsString::from_wide(&buf[..len])), at));
            }
        }
        Ok(out)
    })
    .unwrap_or_default()
}

fn newest(dir: &Path, keep: usize, wanted: impl Fn(&Entry) -> bool) -> Vec<(PathBuf, i64)> {
    let mut all = Vec::new();
    let _ = list_dir(dir, 4096, &|| false, &mut |batch| all.extend(batch.into_iter().filter(|e| !e.is_dir() && wanted(e)).map(|e| (e.path(dir), e.modified))));
    all.sort_by_key(|f| Reverse(f.1));
    all.truncate(keep);
    all
}

/// The files used last, the latest first.
pub fn recent(count: usize) -> Vec<Recent> {
    let links = match practice() {
        Some(p) => Some(p.join("Recent")),
        None => dirs::data_dir().map(|d| d.join(r"Microsoft\Windows\Recent")),
    };
    let opened = links.map(|d| targets(newest(&d, 60, |e| e.name.to_ascii_lowercase().ends_with(".lnk")))).unwrap_or_default();
    let folders: Vec<PathBuf> = places().into_iter().map(|p| p.path).filter(|p| !far(p)).collect();
    pick(opened, &folders, count)
}

fn pick(opened: Vec<(PathBuf, i64)>, folders: &[PathBuf], count: usize) -> Vec<Recent> {
    let mut found: HashMap<String, Recent> = HashMap::new();
    let new = folders.iter().flat_map(|d| newest(d, count, |e| !e.hidden() && welcome(&e.name)));
    for (path, at) in opened.into_iter().chain(new) {
        let known = found.entry(path.to_string_lossy().to_lowercase()).or_insert(Recent { path, at });
        known.at = known.at.max(at);
    }
    let mut all: Vec<Recent> = found.into_values().collect();
    all.sort_by_key(|r| Reverse(r.at));
    all.into_iter()
        .filter(|r| r.path.file_name().is_some_and(|n| welcome(&n.to_string_lossy())) && !far(&r.path))
        .filter(|r| std::fs::metadata(&r.path).is_ok_and(|m| m.is_file()))
        .take(count)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::millis;
    use std::fs;

    #[test]
    fn picks_the_latest_that_are_safe_to_open() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s);
        fs::create_dir(p("folder")).unwrap();
        for n in ["bill.pdf", "setup.exe", "run.bat", "half.crdownload", "~$bill.docx"] {
            fs::write(p(n), "x").unwrap();
        }
        let later = millis(&fs::metadata(p("bill.pdf")).unwrap()) + 60_000;
        fs::create_dir(p("other")).unwrap();
        fs::write(p("other/opened.txt"), "x").unwrap();
        let opened = vec![(p("other/opened.txt"), later), (p("gone.txt"), later), (p("folder"), later), (p("setup.exe"), later), (PathBuf::from(r"\\server\share\a.txt"), later)];
        let r = pick(opened, &[d.path().into()], 8);
        assert_eq!(r.iter().map(|r| r.path.clone()).collect::<Vec<_>>(), [p("other/opened.txt"), p("bill.pdf")]);
        assert_eq!(r[0].at, later);
        assert_eq!(pick(vec![(p("BILL.pdf"), later)], &[d.path().into()], 8).len(), 1, "the same file only once");
    }
}
