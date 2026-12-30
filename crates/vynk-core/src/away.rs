//! Everything that looks like a folder but isn't one on the disk: archives, connections and phones. One way to read, borrow and change them.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime};

use parking_lot::Mutex;

use crate::archive::{Progress, ZipError};
use crate::entry::Entry;
use crate::ops::{OpError, Ui};
use crate::paths::bad_name;
use crate::repack::{self, Change};
use crate::{bin, packed, phone, remote};

type Res<T> = Result<T, ZipError>;

enum Spot {
    Archive(PathBuf, PathBuf),
    Remote(String, String),
    Phone(String, String),
    Bin,
}

fn spot(path: &Path) -> Option<Spot> {
    if bin::is(path) {
        return Some(Spot::Bin);
    }
    if let Some((n, i)) = remote::split(path) {
        return Some(Spot::Remote(n, i));
    }
    if let Some((n, i)) = phone::split(path) {
        return Some(Spot::Phone(n, i));
    }
    packed::split(path).map(|(f, i)| Spot::Archive(f, i))
}

/// A connection or a phone: the path to the top of it.
pub fn far(path: &Path) -> Option<PathBuf> {
    match spot(path)? {
        Spot::Remote(n, _) => Some(Path::new(remote::ROOT).join(n)),
        Spot::Phone(n, _) => Some(Path::new(phone::ROOT).join(n)),
        Spot::Bin => Some(bin::PLACE.into()),
        Spot::Archive(..) => None,
    }
}

/// Whether a folder with this path is read here and not from the disk.
pub fn is_place(path: &Path) -> bool {
    spot(path).is_some()
}

/// Whether the path is of something that isn't on the disk as a file. An archive itself is.
pub fn within(path: &Path) -> bool {
    match spot(path) {
        Some(Spot::Archive(_, i)) => !i.as_os_str().is_empty(),
        s => s.is_some(),
    }
}

fn to_zip(e: OpError) -> ZipError {
    match e {
        OpError::Cancelled => ZipError::Cancelled,
        e => ZipError::Refused(e.to_string()),
    }
}

fn no(why: impl Into<String>) -> ZipError {
    ZipError::Refused(why.into())
}

/// What is in such a folder. None for one on the disk.
pub fn list(path: &Path) -> Option<Result<Vec<Entry>, String>> {
    Some(match spot(path)? {
        Spot::Archive(f, i) => packed::open(&f).map_err(|e| e.to_string()).and_then(|p| p.list(&i).ok_or_else(|| "This folder isn't in the archive any more.".into())),
        Spot::Remote(n, i) => remote::list(&n, &i).map_err(|e| e.to_string()),
        Spot::Phone(n, i) => phone::list(&n, &i).map_err(|e| e.to_string()),
        Spot::Bin => Ok(bin::list()),
    })
}

/// Tells one state of a thing from another.
#[derive(PartialEq, Clone, Debug)]
enum Stamp {
    File(u64, i64),
    Seen(remote::Seen),
    /// A phone doesn't tell: good for a short while.
    Until(Instant),
}

fn stamp(path: &Path) -> Res<Stamp> {
    Ok(match spot(path) {
        Some(Spot::Archive(f, _)) => packed::stamp(&f).map(|s| Stamp::File(s.0, s.1))?,
        Some(Spot::Remote(n, i)) => Stamp::Seen(remote::seen(&n, &i).map_err(to_zip)?),
        _ => Stamp::Until(Instant::now() + Duration::from_secs(120)),
    })
}

fn fits(then: &Stamp, now: &Stamp) -> bool {
    if let Stamp::Until(t) = then { *t > Instant::now() } else { then == now }
}

type Lent = (Vec<PathBuf>, Stamp, Vec<PathBuf>);
static LENT: Mutex<Vec<Lent>> = Mutex::new(Vec::new());

/// Copies items into a folder of ours, for opening them or handing them on. All are from one folder.
/// The same copies are still there the next time, while the originals stay as they are.
pub fn borrow(paths: &[PathBuf], progress: Progress) -> Res<Vec<PathBuf>> {
    let first = paths.first().ok_or_else(|| no("Nothing is selected."))?;
    let now = stamp(first)?;
    if let Some((.., at)) = LENT.lock().iter().find(|(p, s, at)| p == paths && fits(s, &now) && at.iter().all(|a| a.exists())) {
        return Ok(at.clone());
    }
    let to = packed::new_room()?;
    let r = fetch(paths, &to, progress);
    if r.is_err() {
        let _ = std::fs::remove_dir_all(&to);
    }
    if let Ok(at) = &r {
        let mut lent = LENT.lock();
        lent.retain(|(p, ..)| p != paths);
        lent.push((paths.to_vec(), now, at.clone()));
        if lent.len() > 50 {
            lent.remove(0);
        }
    }
    r
}

