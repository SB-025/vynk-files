//! Copy, move, rename and delete through Windows' own engine, so its conflict questions, administrator prompts,
//! progress window and Recycle Bin all work the way people know from Explorer.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use serde::Deserialize;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::UI::Shell::{
    FILEOPERATION_FLAGS, FOF_ALLOWUNDO, FOF_NO_UI, FOF_RENAMEONCOLLISION, FOF_WANTNUKEWARNING, FOFX_ADDUNDORECORD, FOFX_RECYCLEONDELETE,
    FOFX_SHOWELEVATIONPROMPT, FileOperation, IFileOperation, IFileOperationProgressSink, IShellItem, SHCreateItemFromParsingName,
};
use windows::core::PCWSTR;

use crate::paths::{bad_name, shell_safe, verbatim, wide};
use crate::undo::{Report, Sink};

#[derive(Debug, thiserror::Error)]
pub enum OpError {
    #[error("Cancelled")]
    Cancelled,
    #[error("{0}")]
    Refused(String),
    #[error("{}", .0.message())]
    Windows(#[from] windows::core::Error),
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Transfer {
    Copy,
    Move,
}

/// How Windows may talk to the user: over our window, or (tests) not at all.
#[derive(Clone, Copy)]
pub enum Ui {
    Window(isize),
    Silent,
}

/// Runs `f` on a fresh thread set up the way the Windows shell needs, and waits for it.
pub(crate) fn on_shell_thread<T: Send>(f: impl FnOnce() -> Result<T, OpError> + Send) -> Result<T, OpError> {
    std::thread::scope(|s| {
        s.spawn(|| {
            unsafe { OleInitialize(None)? };
            let r = f();
            unsafe { OleUninitialize() };
            r
        })
        .join()
        .unwrap_or_else(|_| Err(OpError::Refused("The operation stopped unexpectedly.".into())))
    })
}

fn item(p: &Path) -> Result<IShellItem, OpError> {
    if !shell_safe(p) {
        let shown = p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned();
        return Err(OpError::Refused(format!("\"{shown}\" ends with a dot or a space. Windows would act on a different file, so nothing was done.")));
    }
    let w = wide(p);
    Ok(unsafe { SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None)? })
}

/// What was done is reported even when the operation failed or was cancelled halfway.
type Done = (Report, Result<(), OpError>);

pub(crate) fn perform(ui: Ui, flags: FILEOPERATION_FLAGS, fill: impl FnOnce(&IFileOperation) -> Result<(), OpError> + Send) -> Done {
    let report = Arc::new(Mutex::new(Report::default()));
    let shared = report.clone();
    let result = on_shell_thread(move || unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        let base = FOF_ALLOWUNDO | FOFX_ADDUNDORECORD | FOFX_SHOWELEVATIONPROMPT | flags;
        match ui {
            Ui::Window(h) => {
                op.SetOperationFlags(base)?;
                op.SetOwnerWindow(HWND(h as *mut _))?;
            }
            Ui::Silent => op.SetOperationFlags(base | FOF_NO_UI)?,
        }
        let sink: IFileOperationProgressSink = Sink { report: shared, taken: Mutex::default() }.into();
        let cookie = op.Advise(&sink)?;
        fill(&op)?;
        let done = op.PerformOperations();
        let _ = op.Unadvise(cookie);
        if op.GetAnyOperationsAborted().is_ok_and(|b| b.as_bool()) {
            return Err(OpError::Cancelled);
        }
        Ok(done?)
    });
    (std::mem::take(&mut *report.lock()).tidy(), result)
}

fn refused(why: String) -> Done {
    (Report::default(), Err(OpError::Refused(why)))
}

/// Moves one item into `dir` under `name`.
pub(crate) fn move_as(path: &Path, dir: &Path, name: &str, ui: Ui) -> Result<(), OpError> {
    let w = wide(name);
    perform(ui, FILEOPERATION_FLAGS(0), |op| Ok(unsafe { op.MoveItem(&item(path)?, &item(dir)?, PCWSTR(w.as_ptr()), None)? })).1
}

pub fn transfer(kind: Transfer, sources: &[PathBuf], dest: &Path, ui: Ui) -> Done {
    if sources.is_empty() {
        return (Report::default(), Ok(()));
    }
    if let Some(s) = sources.iter().find(|s| dest.starts_with(s)) {
        let shown = s.file_name().unwrap_or(s.as_os_str()).to_string_lossy().into_owned();
        return refused(format!("\"{shown}\" can't be put inside itself."));
    }
    let same_folder = sources.iter().all(|s| s.parent() == Some(dest));
    if same_folder && kind == Transfer::Move {
        return (Report::default(), Ok(()));
    }
    // a copy into its own folder makes "name - Copy", as in Explorer
    let flags = if same_folder { FOF_RENAMEONCOLLISION } else { FILEOPERATION_FLAGS(0) };
    perform(ui, flags, |op| unsafe {
        let to = item(dest)?;
        for s in sources {
            let from = item(s)?;
            match kind {
                Transfer::Copy => op.CopyItem(&from, &to, PCWSTR::null(), None)?,
                Transfer::Move => op.MoveItem(&from, &to, PCWSTR::null(), None)?,
            }
        }
        Ok(())
    })
}

