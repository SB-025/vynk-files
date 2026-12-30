//! Undo. What an operation did comes from Windows' own report of every item, never from what was asked for.
//! Undoing never overwrites and never deletes for good: copies go to the Recycle Bin, and a name that is taken stops it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_NOT_SAME_DEVICE};
use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem, SIGDN_DESKTOPABSOLUTEPARSING};
use windows::core::{HRESULT, PCWSTR, Ref, Result as WinResult, implement};

use crate::ops::{self, OpError, Ui};
use crate::paths::{verbatim, wide};
use crate::tags;

/// What an operation really did.
#[derive(Debug, Default)]
pub struct Report {
    /// Where each item was, and where it is now.
    pub pairs: Vec<(PathBuf, PathBuf)>,
    /// Items that can't be undone: they replaced something, or were deleted for good.
    pub lost: usize,
    merged: usize,
}

impl Report {
    pub fn of(pairs: Vec<(PathBuf, PathBuf)>) -> Self {
        Self { pairs, ..Self::default() }
    }

    /// Items inside a folder that went as a whole come along with it.
    pub(crate) fn tidy(mut self) -> Self {
        let whole: HashSet<PathBuf> = self.pairs.iter().map(|(from, _)| from.clone()).collect();
        self.pairs.retain(|(from, _)| !from.ancestors().skip(1).any(|a| whole.contains(a)));
        if self.merged > 0 && self.pairs.is_empty() {
            self.lost += self.merged;
        }
        self
    }
}

#[implement(IFileOperationProgressSink)]
pub(crate) struct Sink {
    pub report: Arc<Mutex<Report>>,
    /// Targets that existed before: what lands there replaced something.
    pub taken: Mutex<HashSet<String>>,
}

fn path_of(item: &Ref<IShellItem>) -> Option<PathBuf> {
    unsafe {
        let p = item.as_ref()?.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING).ok()?;
        let s = p.to_hstring().to_os_string();
        CoTaskMemFree(Some(p.0.cast()));
        Some(s.into())
    }
}

fn exists(p: &Path) -> bool {
    std::fs::symlink_metadata(verbatim(p)).is_ok()
}

fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

impl Sink_Impl {
    fn before(&self, item: Ref<IShellItem>, dest: Ref<IShellItem>, name: &PCWSTR) {
        let (Some(from), Some(dir)) = (path_of(&item), path_of(&dest)) else { return };
        let name = if name.is_null() { None } else { Some(unsafe { name.to_hstring() }.to_os_string()) };
        let Some(name) = name.filter(|n| !n.is_empty()).or_else(|| from.file_name().map(Into::into)) else { return };
        let to = dir.join(name);
        if exists(&to) {
            self.taken.lock().insert(key(&to));
        }
    }

    fn after(&self, item: Ref<IShellItem>, hr: HRESULT, new: Ref<IShellItem>) {
        // a skipped item reports success, but nothing new
        if hr.is_err() {
            return;
        }
        let (Some(from), Some(to)) = (path_of(&item), path_of(&new)) else { return };
        let mut r = self.report.lock();
        if self.taken.lock().remove(&key(&to)) && key(&from) != key(&to) {
            if to.is_dir() { r.merged += 1 } else { r.lost += 1 }
        } else {
            r.pairs.push((from, to));
        }
    }
}

impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn StartOperations(&self) -> WinResult<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> WinResult<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> WinResult<()> {
        Ok(())
    }
    fn PostRenameItem(&self, _: u32, item: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> WinResult<()> {
        self.after(item, hr, new);
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, item: Ref<IShellItem>, dest: Ref<IShellItem>, name: &PCWSTR) -> WinResult<()> {
        self.before(item, dest, name);
        Ok(())
    }
    fn PostMoveItem(&self, _: u32, item: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> WinResult<()> {
        self.after(item, hr, new);
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, item: Ref<IShellItem>, dest: Ref<IShellItem>, name: &PCWSTR) -> WinResult<()> {
        self.before(item, dest, name);
        Ok(())
    }
    fn PostCopyItem(&self, _: u32, item: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> WinResult<()> {
        self.after(item, hr, new);
        Ok(())
    }
    fn PreDeleteItem(&self, _: u32, _: Ref<IShellItem>) -> WinResult<()> {
        Ok(())
    }
    fn PostDeleteItem(&self, _: u32, item: Ref<IShellItem>, hr: HRESULT, new: Ref<IShellItem>) -> WinResult<()> {
        if hr.is_ok() && new.is_none() && path_of(&item).is_some_and(|p| !exists(&p)) {
            self.report.lock().lost += 1; // no Recycle Bin there: gone for good
        }
        self.after(item, hr, new);
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> WinResult<()> {
        Ok(())
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<IShellItem>) -> WinResult<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> WinResult<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> WinResult<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> WinResult<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> WinResult<()> {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Move,
    Copy,
    Rename,
    Recycle,
    NewFolder,
    /// A zip file, or a folder unpacked from one.
    Made,
    /// An archive that was changed: where it is, and where the one before it lies in the Recycle Bin.
    Edit,
}

#[derive(Debug)]
struct Step {
    kind: Kind,
    pairs: Vec<(PathBuf, PathBuf)>,
}

/// The operations that can be undone and those that were, the latest last.
#[derive(Default)]
pub struct History {
    steps: Mutex<Vec<Step>>,
    /// For copies the pairs say where the copy was, and where it is in the Recycle Bin.
    undone: Mutex<Vec<Step>>,
}

const KEEP: usize = 100;

fn things(n: usize) -> String {
    if n == 1 { "1 item".into() } else { format!("{n} items") }
}

impl History {
    pub fn add(&self, kind: Kind, pairs: Vec<(PathBuf, PathBuf)>) {
        if pairs.is_empty() {
            return;
        }
        // after something new, what was undone before no longer fits
        self.undone.lock().clear();
        if matches!(kind, Kind::Move | Kind::Rename) {
            tags::moved(&pairs);
        }
        self.keep(kind, pairs);
    }

    fn keep(&self, kind: Kind, pairs: Vec<(PathBuf, PathBuf)>) {
        if pairs.is_empty() {
            return;
        }
        let mut steps = self.steps.lock();
        steps.push(Step { kind, pairs });
        if steps.len() > KEEP {
            steps.remove(0);
        }
    }

    /// Takes back the latest operation and says what was done. Items that could not be taken back stay for another try.
    pub fn undo(&self, ui: Ui) -> Result<String, OpError> {
        let Some(step) = self.steps.lock().pop() else { return Err(OpError::Refused("There's nothing to undo.".into())) };
        let total = step.pairs.len();
        let (mut left, mut first_error, mut again) = (Vec::new(), None, Vec::new());
        if matches!(step.kind, Kind::Copy | Kind::Made) {
            let (there, _): (Vec<_>, Vec<_>) = step.pairs.into_iter().partition(|(_, to)| exists(to));
            let made: Vec<PathBuf> = there.iter().map(|(_, to)| to.clone()).collect();
            if !made.is_empty() {
                let (report, result) = ops::recycle(&made, ui);
                again = report.pairs;
                if let Err(e) = result {
                    left = there.into_iter().filter(|(_, to)| exists(to)).collect();
                    first_error = Some(e);
                }
            }
        } else {
            // backwards: what was moved last may stand in the way of what was moved first
            for (from, to) in step.pairs.into_iter().rev() {
                let mut swapped = None;
                let r = match step.kind {
                    Kind::NewFolder => std::fs::remove_dir(verbatim(&to)).map_err(|_| OpError::Refused("The new folder isn't empty any more, so it was kept.".into())),
                    Kind::Recycle => restore(&from, &to, ui),
                    Kind::Edit => swap(&from, &to, ui).map(|now| swapped = Some(now)),
                    _ => put_back(&from, &to, ui),
                };
                match r {
                    Ok(()) => again.push((from, swapped.unwrap_or(to))),
                    Err(e) => {
                        first_error.get_or_insert(e);
                        left.push((from, to));
                    }
                }
            }
            left.reverse();
            again.reverse();
        }
        let done = total - left.len();
        // a new folder with something in it will not become empty by trying again
        if step.kind != Kind::NewFolder {
            self.keep(step.kind, left);
        }
        if matches!(step.kind, Kind::Move | Kind::Rename) {
            tags::moved(&again.iter().map(|(from, to)| (to.clone(), from.clone())).collect::<Vec<_>>());
        }
        if !again.is_empty() {
            self.undone.lock().push(Step { kind: step.kind, pairs: again });
        }
        if let Some(e) = first_error {
            return Err(if done == 0 { e } else { OpError::Refused(format!("{} of {total} undone. {e}", done)) });
        }
        Ok(match step.kind {
            Kind::Move => format!("Moved {} back.", things(done)),
            Kind::Copy => format!("Undid the copy of {}. The copies are in the Recycle Bin.", things(done)),
            Kind::Made => "Moved it to the Recycle Bin.".into(),
            Kind::Rename if done > 1 => format!("Undid the rename of {}.", things(done)),
            Kind::Rename => "Undid the rename.".into(),
            Kind::Recycle => format!("Restored {}.", things(done)),
            Kind::NewFolder => "Removed the new folder.".into(),
            Kind::Edit => "The archive is as it was before.".into(),
        })
    }

    /// Does again what was undone last. As careful as undo: nothing is replaced.
    pub fn redo(&self, ui: Ui) -> Result<String, OpError> {
        let Some(step) = self.undone.lock().pop() else { return Err(OpError::Refused("There's nothing to redo.".into())) };
        let total = step.pairs.len();
        let (mut done, mut left, mut first_error) = (Vec::new(), Vec::new(), None);
        if step.kind == Kind::Recycle {
            let (there, gone): (Vec<_>, Vec<_>) = step.pairs.into_iter().partition(|(from, _)| exists(from));
            if there.is_empty() {
                return Err(OpError::Refused(format!("{} moved or renamed since, so nothing was deleted.", if gone.len() == 1 { "The item was" } else { "The items were" })));
            }
            let items: Vec<PathBuf> = there.iter().map(|(from, _)| from.clone()).collect();
            let (report, result) = ops::recycle(&items, ui);
            done = report.pairs;
            if let Err(e) = result {
                left = there.into_iter().filter(|(from, _)| exists(from)).collect();
                first_error = Some(e);
            }
        } else {
            for (from, to) in step.pairs {
                let mut swapped = None;
                let r = match step.kind {
                    Kind::Copy | Kind::Made => restore(&from, &to, ui),
                    Kind::NewFolder => std::fs::create_dir(verbatim(&to)).map_err(OpError::from),
                    Kind::Edit => swap(&from, &to, ui).map(|now| swapped = Some(now)),
                    _ => put_back(&to, &from, ui),
                };
                match r {
                    Ok(()) if matches!(step.kind, Kind::Copy | Kind::Made) => done.push((from.clone(), from)),
                    Ok(()) => done.push((from, swapped.unwrap_or(to))),
                    Err(e) => {
                        first_error.get_or_insert(e);
                        left.push((from, to));
                    }
                }
            }
        }
        let n = done.len();
        if matches!(step.kind, Kind::Move | Kind::Rename) {
            tags::moved(&done);
        }
        self.keep(step.kind, done);
        if !left.is_empty() {
            self.undone.lock().push(Step { kind: step.kind, pairs: left });
        }
        if let Some(e) = first_error {
            return Err(if n == 0 { e } else { OpError::Refused(format!("{n} of {total} done again. {e}")) });
        }
        Ok(match step.kind {
            Kind::Move => format!("Moved {} again.", things(n)),
            Kind::Copy => format!("Copied {} again.", things(n)),
            Kind::Made => "Brought it back.".into(),
            Kind::Rename => format!("Renamed {} again.", things(n)),
            Kind::Recycle => format!("Moved {} to the Recycle Bin again.", things(n)),
            Kind::NewFolder => "Made the folder again.".into(),
            Kind::Edit => "Changed the archive again.".into(),
        })
    }
}

pub(crate) fn put_back(from: &Path, to: &Path, ui: Ui) -> Result<(), OpError> {
    let name = from.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let dir = from.parent().unwrap_or(Path::new(""));
    if !exists(to) {
        return Err(OpError::Refused(format!("\"{name}\" was moved or deleted since, so it can't be put back.")));
    }
    if key(from) != key(to) && exists(from) {
        return Err(OpError::Refused(format!("There's another \"{name}\" in its place now.")));
    }
    if !dir.is_dir() {
        return Err(OpError::Refused(format!("The folder \"{name}\" was in doesn't exist any more.")));
    }
    let (a, b) = (wide(verbatim(to)), wide(verbatim(from)));
    // without flags this never replaces a file and never becomes a slow copy
    match unsafe { MoveFileExW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr()), MOVE_FILE_FLAGS(0)) } {
        Ok(()) => Ok(()),
        Err(e) if e.code() == ERROR_NOT_SAME_DEVICE.to_hresult() || e.code() == ERROR_ACCESS_DENIED.to_hresult() => ops::move_as(to, dir, &name, ui),
        Err(e) => Err(e.into()),
    }
}

/// A file and the one before it in the Recycle Bin change places. Returns where the file went.
fn swap(file: &Path, before: &Path, ui: Ui) -> Result<PathBuf, OpError> {
    if !exists(before) {
        return Err(OpError::Refused("The earlier one isn't in the Recycle Bin any more.".into()));
    }
    let (report, result) = ops::recycle(&[file.to_path_buf()], ui);
    let now = report.pairs.first().map(|p| p.1.clone());
    if let (Err(e), None) = (result, &now) {
        return Err(e);
    }
    let r = restore(file, before, ui);
    if let (Err(_), Some(now)) = (&r, &now) {
        let _ = restore(file, now, ui);
    }
    r?;
    now.ok_or_else(|| OpError::Refused("The earlier archive is back.".into()))
}

/// From the Recycle Bin: the item is `$R...` there, beside a small `$I...` that says where it came from.
pub(crate) fn restore(from: &Path, bin: &Path, ui: Ui) -> Result<(), OpError> {
    let name = bin.file_name().unwrap_or_default().to_string_lossy().into_owned();
    put_back(from, bin, ui).map_err(|e| if exists(bin) { e } else { OpError::Refused("It isn't in the Recycle Bin any more.".into()) })?;
    if let Some(rest) = name.strip_prefix("$R") {
        let _ = std::fs::remove_file(verbatim(&bin.with_file_name(format!("$I{rest}"))));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{Transfer, new_folder, recycle, rename, transfer};
    use std::fs;

    const UI: Ui = Ui::Silent;

    #[test]
    fn move_rename_copy_and_back() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s.replace('/', "\\"));
        fs::create_dir_all(p("a/sub")).unwrap();
        fs::create_dir(p("b")).unwrap();
        fs::write(p("a/sub/x"), "x").unwrap();
        fs::write(p("a/y.txt"), "y").unwrap();
        let h = History::default();

        let (r, ok) = transfer(Transfer::Move, &[p("a/sub"), p("a/y.txt")], &p("b"), UI);
        ok.unwrap();
        assert_eq!(r.pairs.len(), 2, "{r:?}");
        h.add(Kind::Move, r.pairs);
        let (r, ok) = rename(&p("b/y.txt"), "Z.txt", UI);
        ok.unwrap();
        h.add(Kind::Rename, r.pairs);
        let (r, ok) = transfer(Transfer::Copy, &[p("b/Z.txt")], &p("b"), UI);
        ok.unwrap();
        assert_eq!((r.pairs.len(), r.lost), (1, 0), "{r:?}");
        let copy = r.pairs[0].1.clone();
        assert!(copy.exists() && copy != p("b/Z.txt"));
        h.add(Kind::Copy, r.pairs);

        // the copy goes to the Recycle Bin; take it out again so that the test leaves nothing there
        let (r, ok) = recycle(&[copy.clone()], UI);
        ok.unwrap();
        let bin = r.pairs[0].1.clone();
        restore(&copy, &bin, UI).unwrap();
        assert!(copy.exists() && !bin.exists());
        fs::remove_file(&copy).unwrap();
        h.undo(UI).unwrap();

        h.undo(UI).unwrap();
        assert!(p("b/y.txt").exists());
        h.undo(UI).unwrap();
        assert_eq!(fs::read_to_string(p("a/sub/x")).unwrap(), "x");
        assert!(p("a/y.txt").exists() && fs::read_dir(p("b")).unwrap().next().is_none());
        assert!(h.undo(UI).is_err(), "nothing left");
    }

    #[test]
    fn delete_and_restore() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("dir")).unwrap();
        fs::write(d.path().join("dir/in"), "in").unwrap();
        fs::write(d.path().join("f.txt"), "f").unwrap();
        let h = History::default();
        let (r, ok) = recycle(&[d.path().join("dir"), d.path().join("f.txt")], UI);
        ok.unwrap();
        assert_eq!((r.pairs.len(), r.lost), (2, 0), "{r:?}");
        assert!(!d.path().join("dir").exists());
        h.add(Kind::Recycle, r.pairs);
        h.undo(UI).unwrap();
        assert_eq!(fs::read_to_string(d.path().join("dir/in")).unwrap(), "in");
        assert_eq!(fs::read_to_string(d.path().join("f.txt")).unwrap(), "f");
        h.redo(UI).unwrap();
        assert!(!d.path().join("dir").exists() && !d.path().join("f.txt").exists());
        h.undo(UI).unwrap();
        assert_eq!(fs::read_to_string(d.path().join("dir/in")).unwrap(), "in");
    }

    #[test]
    fn redo_copies_and_folders() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s);
        fs::create_dir(p("b")).unwrap();
        fs::write(p("f"), "f").unwrap();
        let h = History::default();
        let (r, ok) = transfer(Transfer::Copy, &[p("f")], &p("b"), UI);
        ok.unwrap();
        h.add(Kind::Copy, r.pairs);
        h.undo(UI).unwrap();
        assert!(!p("b").join("f").exists());
        h.redo(UI).unwrap();
        assert_eq!(fs::read_to_string(p("b").join("f")).unwrap(), "f");
        assert!(h.redo(UI).is_err(), "only once");
        // take the copy out of the Recycle Bin again, so that the test leaves nothing there
        h.undo(UI).unwrap();
        h.redo(UI).unwrap();
        let made = new_folder(d.path()).unwrap();
        h.add(Kind::NewFolder, vec![(p(&made), p(&made))]);
        h.undo(UI).unwrap();
        assert!(!p(&made).exists());
        h.redo(UI).unwrap();
        assert!(p(&made).is_dir());
        h.undo(UI).unwrap();
        h.add(Kind::Rename, vec![(p("f"), p("f"))]);
        assert!(h.redo(UI).is_err(), "something new came after");
    }

    #[test]
    fn undo_never_overwrites() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s);
        fs::write(p("old"), "mine").unwrap();
        let h = History::default();
        let (r, ok) = rename(&p("old"), "new", UI);
        ok.unwrap();
        h.add(Kind::Rename, r.pairs);
        fs::write(p("old"), "someone else's").unwrap();
        assert!(h.undo(UI).is_err());
        assert_eq!((fs::read_to_string(p("old")).unwrap(), fs::read_to_string(p("new")).unwrap()), ("someone else's".into(), "mine".into()));
        // out of the way: the same undo works now
        fs::remove_file(p("old")).unwrap();
        h.undo(UI).unwrap();
        assert_eq!(fs::read_to_string(p("old")).unwrap(), "mine");

        let made = new_folder(d.path()).unwrap();
        fs::write(p(&made).join("kept"), "").unwrap();
        h.add(Kind::NewFolder, vec![(p(&made), p(&made))]);
        assert!(h.undo(UI).is_err() && p(&made).join("kept").exists());
    }

    #[test]
    fn a_replaced_file_is_not_called_undoable() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s);
        fs::create_dir(p("b")).unwrap();
        fs::write(p("f"), "new").unwrap();
        fs::write(p("b/f"), "old").unwrap();
        // silently, Windows answers its own question with "replace"
        let (r, ok) = transfer(Transfer::Copy, &[p("f")], &p("b"), UI);
        if ok.is_ok() && fs::read_to_string(p("b/f")).unwrap() == "new" {
            assert_eq!((r.pairs.len(), r.lost), (0, 1), "{r:?}");
        }
    }
}