fn fetch(paths: &[PathBuf], to: &Path, progress: Progress) -> Res<Vec<PathBuf>> {
    let gone = || no("This isn't there any more, or was moved.");
    match spot(&paths[0]).ok_or_else(gone)? {
        Spot::Bin => Err(gone()),
        Spot::Archive(f, _) => {
            let items: Vec<PathBuf> = paths.iter().filter_map(|p| p.strip_prefix(&f).ok().map(Into::into)).collect();
            packed::open(&f)?.take_out(&items, to, progress)
        }
        Spot::Remote(..) => {
            let mut out = Vec::new();
            for p in paths {
                let (n, i) = remote::split(p).ok_or_else(gone)?;
                // the name has to be one that Windows can keep
                let at = to.join(crate::archive::inside(i.rsplit('/').next().unwrap_or(&n)).ok_or_else(gone)?);
                remote::download(&n, &i, &at, progress).map_err(to_zip)?;
                out.push(at);
            }
            Ok(out)
        }
        Spot::Phone(n, _) => {
            let items: Vec<String> = paths.iter().filter_map(|p| phone::split(p).map(|s| s.1)).collect();
            progress(0, 0);
            phone::download(&n, &items, to, Ui::Silent).map_err(to_zip)?;
            let out: Vec<PathBuf> = std::fs::read_dir(to).map_err(|e| no(e.to_string()))?.flatten().map(|e| to.join(e.file_name())).collect();
            if out.len() == items.len() { Ok(out) } else { Err(no("Not everything could be copied from the phone. Unlock it and try again.")) }
        }
    }
}

/// Items as real files: those that aren't on the disk are fetched first.
pub fn real(paths: Vec<PathBuf>, progress: Progress) -> Res<Vec<PathBuf>> {
    if paths.first().is_some_and(|p| within(p)) { borrow(&paths, progress) } else { Ok(paths) }
}

/// A copy of one file to look at. The same one again while the original stays as it is.
pub fn look(path: &Path, progress: Progress) -> Res<PathBuf> {
    static ONE: Mutex<()> = Mutex::new(());
    // one after another, so two requests for one file don't fetch it twice
    let _one = ONE.lock();
    if let Some(Spot::Remote(n, i)) = spot(path)
        && remote::seen(&n, &i).map_err(to_zip)?.dir
    {
        return Err(no("This is a folder."));
    }
    let at = borrow(&[path.into()], progress)?.remove(0);
    if at.is_dir() { Err(no("This is a folder.")) } else { Ok(at) }
}

// ------------------------------------------------------------------------------------------------ copies that were changed

/// A copy that was opened in a program. When it is saved there, the original can be brought up to date.
struct Out {
    id: u32,
    copy: PathBuf,
    origin: PathBuf,
    from: Stamp,
    state: (u64, Option<SystemTime>),
    /// Changed at the last look; told only when it then stays as it is.
    moving: bool,
}
static OUT: Mutex<Vec<Out>> = Mutex::new(Vec::new());

fn state(p: &Path) -> Option<(u64, Option<SystemTime>)> {
    std::fs::metadata(p).ok().map(|m| (m.len(), m.modified().ok()))
}

/// Keeps an eye on a copy that is opened, when what it came from can be changed.
pub fn opened(copy: &Path, origin: &Path) {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let fixed = matches!(spot(origin), Some(Spot::Archive(f, _)) if repack::fixed(&f).is_some() || packed::open(&f).is_ok_and(|p| p.secret()));
    let (Some(state), Ok(from)) = (state(copy), stamp(origin)) else { return };
    if fixed {
        // the program that opens it then says itself that it can't be saved
        if let Ok(m) = std::fs::metadata(copy) {
            let mut p = m.permissions();
            p.set_readonly(true);
            let _ = std::fs::set_permissions(copy, p);
        }
        return;
    }
    let mut out = OUT.lock();
    if !out.iter().any(|o| o.copy == copy) {
        out.push(Out { id: NEXT.fetch_add(1, Ordering::Relaxed), copy: copy.into(), origin: origin.into(), from, state, moving: false });
    }
}

/// The copies that were saved since the last call: number and original.
pub fn saved() -> Vec<(u32, PathBuf)> {
    let mut told = Vec::new();
    for o in OUT.lock().iter_mut() {
        // for a moment it may be gone while a program saves it
        let Some(now) = state(&o.copy) else { continue };
        if now != o.state {
            (o.state, o.moving) = (now, true);
        } else if o.moving {
            o.moving = false;
            told.push((o.id, o.origin.clone()));
        }
    }
    told
}

