//! Copying many files at once. Windows' engine copies one after another, and takes long over many small ones.
//!
//! It only ever makes new things: when anything of the same name is there, or anything is out of the ordinary (links,
//! files that are only online, encrypted ones, too little space, no permission), it does nothing and Windows' engine does it all,
//! with its questions. Each file is copied by Windows' own `CopyFileEx`, so dates, attributes and marks come along.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use windows::Win32::Foundation::{ERROR_REQUEST_ABORTED, ERROR_SHARING_VIOLATION, FILETIME, HANDLE};
use windows::Win32::Storage::FileSystem::{
    COPY_FILE_FAIL_IF_EXISTS, CopyFileExW, FILE_FLAGS_AND_ATTRIBUTES, GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumeInformationW, GetVolumePathNameW, LPPROGRESS_ROUTINE_CALLBACK_REASON, SetFileAttributesW,
    SetFileTime,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_PROPERTY_QUERY, StorageDeviceSeekPenaltyProperty};
use windows::core::PCWSTR;

use crate::archive::Progress;
use crate::entry::Entry;
use crate::listing::list_dir;
use crate::ops::OpError;
use crate::paths::{shell_safe, verbatim, wide};
use crate::undo::Report;

/// Links, files that are only online, encrypted files.
const UNUSUAL: u32 = 0x400 | 0x1000 | 0x4000 | 0x4_0000 | 0x40_0000;
/// Read-only, hidden, system: what a folder can carry over.
const CARRIED: u32 = 0x1 | 0x2 | 0x4;

struct Item {
    from: PathBuf,
    to: PathBuf,
    size: u64,
    modified: i64,
    attrs: u32,
}

#[derive(Default)]
struct Plan {
    /// From the top down.
    folders: Vec<Item>,
    files: Vec<Item>,
    total: u64,
}

fn plan(sources: &[PathBuf], dest: &Path, progress: Progress) -> Result<Option<Plan>, OpError> {
    let mut names = HashSet::new();
    let mut p = Plan::default();
    for s in sources {
        let Some(name) = s.file_name() else { return Ok(None) };
        let to = dest.join(name);
        let free = matches!(std::fs::symlink_metadata(verbatim(&to)), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
        if !free || !shell_safe(s) || dest.starts_with(s) || !names.insert(name.to_string_lossy().to_lowercase()) {
            return Ok(None);
        }
        let Ok(meta) = std::fs::symlink_metadata(verbatim(s)) else { return Ok(None) };
        let attrs = std::os::windows::fs::MetadataExt::file_attributes(&meta);
        let item = Item { from: s.clone(), to, size: meta.len(), modified: crate::library::millis(&meta), attrs };
        if attrs & UNUSUAL != 0 {
            return Ok(None);
        }
        if meta.is_dir() { p.folders.push(item) } else { p.files.push(item) }
    }
    let mut at = 0;
    while at < p.folders.len() {
        if !progress(0, 0) {
            return Err(OpError::Cancelled);
        }
        let (from, to) = (p.folders[at].from.clone(), p.folders[at].to.clone());
        at += 1;
        let mut found: Vec<Entry> = Vec::new();
        if list_dir(&from, 1024, &|| false, &mut |b| found.extend(b)).is_err() || found.iter().any(|e| e.attrs & UNUSUAL != 0) {
            return Ok(None);
        }
        for e in found {
            let item = Item { from: e.path(&from), to: e.path(&to), size: e.size, modified: e.modified, attrs: e.attrs };
            if e.is_dir() { p.folders.push(item) } else { p.files.push(item) }
        }
    }
    p.total = p.files.iter().map(|f| f.size).sum();
    Ok(Some(p))
}

/// The drive or share a path is on, such as `C:\`.
fn volume(p: &Path) -> Option<Vec<u16>> {
    let mut buf = vec![0u16; 300];
    unsafe { GetVolumePathNameW(PCWSTR(wide(p).as_ptr()), &mut buf).ok()? };
    Some(buf)
}

/// How many files at a time are good for a drive. A head that moves would only run back and forth.
fn lanes(p: &Path) -> usize {
    let Some(v) = volume(p) else { return 1 };
    match unsafe { GetDriveTypeW(PCWSTR(v.as_ptr())) } {
        3 => {}
        4 => return 4,
        _ => return 1, // a stick or a card
    }
    let root = String::from_utf16_lossy(&v[..v.iter().position(|&u| u == 0).unwrap_or(0)]);
    let Ok(drive) = std::fs::OpenOptions::new().access_mode(0).open(format!(r"\\.\{}", root.trim_end_matches('\\'))) else { return 1 };
    let ask = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceSeekPenaltyProperty, QueryType: PropertyStandardQuery, AdditionalParameters: [0] };
    let mut answer = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
    let r = unsafe {
        DeviceIoControl(HANDLE(drive.as_raw_handle()), IOCTL_STORAGE_QUERY_PROPERTY, Some((&raw const ask).cast()), size_of_val(&ask) as u32, Some((&raw mut answer).cast()), size_of_val(&answer) as u32, None, None)
    };
    if r.is_err() || answer.IncursSeekPenalty { 1 } else { std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(4, 8) }
}

