//! Phones and cameras on a cable. They have no drive letter; Windows shows them only through its shell, so they are read and written that way.
//! `\\vynk.phone\My phone\Internal storage\DCIM` is a folder on one.

use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::SystemServices::{SFGAO_FILESYSTEM, SFGAO_FOLDER, SFGAO_FLAGS};
use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
use windows::Win32::UI::Shell::{BHID_EnumItems, FILEOPERATION_FLAGS, FOF_NOCONFIRMATION, FOLDERID_ComputerFolder, IEnumShellItems, IShellItem, IShellItem2, KF_FLAG_DEFAULT, SHCreateItemFromParsingName, SHGetKnownFolderItem, SIGDN, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY};
use windows::core::{Interface, PCWSTR, w};

use crate::entry::{DIRECTORY, Entry};
use crate::ops::{OpError, Ui, on_shell_thread, perform};
use crate::paths::wide;
use crate::remote::below;

pub const ROOT: &str = r"\\vynk.phone";

type Res<T> = Result<T, OpError>;

/// For the tests: a folder that plays the part of "This PC", so what is in it plays the phones.
static STAGE: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn split(path: &Path) -> Option<(String, String)> {
    below(ROOT, path)
}

/// Also `VYNK_PHONES` when trying things out.
fn stage() -> Option<PathBuf> {
    STAGE.lock().clone().or_else(|| std::env::var_os("VYNK_PHONES").filter(|_| crate::places::practice().is_some()).map(Into::into))
}

unsafe fn called(item: &IShellItem, how: SIGDN) -> String {
    unsafe {
        let Ok(p) = item.GetDisplayName(how) else { return String::new() };
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

fn key(name: PCWSTR) -> PROPERTYKEY {
    let mut k = PROPERTYKEY::default();
    let _ = unsafe { PSGetPropertyKeyFromName(name, &mut k) };
    k
}

/// The whole name with its ending, also when Windows is set to hide endings.
unsafe fn name(item: &IShellItem) -> String {
    unsafe {
        let whole = item.cast::<IShellItem2>().and_then(|i| i.GetString(&key(w!("System.ItemNameDisplay"))));
        match whole {
            Ok(p) => {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0.cast()));
                s
            }
            Err(_) => called(item, SIGDN_NORMALDISPLAY),
        }
    }
}

unsafe fn is(item: &IShellItem, what: SFGAO_FLAGS) -> bool {
    unsafe { item.GetAttributes(what).is_ok_and(|a| a.0 & what.0 != 0) }
}

unsafe fn inside(item: &IShellItem) -> Res<Vec<IShellItem>> {
    unsafe {
        let all: IEnumShellItems = item.BindToHandler(None, &BHID_EnumItems)?;
        let mut out = Vec::new();
        loop {
            let mut next = [const { None }; 64];
            let mut n = 0;
            let _ = all.Next(&mut next, Some(&mut n));
            if n == 0 {
                return Ok(out);
            }
            out.extend(next.into_iter().flatten());
        }
    }
}

unsafe fn phones() -> Res<Vec<(String, IShellItem)>> {
    unsafe {
        let staged = stage();
        let pc: IShellItem = match &staged {
            Some(p) => SHCreateItemFromParsingName(PCWSTR(wide(p).as_ptr()), None)?,
            None => SHGetKnownFolderItem(&FOLDERID_ComputerFolder, KF_FLAG_DEFAULT, None)?,
        };
        let device = |i: &IShellItem| is(i, SFGAO_FOLDER) && (staged.is_some() || !is(i, SFGAO_FILESYSTEM) && called(i, SIGDN_DESKTOPABSOLUTEPARSING).contains(r"\\?\"));
        Ok(inside(&pc)?.into_iter().filter(device).map(|i| (name(&i), i)).collect())
    }
}

unsafe fn find(phone: &str, path: &str) -> Res<IShellItem> {
    unsafe {
        let gone = || OpError::Refused("The phone isn't connected, or this isn't on it any more. Unlock it and choose \"File transfer\" on its screen.".into());
        let mut at = phones()?.into_iter().find(|(n, _)| n == phone).ok_or_else(gone)?.1;
        for part in path.split('/').filter(|p| !p.is_empty()) {
            at = inside(&at)?.into_iter().find(|i| name(i) == part).ok_or_else(gone)?;
        }
        Ok(at)
    }
}

/// The phones that are connected now.
pub fn connected() -> Vec<String> {
    on_shell_thread(|| unsafe { Ok(phones()?.into_iter().map(|p| p.0).filter(|n| !n.contains('\\')).collect()) }).unwrap_or_default()
}

pub fn list(phone: &str, path: &str) -> Res<Vec<Entry>> {
    on_shell_thread(|| unsafe {
        let here = find(phone, path)?;
        let (size, date) = (key(w!("System.Size")), key(w!("System.DateModified")));
        let all = inside(&here)?;
        let row = |i: &IShellItem| {
            let more = i.cast::<IShellItem2>().ok();
            let time = more.as_ref().and_then(|m| m.GetFileTime(&date).ok()).map(|t| (u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)) as i64);
            let dir = is(i, SFGAO_FOLDER);
            Entry {
                id: 0,
                name: name(i),
                raw: None,
                size: if dir { 0 } else { more.and_then(|m| m.GetUInt64(&size).ok()).unwrap_or(0) },
                modified: time.filter(|t| *t > 0).map_or(i64::MIN / 2, |t| t / 10_000 - 11_644_473_600_000),
                attrs: if dir { DIRECTORY } else { 0 },
                folder: None,
                rank: 0,
                note: None,
            }
        };
        Ok(all.iter().map(row).filter(|e| !e.name.is_empty() && !e.name.contains('\\')).collect())
    })
}

/// Copies items off a phone into a folder on the disk.
pub fn download(phone: &str, items: &[String], to: &Path, ui: Ui) -> Res<()> {
    perform(ui, FILEOPERATION_FLAGS(0), |op| unsafe {
        let dest: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide(to).as_ptr()), None)?;
        for i in items {
            op.CopyItem(&find(phone, i)?, &dest, PCWSTR::null(), None)?;
        }
        Ok(())
    })
    .1
}

