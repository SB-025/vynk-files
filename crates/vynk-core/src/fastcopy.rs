//! Copying many files at once. Windows' engine copies one after another, and takes long over many small ones.
//!
//! It only ever makes new things: when anything of the same name is there, or anything is out of the ordinary (links,
//! files that are only online, encrypted ones, too little space, no permission), it does nothing and Windows' engine does it all,
//! with its questions. Each file is copied by Windows' own `CopyFileEx`, so dates, attributes and marks come along.
//!
//! A file gets its name only when all of it is there and, if that is wanted, was read back from the disk and compared: until then
//! it is called `~vynk-….part`. A note on the disk says what is being copied. One that is still there at the next start
//! is of a copy that was cut short, by a crash or a power cut, and [`resume`] goes on with it.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::os::windows::fs::OpenOptionsExt;
use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{ERROR_REQUEST_ABORTED, ERROR_SHARING_VIOLATION, FILETIME, HANDLE};
use windows::Win32::Storage::FileSystem::{
    COPY_FILE_FAIL_IF_EXISTS, COPY_FILE_NO_BUFFERING, COPY_FILE_RESTARTABLE, CopyFileExW, FILE_FLAGS_AND_ATTRIBUTES, GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumeInformationW, GetVolumePathNameW, LPPROGRESS_ROUTINE_CALLBACK_REASON, MOVE_FILE_FLAGS, MoveFileExW, SetFileAttributesW,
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

/// From this size on, a file that was cut short goes on where it stopped.
const LARGE: u64 = 256 << 20;
/// What was written this long before a power cut may not have reached the disk.
const FRESH: Duration = Duration::from_secs(300);

/// How careful a copy is.
#[derive(Clone, Default)]
pub struct Care {
    /// Read every copy back and compare it with the original.
    pub check: bool,
    /// Where notes of running copies are kept. Without, a copy can't be gone on with.
    pub notes: Option<PathBuf>,
}

/// A copy that is running, or was cut short.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    pub sources: Vec<PathBuf>,
    pub dest: PathBuf,
    check: bool,
}

/// The notes of copies that run right now.
static RUNNING: Mutex<Vec<String>> = Mutex::new(Vec::new());

impl Note {
    fn file(&self, dir: &Path) -> PathBuf {
        dir.join(format!("{}.json", self.id))
    }
    fn write(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let new = dir.join(format!("{}.new", self.id));
        let mut f = std::fs::File::create(&new)?;
        std::io::Write::write_all(&mut f, &serde_json::to_vec(self)?)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(new, self.file(dir))
    }
    /// What a file is called until it is complete; always the same for the same file.
    fn part(&self, to: &Path) -> PathBuf {
        let name = to.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        to.with_file_name(format!("{PART}{}-{}.part", self.id, &blake3::hash(name.as_bytes()).to_hex()[..16]))
    }
}

const PART: &str = "~vynk-";
/// Whether a name is that of a file that is still being copied.
pub fn is_part(name: &str) -> bool {
    name.starts_with(PART) && name.ends_with(".part")
}