/// One file of each folder in turn: writers in the same folder only wait for each other (measured with `examples/smallcopy.rs`).
fn spread(files: &mut Vec<Item>) {
    let mut turns = HashMap::new();
    let mut keyed: Vec<(usize, Item)> = std::mem::take(files)
        .into_iter()
        .map(|f| {
            let turn = turns.entry(f.to.parent().map(Path::to_path_buf)).or_insert(0usize);
            *turn += 1;
            (*turn, f)
        })
        .collect();
    keyed.sort_by_key(|(turn, _)| *turn); // keeps the order of the folders within a turn
    files.extend(keyed.into_iter().map(|(_, f)| f));
}

/// How many bytes still fit where a folder is.
pub(crate) fn room(p: &Path) -> Option<u64> {
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(PCWSTR(wide(p).as_ptr()), Some(&mut free), None, None).ok()? };
    Some(free)
}

pub(crate) fn hide(p: &Path) {
    let _ = unsafe { SetFileAttributesW(PCWSTR(wide(verbatim(p)).as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(0x12)) };
}

/// Whether the target takes it all: room, permission, and files of that size.
fn takes(dest: &Path, plan: &Plan) -> bool {
    let Some(v) = volume(dest) else { return false };
    if room(dest).is_none_or(|free| free < plan.total + (64 << 20)) {
        return false;
    }
    let mut fs = [0u16; 32];
    unsafe {
        if GetVolumeInformationW(PCWSTR(v.as_ptr()), None, None, None, None, Some(&mut fs)).is_err() {
            return false;
        }
    }
    if String::from_utf16_lossy(&fs).starts_with("FAT") && plan.files.iter().any(|f| f.size >= u64::from(u32::MAX)) {
        return false;
    }
    // may files (2) and folders (4) be added here? Opening it for that changes nothing.
    std::fs::OpenOptions::new().access_mode(2 | 4).custom_flags(0x0200_0000).open(verbatim(dest)).is_ok()
}

struct Shared {
    done: AtomicU64,
    stop: AtomicI32,
    /// While `progress` is asked. It pauses the copy by not answering.
    held: AtomicBool,
}
impl Shared {
    fn wait(&self) {
        while self.held.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

unsafe extern "system" fn moved(_: i64, now: i64, _: i64, _: i64, _: u32, _: LPPROGRESS_ROUTINE_CALLBACK_REASON, _: HANDLE, _: HANDLE, data: *const c_void) -> windows::Win32::Storage::FileSystem::COPYPROGRESSROUTINE_PROGRESS {
    // SAFETY: `data` is the pair that `copy_one` holds until the call returns
    let (shared, before) = unsafe { &*data.cast::<(&Shared, AtomicU64)>() };
    let now = now as u64;
    shared.done.fetch_add(now.saturating_sub(before.swap(now, Ordering::Relaxed)), Ordering::Relaxed);
    shared.wait();
    windows::Win32::Storage::FileSystem::COPYPROGRESSROUTINE_PROGRESS(u32::from(shared.stop.load(Ordering::Relaxed) != 0))
}

fn copy_one(f: &Item, shared: &Shared) -> windows::core::Result<()> {
    let (from, to) = (wide(verbatim(&f.from)), wide(verbatim(&f.to)));
    let data = (shared, AtomicU64::new(0));
    let r = unsafe { CopyFileExW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), Some(moved), Some((&raw const data).cast()), Some(shared.stop.as_ptr().cast()), COPY_FILE_FAIL_IF_EXISTS) };
    let told = data.1.load(Ordering::Relaxed);
    if r.is_ok() {
        shared.done.fetch_add(f.size.saturating_sub(told), Ordering::Relaxed);
    } else {
        shared.done.fetch_sub(told, Ordering::Relaxed);
    }
    r
}

/// Dates and attributes of a folder, once everything is in it.
fn finish_folder(f: &Item) {
    let to = verbatim(&f.to);
    if let Ok(h) = std::fs::OpenOptions::new().access_mode(0x100).custom_flags(FILE_FLAGS_AND_ATTRIBUTES(0x0200_0000).0).open(&to) {
        let t = ((f.modified + 11_644_473_600_000).max(0) as u64) * 10_000;
        let t = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
        let _ = unsafe { SetFileTime(HANDLE(h.as_raw_handle()), None, None, Some(&t)) };
    }
    if f.attrs & CARRIED != 0 {
        let _ = unsafe { SetFileAttributesW(PCWSTR(wide(&to).as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(f.attrs & CARRIED | 0x10)) };
    }
}

/// Copies everything into `dest`. None when this isn't for it and nothing was done.
pub fn copy(sources: &[PathBuf], dest: &Path, progress: Progress) -> Option<(Report, Result<(), OpError>)> {
    let mut plan = match plan(sources, dest, progress) {
        Ok(p) => p.filter(|p| takes(dest, p))?,
        Err(e) => return Some((Report::default(), Err(e))),
    };
    let shared = Shared { done: AtomicU64::new(0), stop: AtomicI32::new(0), held: AtomicBool::new(false) };
    let wrong: Mutex<Vec<(PathBuf, String)>> = Mutex::default();
    let mut lost: HashSet<&Path> = HashSet::new();
    for f in &plan.folders {
        if let Err(e) = std::fs::create_dir(verbatim(&f.to)) {
            wrong.lock().push((f.from.clone(), e.to_string()));
            lost.insert(&f.to);
        }
    }
    let next = AtomicUsize::new(0);
    let over = &AtomicBool::new(false);
    let lanes = lanes(dest).min(sources.first().map_or(1, |s| lanes(s))).min(plan.files.len().max(1));
    if lanes > 1 {
        spread(&mut plan.files);
    }
    std::thread::scope(|s| {
        let work = || {
            loop {
                shared.wait();
                if shared.stop.load(Ordering::Relaxed) != 0 {
                    return;
                }
                let Some(f) = plan.files.get(next.fetch_add(1, Ordering::Relaxed)) else { return };
                let mut r = copy_one(f, &shared);
                if r.as_ref().is_err_and(|e| e.code() == ERROR_SHARING_VIOLATION.to_hresult()) {
                    std::thread::sleep(Duration::from_millis(200)); // a virus scanner, often
                    r = copy_one(f, &shared);
                }
                if let Err(e) = r
                    && e.code() != ERROR_REQUEST_ABORTED.to_hresult()
                {
                    wrong.lock().push((f.from.clone(), e.message()));
                }
            }
        };
        let hands: Vec<_> = (0..lanes).map(|_| s.spawn(work)).collect();
        let watcher = std::thread::current();
        s.spawn(move || {
            hands.into_iter().for_each(|h| drop(h.join()));
            over.store(true, Ordering::Release);
            watcher.unpark();
        });
        while !over.load(Ordering::Acquire) {
            shared.held.store(true, Ordering::Release);
            if !progress(shared.done.load(Ordering::Relaxed), plan.total) {
                shared.stop.store(1, Ordering::Relaxed);
            }
            shared.held.store(false, Ordering::Release);
            std::thread::park_timeout(Duration::from_millis(50));
        }
    });
    // from the inside out: a folder's date changes with what is put in it
    plan.folders.iter().rev().filter(|f| !lost.contains(f.to.as_path())).for_each(finish_folder);
    let pairs = sources.iter().filter_map(|s| Some((s.clone(), dest.join(s.file_name()?)))).filter(|(_, to)| std::fs::symlink_metadata(verbatim(to)).is_ok()).collect();
    let wrong = wrong.into_inner();
    let result = if shared.stop.load(Ordering::Relaxed) != 0 {
        Err(OpError::Cancelled)
    } else if let Some((p, why)) = wrong.first() {
        let more = if wrong.len() > 1 { format!(" and {} more", wrong.len() - 1) } else { String::new() };
        Err(OpError::Refused(format!("\"{}\"{more} couldn't be copied: {}", p.file_name().unwrap_or_default().to_string_lossy(), why.trim())))
    } else {
        Ok(())
    };
    Some((Report::of(pairs), result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{Transfer, Ui, transfer};
    use std::fs;
    use std::time::Instant;

    #[test]
    fn waits_while_it_is_paused() {
        let d = tempfile::tempdir().unwrap();
        let (from, to) = (d.path().join("many"), d.path().join("to"));
        fs::create_dir_all(&from).unwrap();
        fs::create_dir(&to).unwrap();
        (0..3000).for_each(|i| fs::write(from.join(format!("{i}.txt")), "x".repeat(2000)).unwrap());
        let there = || fs::read_dir(to.join("many")).map_or(0, Iterator::count);
        let mut seen = None;
        let (_, ok) = copy(&[from], &to, &mut |done, total| {
            if seen.is_none() && done > 0 && done < total {
                std::thread::sleep(Duration::from_millis(300)); // what was begun is finished
                let before = there();
                std::thread::sleep(Duration::from_millis(500));
                seen = Some((before, there()));
            }
            true
        })
        .unwrap();
        ok.unwrap();
        let (before, after) = seen.expect("it was paused in the middle");
        assert!(before == after && before < 3000, "{before} {after}");
        assert_eq!(there(), 3000);
    }

    #[test]
    fn copies_it_all_and_never_over_anything() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s.replace('/', "\\"));
        fs::create_dir_all(p("a/deep/empty")).unwrap();
        fs::create_dir(p("b")).unwrap();
        fs::write(p("a/deep/ünï.txt"), "text").unwrap();
        fs::write(p("a/deep/ünï.txt:Zone.Identifier"), "[ZoneTransfer]\r\nZoneId=3").unwrap();
        let big: Vec<u8> = (0..5_000_000u32).map(|i| (i * 7 % 251) as u8).collect();
        fs::write(p("a/big.bin"), &big).unwrap();
        fs::write(p("a/zero"), "").unwrap();
        fs::write(p("one.txt"), "1").unwrap();
        let when = std::time::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
        for (f, dir) in [("one.txt", false), ("a/deep", true)] {
            let mut o = fs::OpenOptions::new();
            o.write(true).custom_flags(if dir { 0x0200_0000 } else { 0 }).open(p(f)).unwrap().set_modified(when).unwrap();
        }
        let mut ro = fs::metadata(p("a/zero")).unwrap().permissions();
        ro.set_readonly(true);
        fs::set_permissions(p("a/zero"), ro).unwrap();
        let mut last = (0, 0);
        let (r, ok) = copy(&[p("a"), p("one.txt")], &p("b"), &mut |a, b| {
            last = (a, b);
            true
        })
        .unwrap();
        ok.unwrap();
        assert_eq!(r.pairs, [(p("a"), p("b/a")), (p("one.txt"), p("b/one.txt"))]);
        assert_eq!(last.1, 5_000_005);
        assert!(fs::read(p("b/a/big.bin")).unwrap() == big && p("b/a/deep/empty").is_dir());
        assert!(fs::read_to_string(p("b/a/deep/ünï.txt:Zone.Identifier")).unwrap().contains("ZoneId=3"), "the mark of a download comes along");
        assert_eq!(fs::metadata(p("b/one.txt")).unwrap().modified().unwrap(), when);
        assert_eq!(fs::metadata(p("b/a/deep")).unwrap().modified().unwrap(), when);
        assert!(fs::metadata(p("b/a/zero")).unwrap().permissions().readonly());

        // for all of these Windows is to ask
        assert!(copy(&[p("one.txt")], &p("b"), &mut |_, _| true).is_none(), "it is there");
        assert!(copy(&[p("one.txt")], d.path(), &mut |_, _| true).is_none(), "beside itself");
        assert!(copy(&[p("a")], &p("a/deep"), &mut |_, _| true).is_none(), "into itself");
        assert!(copy(&[p("b/one.txt"), p("one.txt")], &p("a"), &mut |_, _| true).is_none(), "two of one name");
        assert!(copy(&[p("gone")], &p("b"), &mut |_, _| true).is_none());
        assert!(!p("a/one.txt").exists());

        // a file that can't be read is told; the rest is there
        let _held = fs::OpenOptions::new().read(true).share_mode(0).open(p("a/big.bin")).unwrap();
        fs::create_dir(p("c")).unwrap();
        let (r, e) = copy(&[p("a")], &p("c"), &mut |_, _| true).unwrap();
        assert!(e.unwrap_err().to_string().contains("big.bin") && r.pairs.len() == 1);
        assert!(p("c/a/deep/ünï.txt").exists() && !p("c/a/big.bin").exists());
        for f in ["a/zero", "b/a/zero", "c/a/zero"] {
            let mut may = fs::metadata(p(f)).unwrap().permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            may.set_readonly(false);
            fs::set_permissions(p(f), may).unwrap();
        }
    }

    #[test]
    fn takes_the_folders_in_turn() {
        let item = |to: &str| Item { from: to.into(), to: to.into(), size: 0, modified: 0, attrs: 0 };
        let mut files: Vec<Item> = [r"a\1", r"a\2", r"a\3", r"b\1", r"c\1", r"c\2"].map(item).into();
        spread(&mut files);
        assert_eq!(files.iter().map(|f| f.to.to_str().unwrap()).collect::<Vec<_>>(), [r"a\1", r"b\1", r"c\1", r"a\2", r"c\2", r"a\3"]);
    }

    #[test]
    fn stops() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("to")).unwrap();
        fs::write(d.path().join("big"), vec![7; 80 << 20]).unwrap();
        let (r, e) = copy(&[d.path().join("big")], &d.path().join("to"), &mut |_, total| total == 0).unwrap();
        assert!(matches!(e, Err(OpError::Cancelled)) && r.pairs.is_empty());
        assert!(!d.path().join("to").join("big").exists(), "nothing half copied stays");
    }

    /// `cargo test --release -p vynk-core -- --ignored how_fast --nocapture`
    #[test]
    #[ignore = "a measurement"]
    fn how_fast() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s);
        fs::create_dir(p("a")).unwrap();
        for i in 0..5000 {
            fs::write(p("a").join(format!("{i}.txt")), vec![b'x'; 4000]).unwrap();
        }
        for i in 0..5000 {
            let folder = p("tree").join((i / 100).to_string());
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(format!("{i}.txt")), vec![b'x'; 4000]).unwrap();
        }
        fs::create_dir(p("large")).unwrap();
        fs::write(p("large").join("f"), vec![3; 1 << 30]).unwrap();
        for what in ["a", "tree", "large"] {
            for to in ["ours", "windows", "ours2"] {
                let to = p(&format!("{what}-{to}"));
                fs::create_dir(&to).unwrap();
                let t = Instant::now();
                if to.to_string_lossy().ends_with("windows") {
                    transfer(Transfer::Copy, &[p(what)], &to, Ui::Silent).1.unwrap();
                } else {
                    copy(&[p(what)], &to, &mut |_, _| true).unwrap().1.unwrap();
                }
                println!("{:?} {:?}", to.file_name().unwrap(), t.elapsed());
            }
        }
    }
}