/// Copies files and folders from the disk onto a phone. Windows asks when something of that name is there.
pub fn upload(items: &[PathBuf], phone: &str, dir: &str, ui: Ui) -> Res<()> {
    perform(ui, FILEOPERATION_FLAGS(0), |op| unsafe {
        let dest = find(phone, dir)?;
        for i in items {
            let from: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide(i).as_ptr()), None)?;
            op.CopyItem(&from, &dest, PCWSTR::null(), None)?;
        }
        Ok(())
    })
    .1
}

pub fn new_folder(phone: &str, dir: &str, name: &str, ui: Ui) -> Res<()> {
    let n = wide(name);
    perform(ui, FILEOPERATION_FLAGS(0), |op| Ok(unsafe { op.NewItem(&find(phone, dir)?, FILE_ATTRIBUTE_DIRECTORY.0, PCWSTR(n.as_ptr()), PCWSTR::null(), None)? })).1
}

pub fn rename(phone: &str, item: &str, name: &str, ui: Ui) -> Res<()> {
    let n = wide(name);
    perform(ui, FILEOPERATION_FLAGS(0), |op| Ok(unsafe { op.RenameItem(&find(phone, item)?, PCWSTR(n.as_ptr()), None)? })).1
}

/// For good: a phone has no Recycle Bin. The interface asks before.
pub fn delete(phone: &str, items: &[String], ui: Ui) -> Res<()> {
    if items.iter().any(|i| !i.contains('/')) {
        return Err(OpError::Refused("The phone's storage itself can't be deleted.".into()));
    }
    perform(ui, FOF_NOCONFIRMATION, |op| unsafe {
        for i in items {
            op.DeleteItem(&find(phone, i)?, None)?;
        }
        Ok(())
    })
    .1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// With a folder in the phone's place: the same calls to Windows, though a real phone answers more slowly.
    #[test]
    fn there_and_back() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s.replace('/', "\\"));
        fs::create_dir_all(p("pc/Phone/Storage/DCIM")).unwrap();
        fs::create_dir(p("out")).unwrap();
        fs::write(p("pc/Phone/Storage/DCIM/IMG 1.jpg"), "photo").unwrap();
        fs::write(p("new.txt"), "new").unwrap();
        *STAGE.lock() = Some(p("pc"));
        assert_eq!(connected(), ["Phone"]);
        let names = |dir: &str| {
            let mut n: Vec<_> = list("Phone", dir).unwrap().into_iter().map(|e| (e.name.clone(), e.is_dir(), e.size)).collect();
            n.sort();
            n
        };
        assert_eq!(names("Storage/DCIM"), [("IMG 1.jpg".into(), false, 5)]);
        assert!(list("Phone", "Storage/DCIM").unwrap()[0].modified > 1_700_000_000_000);
        download("Phone", &["Storage/DCIM/IMG 1.jpg".into()], &p("out"), Ui::Silent).unwrap();
        assert_eq!(fs::read_to_string(p("out/IMG 1.jpg")).unwrap(), "photo");
        upload(&[p("new.txt")], "Phone", "Storage", Ui::Silent).unwrap();
        new_folder("Phone", "Storage", "Trip", Ui::Silent).unwrap();
        rename("Phone", "Storage/new.txt", "old.txt", Ui::Silent).unwrap();
        assert_eq!(names("Storage"), [("DCIM".into(), true, 0), ("Trip".into(), true, 0), ("old.txt".into(), false, 3)]);
        assert!(delete("Phone", &["Storage".into()], Ui::Silent).is_err());
        assert!(list("Other", "").is_err() && list("Phone", "Storage/none").is_err());
        *STAGE.lock() = None;
        let _ = connected(); // and what is really connected can at least be asked for
    }
}