/// The copies that were cut short.
pub fn cut_short(dir: &Path) -> Vec<Note> {
    let Ok(all) = std::fs::read_dir(dir) else { return Vec::new() };
    let running = RUNNING.lock();
    let mut out: Vec<Note> = all.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")).filter_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()).collect();
    out.retain(|n| !running.contains(&n.id));
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Leaves a copy that was cut short as it is. Only what isn't complete goes.
pub fn forget(note: &Note, dir: &Path) {
    let _ = std::fs::remove_file(note.file(dir));
    let ours = format!("{PART}{}-", note.id);
    let mut folders: Vec<PathBuf> = note.sources.iter().filter_map(|s| Some(note.dest.join(s.file_name()?))).collect();
    let sweep = |dir: &Path, folders: Option<&mut Vec<PathBuf>>| {
        let mut found = Vec::new();
        let _ = list_dir(dir, 1024, &|| false, &mut |b| found.extend(b));
        found.iter().filter(|e| !e.is_dir() && e.name.starts_with(&ours) && is_part(&e.name)).for_each(|e| remove(&e.path(dir)));
        if let Some(f) = folders {
            f.extend(found.iter().filter(|e| e.is_dir() && e.attrs & UNUSUAL == 0).map(|e| e.path(dir)));
        }
    };
    sweep(&note.dest, None);
    while let Some(d) = folders.pop() {
        if std::fs::symlink_metadata(verbatim(&d)).is_ok_and(|m| m.is_dir()) {
            sweep(&d, Some(&mut folders));
        }
    }
}

/// Deletes a file that isn't complete.
fn remove(p: &Path) {
    let p = verbatim(p);
    if std::fs::remove_file(&p).is_err() {
        // it may have come along as read-only
        let _ = unsafe { SetFileAttributesW(PCWSTR(wide(&p).as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(0x80)) };
        let _ = std::fs::remove_file(&p);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum To {
    Copy,
    /// It is there already, but may not have reached the disk.
    Compare,
    /// Nothing is to be done.
    Leave,
}

struct Item {
    from: PathBuf,
    to: PathBuf,
    size: u64,
    modified: i64,
    attrs: u32,
    todo: To,
}

enum Why {
    Windows(windows::core::Error),
    Said(String),
    /// The copy isn't like the original.
    Damaged,
    /// Something else has the name now.
    Different,
}
impl From<windows::core::Error> for Why {
    fn from(e: windows::core::Error) -> Self {
        Self::Windows(e)
    }
}
impl From<std::io::Error> for Why {
    fn from(e: std::io::Error) -> Self {
        Self::Windows(e.into())
    }
}
fn stopped() -> Why {
    Why::Windows(ERROR_REQUEST_ABORTED.into())
}

#[derive(Default)]
struct Plan {
    /// From the top down.
    folders: Vec<Item>,
    files: Vec<Item>,
    total: u64,
}

fn plan(sources: &[PathBuf], dest: &Path, again: bool, progress: Progress) -> Result<Option<Plan>, OpError> {
    let mut names = HashSet::new();
    let mut p = Plan::default();
    for s in sources {
        let Some(name) = s.file_name() else { return Ok(None) };
        let to = dest.join(name);
        let free = matches!(std::fs::symlink_metadata(verbatim(&to)), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
        if !(free || again) || !shell_safe(s) || dest.starts_with(s) || !names.insert(name.to_string_lossy().to_lowercase()) {
            return Ok(None);
        }
        let Ok(meta) = std::fs::symlink_metadata(verbatim(s)) else { return Ok(None) };
        let attrs = std::os::windows::fs::MetadataExt::file_attributes(&meta);
        let item = Item { from: s.clone(), to, size: meta.len(), modified: crate::library::millis(&meta), attrs, todo: To::Copy };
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
        for e in found.into_iter().filter(|e| !is_part(&e.name)) {
            let item = Item { from: e.path(&from), to: e.path(&to), size: e.size, modified: e.modified, attrs: e.attrs, todo: To::Copy };
            if e.is_dir() { p.folders.push(item) } else { p.files.push(item) }
        }
    }
    p.total = p.files.iter().map(|f| f.size).sum();
    Ok(Some(p))
}

/// Finds out what an earlier try has done already. Returns what is in the way.
fn compare(p: &mut Plan) -> Vec<(PathBuf, Why)> {
    let mut wrong = Vec::new();
    let mut made = Vec::new();
    for (i, f) in p.files.iter_mut().enumerate() {
        let Ok(m) = std::fs::symlink_metadata(verbatim(&f.to)) else { continue };
        // a stick knows times to two seconds only
        if m.is_file() && m.len() == f.size && (crate::library::millis(&m) - f.modified).abs() <= 2000 {
            made.push((i, m.created().unwrap_or_else(|_| std::time::SystemTime::now())));
        } else {
            f.todo = To::Leave;
            wrong.push((f.from.clone(), Why::Different));
        }
    }
    let last = made.iter().map(|m| m.1).max();
    for (i, at) in made {
        let fresh = last.is_some_and(|l| l.duration_since(at).unwrap_or_default() <= FRESH);
        p.files[i].todo = if fresh { To::Compare } else { To::Leave };
    }
    wrong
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
    let need: u64 = plan.files.iter().filter(|f| f.todo == To::Copy).map(|f| f.size).sum();
    let Some(v) = volume(dest) else { return false };
    if room(dest).is_none_or(|free| free < need + (64 << 20)) {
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

/// How much of one file was counted.
struct Tally<'a> {
    shared: &'a Shared,
    told: AtomicU64,
}
impl Tally<'_> {
    fn add(&self, n: u64) {
        self.told.fetch_add(n, Ordering::Relaxed);
        self.shared.done.fetch_add(n, Ordering::Relaxed);
    }
    fn set(&self, n: u64) {
        let before = self.told.swap(n, Ordering::Relaxed);
        if n >= before { self.shared.done.fetch_add(n - before, Ordering::Relaxed) } else { self.shared.done.fetch_sub(before - n, Ordering::Relaxed) };
    }
}

unsafe extern "system" fn moved(_: i64, now: i64, _: i64, _: i64, _: u32, _: LPPROGRESS_ROUTINE_CALLBACK_REASON, _: HANDLE, _: HANDLE, data: *const c_void) -> windows::Win32::Storage::FileSystem::COPYPROGRESSROUTINE_PROGRESS {
    // SAFETY: `data` is the tally that `copy_one` holds until the call returns
    let tally = unsafe { &*data.cast::<Tally>() };
    tally.set(now as u64);
    tally.shared.wait();
    windows::Win32::Storage::FileSystem::COPYPROGRESSROUTINE_PROGRESS(u32::from(tally.shared.stop.load(Ordering::Relaxed) != 0))
}

/// Memory as a read past Windows' cache needs it.
#[derive(Clone)]
#[repr(C, align(4096))]
struct Page([u8; 4096]);

/// Whether two files have the same content. The second is read from the disk itself, not from what Windows remembers of it.
fn same(a: &Path, b: &Path, tally: &Tally) -> Result<bool, Why> {
    let open = |p: &Path, flags: u32| std::fs::OpenOptions::new().read(true).custom_flags(flags).open(verbatim(p));
    const IN_ORDER: u32 = 0x0800_0000;
    let mut a = open(a, IN_ORDER)?;
    let mut b = open(b, IN_ORDER | 0x2000_0000).or_else(|_| open(b, IN_ORDER))?;
    let size = b.metadata()?.len();
    if a.metadata()?.len() != size {
        return Ok(false);
    }
    let pages = size.div_ceil(4096).clamp(1, 1024) as usize;
    let (mut x, mut y) = (vec![0u8; pages * 4096], vec![Page([0; 4096]); pages]);
    // SAFETY: pages are plain bytes, one after another
    let y = unsafe { std::slice::from_raw_parts_mut(y.as_mut_ptr().cast::<u8>(), pages * 4096) };
    let mut at = 0;
    while at < size {
        tally.shared.wait();
        if tally.shared.stop.load(Ordering::Relaxed) != 0 {
            return Err(stopped());
        }
        let n = b.read(y)?;
        if n == 0 {
            return Ok(false);
        }
        match a.read_exact(&mut x[..n]) {
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
            r => r?,
        }
        if x[..n] != y[..n] {
            return Ok(false);
        }
        at += n as u64;
        tally.add(n as u64);
    }
    Ok(true)
}

/// Copies one file under a name for the time being, compares it if that is wanted, and gives it its own name.
fn copy_one(f: &Item, note: &Note, tally: &Tally) -> Result<(), Why> {
    let to = verbatim(&f.to);
    let damaged = f.todo == To::Compare;
    if damaged && same(&f.from, &f.to, tally)? {
        return Ok(());
    }
    let part = note.part(&f.to);
    let (from_w, part_w, to_w) = (wide(verbatim(&f.from)), wide(verbatim(&part)), wide(&to));
    let large = f.size >= LARGE;
    let begun = large && std::fs::symlink_metadata(verbatim(&part)).is_ok();
    if !large {
        remove_left(&part);
    }
    let of = |p: &Path| std::fs::metadata(verbatim(p)).ok().map(|m| (m.len(), m.modified().ok()));
    let mut tries = 0;
    let r = loop {
        tries += 1;
        tally.set(0);
        let before = of(&f.from);
        let how = match (large, note.check) {
            (false, _) => COPY_FILE_FAIL_IF_EXISTS,
            (true, false) => COPY_FILE_RESTARTABLE,
            // it has to be on the disk anyway before it is read back, and this is the quickest way there
            (true, true) => COPY_FILE_RESTARTABLE | COPY_FILE_NO_BUFFERING,
        };
        let r = unsafe { CopyFileExW(PCWSTR(from_w.as_ptr()), PCWSTR(part_w.as_ptr()), Some(moved), Some((&raw const *tally).cast()), Some(tally.shared.stop.as_ptr().cast()), how) };
        if let Err(e) = r {
            break Err(e.into());
        }
        if !note.check && !begun && !damaged {
            break Ok(());
        }
        match same(&f.from, &part, tally) {
            Ok(true) => break Ok(()),
            // one that is being written all the time never stays like its copy
            Ok(false) if tries > 1 && of(&f.from) != before => break Ok(()),
            Ok(false) if tries > 1 => break Err(Why::Damaged),
            Ok(false) => remove(&part),
            Err(e) => break Err(e),
        }
    };
    let r = r.and_then(|()| {
        if damaged {
            // what lost its content in a power cut: of the size and time of the original, which is there and was just copied well
            remove(&f.to);
        }
        // never over anything
        Ok(unsafe { MoveFileExW(PCWSTR(part_w.as_ptr()), PCWSTR(to_w.as_ptr()), MOVE_FILE_FLAGS(0)) }?)
    });
    if r.is_err() {
        remove_left(&part);
    }
    r
}
fn remove_left(part: &Path) {
    if std::fs::symlink_metadata(verbatim(part)).is_ok() {
        remove(part);
    }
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
pub fn copy(sources: &[PathBuf], dest: &Path, care: &Care, progress: Progress) -> Option<(Report, Result<(), OpError>)> {
    let plan = match plan(sources, dest, false, progress) {
        Ok(p) => p.filter(|p| takes(dest, p))?,
        Err(e) => return Some((Report::default(), Err(e))),
    };
    static MORE: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos() as u64;
    let note = Note { id: format!("{:016x}", now.wrapping_add(MORE.fetch_add(1, Ordering::Relaxed))), sources: sources.to_vec(), dest: dest.into(), check: care.check };
    Some(run(plan, Vec::new(), &note, care.notes.as_deref(), progress))
}

/// Goes on with a copy that was cut short. What is there already stays, also when it is something else by now.
pub fn resume(note: &Note, dir: &Path, progress: Progress) -> (Report, Result<(), OpError>) {
    let no = |why: &str| (Report::default(), Err(OpError::Refused(why.into())));
    if away(note) {
        return no(AWAY);
    }
    if note.sources.iter().any(|s| std::fs::symlink_metadata(verbatim(s)).is_err()) {
        return no("This isn't there any more, or was moved.");
    }
    let mut plan = match plan(&note.sources, &note.dest, true, progress) {
        Ok(Some(p)) => p,
        Ok(None) => return no("This copy can't be continued. Copy the files again."),
        Err(e) => return (Report::default(), Err(e)),
    };
    let wrong = compare(&mut plan);
    if !takes(&note.dest, &plan) {
        return no("There isn't enough free space, or the folder can't be written to.");
    }
    run(plan, wrong, note, Some(dir), progress)
}

const AWAY: &str = "The drive or folder isn't there. Connect it, then continue.";
/// Whether the place it comes from or goes to is gone, as when a stick is pulled out.
fn away(note: &Note) -> bool {
    let there = |p: &Path| std::fs::metadata(verbatim(p)).is_ok_and(|m| m.is_dir());
    !there(&note.dest) || note.sources.iter().any(|s| s.parent().is_none_or(|p| !there(p)))
}

fn run(mut plan: Plan, wrong: Vec<(PathBuf, Why)>, note: &Note, notes: Option<&Path>, progress: Progress) -> (Report, Result<(), OpError>) {
    RUNNING.lock().push(note.id.clone());
    // a copy is worth more than the note of it
    let noted = notes.filter(|d| note.write(d).is_ok());
    let r = work(&mut plan, wrong, note, progress);
    let keep = noted.is_some() && matches!(&r.1, Err(OpError::Refused(why)) if why == AWAY);
    if let Some(d) = noted.filter(|_| !keep) {
        let _ = std::fs::remove_file(note.file(d));
    }
    RUNNING.lock().retain(|r| *r != note.id);
    r
}

fn work(plan: &mut Plan, wrong: Vec<(PathBuf, Why)>, note: &Note, progress: Progress) -> (Report, Result<(), OpError>) {
    let (sources, dest) = (&note.sources, note.dest.as_path());
    let shared = Shared { done: AtomicU64::new(0), stop: AtomicI32::new(0), held: AtomicBool::new(false) };
    let wrong = Mutex::new(wrong);
    let mut lost: HashSet<&Path> = HashSet::new();
    for f in &plan.folders {
        if let Err(e) = std::fs::create_dir(verbatim(&f.to))
            && !(e.kind() == std::io::ErrorKind::AlreadyExists && std::fs::symlink_metadata(verbatim(&f.to)).is_ok_and(|m| m.is_dir()))
        {
            wrong.lock().push((f.from.clone(), Why::Said(e.to_string())));
            lost.insert(&f.to);
        }
    }
    let next = AtomicUsize::new(0);
    let over = &AtomicBool::new(false);
    let lanes = lanes(dest).min(sources.first().map_or(1, |s| lanes(s))).min(plan.files.len().max(1));
    if lanes > 1 {
        spread(&mut plan.files);
    }
    // reading it back counts as much as copying it
    let weight = if note.check { 2 } else { 1 };
    let (files, total) = (&plan.files, plan.total * weight);
    std::thread::scope(|s| {
        let work = || {
            loop {
                shared.wait();
                if shared.stop.load(Ordering::Relaxed) != 0 {
                    return;
                }
                let Some(f) = files.get(next.fetch_add(1, Ordering::Relaxed)) else { return };
                let tally = Tally { shared: &shared, told: AtomicU64::new(0) };
                let mut r = if f.todo == To::Leave { Ok(()) } else { copy_one(f, note, &tally) };
                if matches!(&r, Err(Why::Windows(e)) if e.code() == ERROR_SHARING_VIOLATION.to_hresult()) {
                    std::thread::sleep(Duration::from_millis(200)); // a virus scanner, often
                    r = copy_one(f, note, &tally);
                }
                match r {
                    Ok(()) => tally.set(f.size * weight),
                    Err(Why::Windows(e)) if e.code() == ERROR_REQUEST_ABORTED.to_hresult() => tally.set(0),
                    Err(e) => {
                        tally.set(0);
                        wrong.lock().push((f.from.clone(), e));
                    }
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
            if !progress(shared.done.load(Ordering::Relaxed), total) {
                shared.stop.store(1, Ordering::Relaxed);
            }
            shared.held.store(false, Ordering::Release);
            std::thread::park_timeout(Duration::from_millis(50));
        }
    });
    progress(shared.done.load(Ordering::Relaxed), total);
    // from the inside out: a folder's date changes with what is put in it
    plan.folders.iter().rev().filter(|f| !lost.contains(f.to.as_path())).for_each(finish_folder);
    let pairs = sources.iter().filter_map(|s| Some((s.clone(), dest.join(s.file_name()?)))).filter(|(_, to)| std::fs::symlink_metadata(verbatim(to)).is_ok()).collect();
    let wrong = wrong.into_inner();
    let refused = |s: String| Err(OpError::Refused(s));
    let result = if shared.stop.load(Ordering::Relaxed) != 0 {
        Err(OpError::Cancelled)
    } else if let Some((p, why)) = wrong.first() {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        let name = if wrong.len() > 1 { format!("{name} (+{})", wrong.len() - 1) } else { name.into_owned() };
        let plain = |why: &str| refused(format!("\"{name}\" couldn't be copied: {}", why.trim()));
        if away(note) {
            refused(AWAY.into())
        } else {
            match why {
                Why::Windows(e) => plain(&e.message()),
                Why::Said(s) => plain(s),
                Why::Damaged => refused(format!("The copy of \"{name}\" wasn't like the original, so it wasn't kept. The drive may be failing.")),
                Why::Different => refused(format!("\"{name}\" is different there by now, so it was left alone.")),
            }
        }
    } else {
        Ok(())
    };
    (Report::of(pairs), result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{Transfer, Ui, transfer};
    use std::fs;
    use std::time::Instant;

    const CHECKED: Care = Care { check: true, notes: None };

    fn names(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    #[test]
    fn waits_while_it_is_paused() {
        let d = tempfile::tempdir().unwrap();
        let (from, to) = (d.path().join("many"), d.path().join("to"));
        fs::create_dir_all(&from).unwrap();
        fs::create_dir(&to).unwrap();
        (0..3000).for_each(|i| fs::write(from.join(format!("{i}.txt")), "x".repeat(2000)).unwrap());
        let there = || fs::read_dir(to.join("many")).map_or(0, Iterator::count);
        let mut seen = None;
        let (_, ok) = copy(&[from], &to, &Care::default(), &mut |done, total| {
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
        let (r, ok) = copy(&[p("a"), p("one.txt")], &p("b"), &CHECKED, &mut |a, b| {
            last = (a, b);
            true
        })
        .unwrap();
        ok.unwrap();
        assert_eq!(r.pairs, [(p("a"), p("b/a")), (p("one.txt"), p("b/one.txt"))]);
        assert_eq!(last, (10_000_010, 10_000_010), "copied and read back");
        assert!(fs::read(p("b/a/big.bin")).unwrap() == big && p("b/a/deep/empty").is_dir());
        assert!(fs::read_to_string(p("b/a/deep/ünï.txt:Zone.Identifier")).unwrap().contains("ZoneId=3"), "the mark of a download comes along");
        assert_eq!(fs::metadata(p("b/one.txt")).unwrap().modified().unwrap(), when);
        assert_eq!(fs::metadata(p("b/a/deep")).unwrap().modified().unwrap(), when);
        assert!(fs::metadata(p("b/a/zero")).unwrap().permissions().readonly());

        // for all of these Windows is to ask
        assert!(copy(&[p("one.txt")], &p("b"), &CHECKED, &mut |_, _| true).is_none(), "it is there");
        assert!(copy(&[p("one.txt")], d.path(), &CHECKED, &mut |_, _| true).is_none(), "beside itself");
        assert!(copy(&[p("a")], &p("a/deep"), &CHECKED, &mut |_, _| true).is_none(), "into itself");
        assert!(copy(&[p("b/one.txt"), p("one.txt")], &p("a"), &CHECKED, &mut |_, _| true).is_none(), "two of one name");
        assert!(copy(&[p("gone")], &p("b"), &CHECKED, &mut |_, _| true).is_none());
        assert!(!p("a/one.txt").exists());

        // a file that can't be read is told; the rest is there
        let _held = fs::OpenOptions::new().read(true).share_mode(0).open(p("a/big.bin")).unwrap();
        fs::create_dir(p("c")).unwrap();
        let (r, e) = copy(&[p("a")], &p("c"), &CHECKED, &mut |_, _| true).unwrap();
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
        let item = |to: &str| Item { from: to.into(), to: to.into(), size: 0, modified: 0, attrs: 0, todo: To::Copy };
        let mut files: Vec<Item> = [r"a\1", r"a\2", r"a\3", r"b\1", r"c\1", r"c\2"].map(item).into();
        spread(&mut files);
        assert_eq!(files.iter().map(|f| f.to.to_str().unwrap()).collect::<Vec<_>>(), [r"a\1", r"b\1", r"c\1", r"a\2", r"c\2", r"a\3"]);
    }

    #[test]
    fn stops() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("to")).unwrap();
        fs::write(d.path().join("big"), vec![7; 80 << 20]).unwrap();
        let (r, e) = copy(&[d.path().join("big")], &d.path().join("to"), &CHECKED, &mut |_, total| total == 0).unwrap();
        assert!(matches!(e, Err(OpError::Cancelled)) && r.pairs.is_empty());
        assert!(!d.path().join("to").join("big").exists(), "nothing half copied stays");
    }

    /// A copy of `a` into `to` as it is after a power cut.
    #[test]
    fn goes_on_after_it_was_cut_short() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s.replace('/', "\\"));
        fs::create_dir_all(p("a/in")).unwrap();
        fs::create_dir_all(p("to/a")).unwrap();
        for f in ["good", "zeros", "missing", "mine", "in/half"] {
            fs::write(p("a").join(f), f.repeat(3000)).unwrap();
        }
        let like = |f: &str, body: &[u8]| {
            fs::write(p("to/a").join(f), body).unwrap();
            let when = fs::metadata(p("a").join(f)).unwrap().modified().unwrap();
            fs::OpenOptions::new().write(true).open(p("to/a").join(f)).unwrap().set_modified(when).unwrap();
        };
        like("good", "good".repeat(3000).as_bytes());
        like("zeros", &[0; 15000]); // its name reached the disk, its content didn't
        fs::write(p("to/a/mine"), "written since").unwrap();
        let note = Note { id: "77".into(), sources: vec![p("a")], dest: p("to"), check: false };
        note.write(&p("notes")).unwrap();
        fs::create_dir(p("to/a/in")).unwrap();
        fs::write(note.part(&p("to/a/in/half")), "ha").unwrap();
        let waiting = cut_short(&p("notes"));
        assert_eq!(waiting.len(), 1);
        let before = fs::metadata(p("to/a/good")).unwrap().created().unwrap();
        let (r, e) = resume(&waiting[0], &p("notes"), &mut |_, _| true);
        let e = e.unwrap_err().to_string();
        assert!(e.contains("\"mine\" is different"), "{e}");
        assert_eq!(r.pairs, [(p("a"), p("to/a"))]);
        assert_eq!(fs::read_to_string(p("to/a/mine")).unwrap(), "written since", "never over anything");
        for f in ["good", "zeros", "missing", "in/half"] {
            assert!(fs::read(p("a").join(f)).unwrap() == fs::read(p("to/a").join(f)).unwrap(), "{f}");
        }
        assert_eq!(fs::metadata(p("to/a/good")).unwrap().created().unwrap(), before, "what was good is not copied again");
        assert_eq!((names(&p("to/a")), names(&p("to/a/in")), names(&p("notes"))), (["good", "in", "mine", "missing", "zeros"].map(String::from).into(), vec!["half".into()], vec![]));
    }

    #[test]
    fn leaves_it_when_told_to() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s.replace('/', "\\"));
        fs::create_dir_all(p("a/in")).unwrap();
        fs::create_dir_all(p("to/a/in")).unwrap();
        fs::write(p("a/in/x"), "x").unwrap();
        let note = Note { id: "78".into(), sources: vec![p("a"), p("one")], dest: p("to"), check: true };
        note.write(&p("notes")).unwrap();
        let other = Note { id: "79".into(), ..note.clone() };
        for part in [note.part(&p("to/a/in/x")), note.part(&p("to/one")), other.part(&p("to/one"))] {
            fs::write(part, "half").unwrap();
        }
        fs::write(p("to/a/done"), "done").unwrap();
        forget(&note, &p("notes"));
        assert!(names(&p("to/a/in")).is_empty() && p("to/a/done").exists() && names(&p("to")).len() == 2, "{:?}", names(&p("to")));
        assert!(cut_short(&p("notes")).is_empty());
    }

    #[test]
    fn says_when_the_drive_is_gone_and_keeps_the_note() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s);
        fs::write(p("one"), "1").unwrap();
        let note = Note { id: "80".into(), sources: vec![p("one")], dest: p("to"), check: true };
        note.write(&p("notes")).unwrap();
        assert_eq!(resume(&note, &p("notes"), &mut |_, _| true).1.unwrap_err().to_string(), AWAY);
        assert_eq!(cut_short(&p("notes")).len(), 1);
        fs::create_dir(p("to")).unwrap();
        resume(&note, &p("notes"), &mut |_, _| true).1.unwrap();
        assert!(p("to").join("one").exists() && cut_short(&p("notes")).is_empty());
    }

    #[test]
    fn sees_every_difference() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        let shared = Shared { done: AtomicU64::new(0), stop: AtomicI32::new(0), held: AtomicBool::new(false) };
        let tally = Tally { shared: &shared, told: AtomicU64::new(0) };
        for size in [0usize, 1, 4095, 4096, 4097, (1 << 20) - 1, 1 << 20, (3 << 20) + 5] {
            let mut body: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
            fs::write(&a, &body).unwrap();
            fs::write(&b, &body).unwrap();
            assert!(same(&a, &b, &tally).is_ok_and(|s| s), "{size}");
            if let Some(last) = body.last_mut() {
                *last ^= 1;
                fs::write(&b, &body).unwrap();
                assert!(same(&a, &b, &tally).is_ok_and(|s| !s), "{size}");
            }
        }
    }

    /// Killed in the middle, as `tests/crash.test.mjs` does it with the whole program.
    #[test]
    fn a_large_file_goes_on_where_it_stopped() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s);
        let body: Vec<u8> = (0..(300u32 << 20)).map(|i| (i % 253) as u8).collect();
        fs::write(p("big"), &body).unwrap();
        fs::create_dir(p("to")).unwrap();
        let note = Note { id: "81".into(), sources: vec![p("big")], dest: p("to"), check: false };
        note.write(&p("notes")).unwrap();
        // another process copies, and is ended
        let part = note.part(&p("to").join("big"));
        let mut other = std::process::Command::new(std::env::current_exe().unwrap()).args(["--ignored", "--exact", "fastcopy::tests::copies_until_it_is_ended"]).env("FROM", p("big")).env("TO", &part).stdout(std::process::Stdio::null()).spawn().unwrap();
        let begun = Instant::now();
        while fs::metadata(&part).map_or(0, |m| m.len()) < 20 << 20 && begun.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(1));
        }
        other.kill().unwrap();
        other.wait().unwrap();
        let first = Mutex::new(None);
        let (_, ok) = resume(&note, &p("notes"), &mut |done, total| {
            if done > 0 && total > 0 {
                first.lock().get_or_insert(done);
            }
            true
        });
        ok.unwrap();
        println!("went on at about {:?}", first.lock());
        assert!(fs::read(p("to").join("big")).unwrap() == body);
        assert_eq!(names(&p("to")), ["big"]);
    }
    #[test]
    #[ignore = "only for the one above"]
    fn copies_until_it_is_ended() {
        let (Some(from), Some(to)) = (std::env::var_os("FROM"), std::env::var_os("TO")) else { return };
        unsafe extern "system" fn slowly(_: i64, _: i64, _: i64, _: i64, _: u32, _: LPPROGRESS_ROUTINE_CALLBACK_REASON, _: HANDLE, _: HANDLE, _: *const c_void) -> windows::Win32::Storage::FileSystem::COPYPROGRESSROUTINE_PROGRESS {
            std::thread::sleep(Duration::from_millis(20));
            windows::Win32::Storage::FileSystem::COPYPROGRESSROUTINE_PROGRESS(0)
        }
        unsafe { CopyFileExW(PCWSTR(wide(from).as_ptr()), PCWSTR(wide(to).as_ptr()), Some(slowly), None, None, COPY_FILE_RESTARTABLE).unwrap() };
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
        let only = std::env::var("ONLY").unwrap_or_default();
        for what in ["a", "tree", "large"].into_iter().filter(|w| only.is_empty() || only == *w) {
            for to in ["checked", "plain", "checked2", "windows", "checked3"] {
                let to = p(&format!("{what}-{to}"));
                fs::create_dir(&to).unwrap();
                std::thread::sleep(Duration::from_secs(8)); // the disk finishes what came before
                let t = Instant::now();
                if to.to_string_lossy().ends_with("windows") {
                    transfer(Transfer::Copy, &[p(what)], &to, Ui::Silent).1.unwrap();
                } else {
                    copy(&[p(what)], &to, &Care { check: to.to_string_lossy().contains("checked"), notes: Some(p("notes")) }, &mut |_, _| true).unwrap().1.unwrap();
                }
                println!("{:?} {:?}", to.file_name().unwrap(), t.elapsed());
            }
        }
    }
}