/// The same, but quicker where nothing has to be asked. Windows' engine does the rest.
pub fn transfer_fast(kind: Transfer, sources: &[PathBuf], dest: &Path, ui: Ui, care: &crate::fastcopy::Care, progress: crate::archive::Progress) -> Done {
    if kind == Transfer::Copy
        && let Some(done) = crate::fastcopy::copy(sources, dest, care, progress)
    {
        return done;
    }
    // from here on Windows shows how far it is
    progress(u64::MAX, 0);
    transfer(kind, sources, dest, ui)
}

/// To the Recycle Bin. Where there is none (a USB stick, a share), Windows asks before deleting for good.
pub fn recycle(items: &[PathBuf], ui: Ui) -> Done {
    perform(ui, FOFX_RECYCLEONDELETE | FOF_WANTNUKEWARNING, |op| unsafe {
        for p in items {
            op.DeleteItem(&item(p)?, None)?;
        }
        Ok(())
    })
}

pub fn rename(path: &Path, name: &str, ui: Ui) -> Done {
    if let Some(why) = bad_name(name) {
        return refused(why.into());
    }
    let old = path.file_name().unwrap_or_default().to_string_lossy();
    if old == name {
        return (Report::default(), Ok(()));
    }
    let target = path.with_file_name(name);
    // changing only upper and lower case finds the file itself: not a clash
    if old.to_lowercase() != name.to_lowercase() && std::fs::symlink_metadata(verbatim(&target)).is_ok() {
        return refused(format!("\"{name}\" already exists in this folder."));
    }
    let w = wide(name);
    perform(ui, FILEOPERATION_FLAGS(0), |op| Ok(unsafe { op.RenameItem(&item(path)?, PCWSTR(w.as_ptr()), None)? }))
}

/// Makes "New folder" (or "New folder (2)"...) and returns its name.
pub fn new_folder(dir: &Path) -> Result<String, OpError> {
    for n in 1..10_000 {
        let name = if n == 1 { "New folder".to_string() } else { format!("New folder ({n})") };
        match std::fs::create_dir(verbatim(&dir.join(&name))) {
            Ok(()) => return Ok(name),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(OpError::Refused("Couldn't find a free name for the new folder.".into()))
}

/// An empty text file, with the name the program calls such a thing.
pub fn new_text(dir: &Path, name: &str) -> Result<String, OpError> {
    let (path, _) = crate::archive::unique(dir, name, ".txt", crate::archive::create_new).map_err(|e| OpError::Refused(e.to_string()))?;
    Ok(path.file_name().unwrap_or_default().to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn copy_move_rename() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        fs::create_dir_all(a.join("sub")).unwrap();
        fs::create_dir(&b).unwrap();
        fs::write(a.join("sub/x.txt"), "hello").unwrap();
        fs::write(a.join("y.txt"), "why").unwrap();

        transfer(Transfer::Copy, &[a.join("sub"), a.join("y.txt")], &b, Ui::Silent).1.unwrap();
        assert_eq!(fs::read_to_string(b.join("sub/x.txt")).unwrap(), "hello");
        assert!(a.join("y.txt").exists());

        fs::remove_file(b.join("y.txt")).unwrap();
        transfer(Transfer::Move, &[a.join("y.txt")], &b, Ui::Silent).1.unwrap();
        assert!(!a.join("y.txt").exists() && b.join("y.txt").exists());

        transfer(Transfer::Copy, &[b.join("y.txt")], &b, Ui::Silent).1.unwrap();
        assert_eq!(fs::read_dir(&b).unwrap().count(), 3, "a copy beside the original");

        rename(&b.join("y.txt"), "Y.txt", Ui::Silent).1.unwrap();
        assert!(fs::read_dir(&b).unwrap().any(|e| e.unwrap().file_name() == "Y.txt"));
    }

    #[test]
    fn refuses_what_would_lose_files() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a");
        fs::create_dir_all(a.join("in")).unwrap();
        fs::write(d.path().join("one"), "1").unwrap();
        fs::write(d.path().join("two"), "2").unwrap();
        assert!(transfer(Transfer::Move, &[a.clone()], &a.join("in"), Ui::Silent).1.is_err());
        assert!(rename(&d.path().join("one"), "two", Ui::Silent).1.is_err());
        assert!(rename(&d.path().join("one"), r"..\up", Ui::Silent).1.is_err());
        assert_eq!(fs::read_to_string(d.path().join("two")).unwrap(), "2");
        // "one." can exist beside "one", and the shell would delete the wrong one
        fs::write(verbatim(&d.path().join("one.")), "dot").unwrap();
        assert!(recycle(&[d.path().join("one.")], Ui::Silent).1.is_err());
        assert!(d.path().join("one").exists());
        fs::remove_file(verbatim(&d.path().join("one."))).unwrap();
    }

    #[test]
    fn new_folders_get_free_names() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(new_folder(d.path()).unwrap(), "New folder");
        assert_eq!(new_folder(d.path()).unwrap(), "New folder (2)");
    }
}