/// Puts a saved copy in the original's place. Refused when that was changed by someone else meanwhile.
pub fn bring_back(id: u32, ui: Ui, progress: Progress) -> Result<Vec<(PathBuf, PathBuf)>, OpError> {
    let (copy, origin, from) = OUT.lock().iter().find(|o| o.id == id).map(|o| (o.copy.clone(), o.origin.clone(), o.from.clone())).ok_or(OpError::Cancelled)?;
    let changed = || OpError::Refused("The original was changed by someone else meanwhile, so it wasn't replaced. Your version is still open; save it under another name.".into());
    let pairs = match spot(&origin) {
        Some(Spot::Archive(f, i)) => {
            // other changes to the archive are fine as long as this file is still in it
            repack::change(&f, &Change::Replace(i, copy), ui, progress)?
        }
        Some(Spot::Remote(n, i)) => {
            let dir = i.rsplit_once('/').map_or("", |s| s.0);
            remote::list(&n, dir)?;
            if !fits(&from, &stamp(&origin).map_err(|_| changed())?) {
                return Err(changed());
            }
            remote::replace(&n, &i, &copy, progress)?;
            remote::list(&n, dir)?;
            Vec::new()
        }
        Some(Spot::Phone(n, i)) => {
            let dir = i.rsplit_once('/').map_or("", |s| s.0);
            phone::upload(&[copy], &n, dir, ui)?;
            Vec::new()
        }
        Some(Spot::Bin) | None => return Err(changed()),
    };
    if let (Ok(now), Some(o)) = (stamp(&origin), OUT.lock().iter_mut().find(|o| o.id == id)) {
        o.from = now;
    }
    LENT.lock().retain(|(p, ..)| !p.contains(&origin));
    Ok(pairs)
}

// ------------------------------------------------------------------------------------------------ changes

pub enum Act {
    /// To the Recycle Bin with the old archive; for good anywhere else.
    Delete(Vec<PathBuf>),
    Rename(PathBuf, String),
    /// Real files, into a folder.
    Add(Vec<PathBuf>, PathBuf),
    Folder(PathBuf),
}

/// Changes something that isn't on the disk. What it returns is for undo, and empty where there is none.
pub fn act(act: Act, ui: Ui, progress: Progress) -> Result<Vec<(PathBuf, PathBuf)>, OpError> {
    let place = match &act {
        Act::Delete(items) => items.first().map(PathBuf::as_path),
        Act::Rename(p, _) | Act::Add(_, p) | Act::Folder(p) => Some(p.as_path()),
    };
    let gone = || OpError::Refused("This isn't there any more, or was moved.".into());
    if let Act::Rename(_, name) = &act
        && let Some(why) = bad_name(name)
    {
        return Err(OpError::Refused(why.into()));
    }
    match place.and_then(spot).ok_or_else(gone)? {
        Spot::Bin => return Err(OpError::Refused("This can't be done in the Recycle Bin.".into())),
        Spot::Archive(f, i) => {
            let change = match act {
                Act::Delete(items) => Change::Remove(items.iter().filter_map(|p| p.strip_prefix(&f).ok().map(Into::into)).collect()),
                Act::Rename(_, name) => Change::Rename(i, name),
                Act::Add(files, _) => Change::Add(files, i),
                Act::Folder(_) => Change::Folder(i),
            };
            return repack::change(&f, &change, ui, progress);
        }
        Spot::Remote(n, i) => match act {
            Act::Delete(items) => {
                for p in &items {
                    remote::delete(&n, &remote::split(p).ok_or_else(gone)?.1, progress)?;
                }
            }
            Act::Rename(_, name) => remote::rename(&n, &i, &name, progress)?,
            Act::Add(files, _) => remote::upload(&files, &n, &i, progress)?,
            Act::Folder(_) => remote::new_folder(&n, &i)?,
        },
        Spot::Phone(n, i) => match act {
            Act::Delete(items) => phone::delete(&n, &items.iter().filter_map(|p| phone::split(p).map(|s| s.1)).collect::<Vec<_>>(), ui)?,
            Act::Rename(_, name) => phone::rename(&n, &i, &name, ui)?,
            Act::Add(files, _) => phone::upload(&files, &n, &i, ui)?,
            Act::Folder(_) => {
                let (dir, name) = i.rsplit_once('/').ok_or_else(|| OpError::Refused("Open the phone's storage first.".into()))?;
                phone::new_folder(&n, dir, name, ui)?;
            }
        },
    }
    Ok(Vec::new())
}

/// The first free name for a new folder.
pub fn new_name(dir: &Path) -> Result<String, String> {
    let names: Vec<String> = list(dir).ok_or("This folder isn't there any more.")??.into_iter().map(|e| e.name.to_lowercase()).collect();
    Ok((1..).map(|n| if n == 1 { "New folder".to_string() } else { format!("New folder ({n})") }).find(|n| !names.contains(&n.to_lowercase())).unwrap_or_default())
}
