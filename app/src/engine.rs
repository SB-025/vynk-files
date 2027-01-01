//! Between the window and vynk-core. Everything here may take long, so it is called off the window's thread, except where noted.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use futures::channel::mpsc::UnboundedSender;
use gpui_kit::{Image, ImageFormat};
use parking_lot::Mutex;
use vynk_core::archive::{self, ZipError};
use vynk_core::ask::Ask;
use vynk_core::away::{self, Act};
use vynk_core::brain::Helper;
use vynk_core::entry::Entry;
use vynk_core::fastcopy::{self, Care, Note};
use vynk_core::index::Index;
use vynk_core::library::{Library, Version};
use vynk_core::nearby::{self, Nearby, Question};
use vynk_core::ops::{self, OpError, Transfer, Ui};
use vynk_core::places::{self, Drive, Place};
use vynk_core::rules::Rules;
use vynk_core::search::Scope;
use vynk_core::session::{Finder, Session, Status};
use vynk_core::undo::{History, Kind, Report};
use vynk_core::view::ViewSpec;
use vynk_core::{bin, clipboard, convert as convert_file, iso, packed, paths, phone, preview, remote, renames, shell, tags, takeover};

pub type Res<T> = Result<T, String>;

/// What the windows hear from here.
#[derive(Clone)]
pub enum News {
    Status(Status),
    Step { job: u32, done: u64, total: u64 },
    /// Files that folder rules sorted by themselves.
    Sorted(usize),
    /// A file from an archive or a server was saved in another program: number, name, and whether it is from an archive.
    Saved(u32, String, bool),
    /// The picture that was asked for by this name; none when the file has none.
    Picture(String, Option<Arc<Image>>),
    /// Another PC wants something; `answer` is waited for by this number.
    Asks(u32, Question),
    /// Files come from another PC.
    Arriving(u32, String),
    /// A question or arriving files of this number are over.
    Over(u32),
    /// A job that can be paused.
    Pausable(u32),
    Arrived { from: String, items: usize, folder: Option<PathBuf>, problem: Option<String> },
    /// A copy was cut short, or is no longer.
    CutShort,
    /// The program was started once more, for this folder or for none.
    Open(String),
}

pub struct Outcome {
    pub done: bool,
    /// How many items undo would take back, and how many it can't.
    pub undoable: usize,
    pub lost: usize,
    /// Asked to move, but only copied.
    pub kept: bool,
}

#[derive(Default)]
pub struct Home {
    pub places: Vec<Place>,
    pub drives: Vec<Drive>,
    pub clouds: Vec<Place>,
    pub discs: Vec<PathBuf>,
    pub remotes: Vec<Place>,
}

pub struct Hit {
    pub path: PathBuf,
    pub dir: bool,
    pub at: i64,
}

pub struct Engine {
    pub news: UnboundedSender<News>,
    pub nearby: Arc<Nearby>,
    /// Who waits for the answer to a question of another PC.
    asked: Mutex<HashMap<u32, std::sync::mpsc::Sender<bool>>>,
    tabs: Mutex<HashMap<u32, Arc<Session>>>,
    history: History,
    names: Arc<Index>,
    pub library: Res<Arc<Library>>,
    pub rules: Rules,
    jobs: Mutex<HashMap<u32, Arc<AtomicU8>>>,
    /// Whether copies are compared with their originals.
    pub check: AtomicBool,
}
static ENGINE: OnceLock<Engine> = OnceLock::new();
pub fn engine() -> &'static Engine {
    ENGINE.get().expect("started in main")
}

/// How many file operations are running. Closing the window would stop them halfway.
static BUSY: AtomicUsize = AtomicUsize::new(0);
struct Busy;
impl Busy {
    fn new() -> Self {
        BUSY.fetch_add(1, Ordering::SeqCst);
        Self
    }
}
impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.fetch_sub(1, Ordering::SeqCst);
    }
}
pub fn busy() -> bool {
    BUSY.load(Ordering::SeqCst) > 0
}

pub fn number() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Where the program keeps its things: beside the practice files when there are some.
pub fn data_dir() -> PathBuf {
    match places::practice() {
        Some(p) => p.join("data"),
        None => std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default().join("com.vynk.files").join("library"),
    }
}

/// Where the notes of running copies are.
fn copies_dir() -> PathBuf {
    data_dir().join("copies")
}

/// What a job has been told; 0 is to go on.
const PAUSED: u8 = 1;
const STOPPED: u8 = 2;
thread_local!(static JOB: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) });
const PACKED: &str = "This works only with files on this PC. Copy them out first.";

pub fn or_cancelled<T>(r: Result<T, OpError>) -> Res<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(OpError::Cancelled) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Opens a file with its program. A disc image becomes a drive instead, which is returned.
pub fn launch(path: PathBuf) -> Res<Option<PathBuf>> {
    if iso::is_disc(&path.to_string_lossy()) {
        return iso::open(&path).map(Some);
    }
    shell::open(path).map(|()| None).map_err(|e| e.to_string())
}

pub fn home() -> Home {
    let drives = places::drives();
    let discs = drives.iter().map(|d| d.path.clone()).filter(|d| iso::ours(d)).collect();
    let remotes = remote::connections().into_iter().map(|c| Place { path: PathBuf::from(remote::ROOT).join(&c.name), name: c.name, kind: if matches!(c.kind.as_str(), "sftp" | "ftp") { "network" } else { "cloud" } }).collect();
    Home { places: places::places(), drives, clouds: places::clouds(), discs, remotes }
}

/// On its own, because a phone that is locked or asleep answers late.
pub fn phones() -> Vec<Place> {
    phone::connected().into_iter().map(|n| Place { kind: "phone", path: PathBuf::from(phone::ROOT).join(&n), name: n }).collect()
}

fn in_bin(s: &Session) -> bool {
    s.folder().is_some_and(|f| bin::is(&f))
}
fn listed(s: &Session, ids: &[u32]) -> Res<Vec<PathBuf>> {
    s.paths(ids).ok_or_else(|| "The folder has changed since you selected these items. Select them again.".into())
}
/// Items only to look at or copy; they may be in an archive.
pub fn to_read(s: &Session, ids: &[u32]) -> Res<Vec<PathBuf>> {
    if in_bin(s) { Err("This is in the Recycle Bin. Restore it first.".into()) } else { listed(s, ids) }
}
/// Items to do something to.
pub fn chosen(s: &Session, ids: &[u32]) -> Res<Vec<PathBuf>> {
    let items = to_read(s, ids)?;
    if items.iter().any(|p| away::within(p)) { Err(PACKED.into()) } else { Ok(items) }
}
fn folder_of(s: &Session) -> Res<PathBuf> {
    s.folder().ok_or_else(|| "These are search results. Open a folder to put something in it.".into())
}

pub type Step<'a> = &'a (dyn Fn(u64, u64) -> bool + Sync);

impl Engine {
    pub fn start(news: UnboundedSender<News>, check: bool) {
        let dir = data_dir();
        tags::start(dir.join("tags.json"));
        remote::start(dir.join("connections"));
        let model = dir.join("model");
        let roots = places::places().into_iter().map(|p| p.path).collect();
        let library = Library::start(dir.clone(), roots, Box::new(move |background| Box::new(Helper::new(model.clone(), background))));
        let (roots, left_out) = match places::practice() {
            Some(p) => (vec![p], Vec::new()),
            None => (places::drives().into_iter().filter(|d| d.kind == "disk").map(|d| d.path).collect(), std::env::var_os("SystemRoot").map(PathBuf::from).into_iter().collect()),
        };
        let arrivals = places::places().into_iter().find(|p| p.kind == "downloads").map(|p| p.path).unwrap_or_default();
        let nearby = Nearby::start(dir.join("nearby.json"), arrivals, Arc::new(Door));
        let e = Self { news, nearby, asked: Mutex::default(), tabs: Mutex::default(), history: History::default(), names: Index::start(roots, left_out), library, rules: Rules::read(dir.join("rules.json")), jobs: Mutex::default(), check: check.into() };
        if ENGINE.set(e).is_err() {
            return;
        }
        std::thread::spawn(packed::tidy);
        std::thread::spawn(|| {
            let pause = Duration::from_secs(if places::practice().is_some() { 1 } else { 10 });
            loop {
                std::thread::sleep(pause);
                let steps = engine().rules.look();
                if !steps.is_empty()
                    && let Ok(o) = engine().run_rules(steps, Ui::Silent, &|_, _| true)
                    && o.undoable > 0
                {
                    engine().tell(News::Sorted(o.undoable));
                }
            }
        });
        std::thread::spawn(|| {
            loop {
                std::thread::sleep(Duration::from_millis(1200));
                for (copy, from) in away::saved() {
                    engine().tell(News::Saved(copy, from.file_name().unwrap_or_default().to_string_lossy().into_owned(), away::far(&from).is_none()));
                }
            }
        });
    }

    pub fn tell(&self, what: News) {
        let _ = self.news.unbounded_send(what); // the window may be gone
    }

    /// Notes what was done, so that it can be undone; also what was done before a cancel or a failure.
    fn finish(&self, kind: Kind, (report, result): (Report, Result<(), OpError>)) -> Res<Outcome> {
        let (undoable, lost) = (report.pairs.len(), report.lost);
        self.history.add(kind, report.pairs);
        or_cancelled(result).map(|r| Outcome { done: r.is_some(), undoable, lost, kept: false })
    }

    fn refresh_all(&self) {
        let all: Vec<Arc<Session>> = self.tabs.lock().values().cloned().collect();
        all.iter().for_each(|s| s.refresh());
    }

    // -------------------------------------------------------------- panes
    /// Quick.
    pub fn session(&self, tab: u32) -> Arc<Session> {
        self.tabs.lock().entry(tab).or_insert_with(|| Session::new(tab, Arc::new(|s| engine().tell(News::Status(s))))).clone()
    }
    pub fn close(&self, tab: u32) {
        let s = self.tabs.lock().remove(&tab);
        if let Some(s) = s {
            s.close();
        }
    }
    pub fn redraw_all(&self) {
        let all: Vec<Arc<Session>> = self.tabs.lock().values().cloned().collect();
        all.iter().for_each(|s| s.redraw());
    }

    pub fn search(&self, s: &Session, label: String, base: &str, text: &str, spec: ViewSpec) -> Res<()> {
        let query = Ask::new(text).ok_or("Type something to look for.")?;
        // "tag:red" is no search in names but a list of its own
        if let Some(c) = text.strip_prefix("tag:").filter(|c| base.is_empty() && tags::COLOURS.contains(c)).map(str::to_string) {
            s.search(label, &Scope { stages: Vec::new(), skip: Vec::new() }, None, &query, spec, vec![Box::new(move || tags::with(&c))]);
            return Ok(());
        }
        let folder = if base.is_empty() { None } else { Some(paths::parse(base).filter(|f| away::far(f).is_none()).ok_or("Searching in subfolders works only on this PC. Here you can filter the open folder.")?) };
        let mut more: Vec<Finder> = Vec::new();
        if let Ok(l) = &self.library {
            for find in [Library::by_words, Library::by_meaning] {
                let (l, q, f) = (l.clone(), query.clone(), folder.clone());
                more.push(Box::new(move || find(&l, &q, f.as_deref())));
            }
        }
        let scope = match folder {
            Some(f) => Scope::folder(f),
            None if query.broad() => Scope::places(),
            None => Scope::this_pc(),
        };
        s.search(label, &scope, Some(&self.names), &query, spec, more);
        Ok(())
    }

    /// The best few names that fit, while somebody is still typing. Empty until the names are known.
    pub fn quick(&self, text: &str) -> Vec<Hit> {
        let Some(query) = Ask::new(text).filter(|_| self.names.ready()) else { return Vec::new() };
        let mut found: Vec<Entry> = Vec::new();
        for (stage, scope) in Scope::this_pc().stages.into_iter().enumerate() {
            for root in scope {
                if stage == 0 || places::practice().is_none() {
                    found.extend(self.names.find(&root, &query, false, &[], 5000, &|| false));
                }
            }
        }
        // the best match first, then what changed last; the user's own folders come before the rest
        let mine: Vec<PathBuf> = places::places().into_iter().map(|p| p.path).collect();
        found.sort_by_cached_key(|e| {
            let path = e.path(Path::new(""));
            (e.rank, !mine.iter().any(|m| path.starts_with(m)), std::cmp::Reverse(e.modified))
        });
        let mut out: Vec<Hit> = Vec::new();
        for e in found {
            let path = e.path(Path::new(""));
            if !out.iter().any(|h| h.path == path) {
                out.push(Hit { dir: e.is_dir(), at: e.modified, path });
            }
            if out.len() == 8 {
                break;
            }
        }
        out
    }

    // -------------------------------------------------------------- long work
    /// Runs `f` as a job that reports its progress and can be stopped.
    pub fn job<T>(&self, id: u32, f: impl FnOnce(Step) -> T) -> T {
        let stop = self.jobs.lock().entry(id).or_default().clone(); // it may have been cancelled before it got here
        let last = Mutex::new(Instant::now());
        JOB.set(Some(id));
        let r = f(&|done, total| {
            // a few times a second is enough
            if let Some(mut l) = last.try_lock()
                && l.elapsed() > Duration::from_millis(120)
            {
                *l = Instant::now();
                self.tell(News::Step { job: id, done, total });
            }
            while stop.load(Ordering::Relaxed) == PAUSED {
                std::thread::sleep(Duration::from_millis(50));
            }
            stop.load(Ordering::Relaxed) != STOPPED
        });
        JOB.set(None);
        self.jobs.lock().remove(&id);
        r
    }
    pub fn cancel(&self, id: u32) {
        self.jobs.lock().entry(id).or_default().store(STOPPED, Ordering::Relaxed);
    }
    /// From here on, not answering its progress really holds the work.
    fn can_pause(&self) {
        if let Some(id) = JOB.get() {
            self.tell(News::Pausable(id));
        }
    }
    pub fn pause(&self, id: u32, on: bool) {
        if let Some(j) = self.jobs.lock().get(&id) {
            let _ = j.compare_exchange(if on { 0 } else { PAUSED }, if on { PAUSED } else { 0 }, Ordering::Relaxed, Ordering::Relaxed);
        }
    }

    /// Changes something in an archive, on a server or on a phone. Only an archive can be put back as it was.
    fn elsewhere(&self, ui: Ui, what: Act, step: Step) -> Res<Outcome> {
        let _busy = Busy::new();
        let done = match away::act(what, ui, &mut |a, b| step(a, b)) {
            Ok(p) => (Report::of(p), Ok(())),
            Err(e) => (Report::default(), Err(e)),
        };
        let r = self.finish(Kind::Edit, done);
        self.refresh_all();
        r
    }
    pub fn save_back(&self, copy: u32, ui: Ui, step: Step) -> Res<Outcome> {
        let _busy = Busy::new();
        let done = match away::bring_back(copy, ui, &mut |a, b| step(a, b)) {
            Ok(p) => (Report::of(p), Ok(())),
            Err(e) => (Report::default(), Err(e)),
        };
        let r = self.finish(Kind::Edit, done);
        self.refresh_all();
        r
    }

    pub fn open_file(&self, s: &Session, id: u32) -> Res<Option<PathBuf>> {
        let path = to_read(s, &[id])?.remove(0);
        if !away::within(&path) {
            return launch(path);
        }
        let copy = away::look(&path, &mut |_, _| true).map_err(|e| e.to_string())?;
        away::opened(&copy, &path);
        // an archive in an archive is gone into as well
        if copy.file_name().is_some_and(|n| packed::is_archive(&n.to_string_lossy())) { Ok(Some(copy)) } else { launch(copy) }
    }
    /// Takes items out of an archive or from a server ahead of using them. False when cancelled.
    pub fn fetch(&self, s: &Session, ids: &[u32], look: bool, step: Step) -> Res<bool> {
        let items = to_read(s, ids)?;
        let mut step = |a, b| step(a, b);
        match if look { away::look(&items[0], &mut step).map(|_| ()) } else { away::real(items, &mut step).map(|_| ()) } {
            Ok(()) => Ok(true),
            Err(ZipError::Cancelled) => Ok(false),
            Err(e) => Err(e.to_string()),
        }
    }
    /// Gives the password of the open archive, or of the chosen one. False when it is the wrong one.
    pub fn unlock(&self, s: &Session, id: Option<u32>, password: &str) -> Res<bool> {
        let path = match id {
            Some(id) => to_read(s, &[id])?.remove(0),
            None => s.status().packed.ok_or("This archive isn't open any more.")?.into(),
        };
        match packed::unlock(&path, password) {
            Ok(()) => {
                s.refresh();
                Ok(true)
            }
            Err(ZipError::Locked) => Ok(false),
            Err(e) => Err(e.to_string()),
        }
    }

    // -------------------------------------------------------------- changing files
    pub fn new_folder(&self, s: &Session, ui: Ui, step: Step) -> Res<String> {
        let dir = folder_of(s)?;
        if away::is_place(&dir) {
            let name = away::new_name(&dir)?;
            self.elsewhere(ui, Act::Folder(dir.join(&name)), step)?;
            return Ok(name);
        }
        let name = ops::new_folder(&dir).map_err(|e| e.to_string())?;
        let made = dir.join(&name);
        self.history.add(Kind::NewFolder, vec![(made.clone(), made)]);
        s.refresh();
        Ok(name)
    }
    pub fn new_text(&self, s: &Session, name: &str) -> Res<String> {
        let dir = folder_of(s)?;
        let name = ops::new_text(&dir, name).map_err(|e| e.to_string())?;
        let made = dir.join(&name);
        self.history.add(Kind::Made, vec![(made.clone(), made)]);
        s.refresh();
        Ok(name)
    }
    pub fn rename(&self, s: &Session, id: u32, name: &str, ui: Ui, step: Step) -> Res<Outcome> {
        let path = to_read(s, &[id])?.remove(0);
        if away::within(&path) {
            return self.elsewhere(ui, Act::Rename(path, name.into()), step);
        }
        let _busy = Busy::new();
        let r = self.finish(Kind::Rename, ops::rename(&path, name, ui));
        if r.as_ref().is_ok_and(|o| o.undoable > 0) {
            s.renamed(id, name);
        }
        s.refresh();
        r
    }
    pub fn recycle(&self, s: &Session, ids: &[u32], ui: Ui, step: Step) -> Res<Outcome> {
        let items = to_read(s, ids)?;
        if items.iter().any(|p| away::within(p)) {
            return self.elsewhere(ui, Act::Delete(items), step);
        }
        let _busy = Busy::new();
        let r = self.finish(Kind::Recycle, ops::recycle(&items, ui));
        self.refresh_all();
        r
    }
    /// Items in the open Recycle Bin, or without any chosen, everything in it.
    fn thrown(s: &Session, ids: &[u32]) -> Res<Vec<PathBuf>> {
        match (in_bin(s), ids.is_empty()) {
            (false, _) => Err("The Recycle Bin isn't open here.".into()),
            (_, true) => Ok(bin::list().iter().map(|e| e.path(Path::new(""))).collect()),
            _ => listed(s, ids),
        }
    }
    pub fn restore(&self, s: &Session, ids: &[u32], ui: Ui) -> Res<Outcome> {
        let _busy = Busy::new();
        let r = self.finish(Kind::Made, bin::put_back(&Self::thrown(s, ids)?, ui));
        self.refresh_all();
        r
    }
    /// Deletes for good. The window has asked. False when it was stopped.
    pub fn erase(&self, s: &Session, ids: &[u32], step: Step) -> Res<bool> {
        let _busy = Busy::new();
        let r = or_cancelled(bin::erase_all(&Self::thrown(s, ids)?, &mut |a, b| step(a, b)));
        self.refresh_all();
        r.map(|r| r.is_some())
    }
    pub fn copy(&self, s: &Session, ids: &[u32], kind: Transfer, owner: isize) -> Res<()> {
        let items = if kind == Transfer::Move { chosen(s, ids)? } else { to_read(s, ids)? };
        let items = away::real(items, &mut |_, _| true).map_err(|e| e.to_string())?;
        clipboard::set_files(kind, &items, owner).map_err(|e| e.to_string())
    }
    pub fn paste(&self, s: &Session, owner: isize, step: Step) -> Res<Outcome> {
        let dest = folder_of(s)?;
        let files = clipboard::files(owner).map_err(|e| e.to_string())?;
        if away::is_place(&dest) {
            let (kind, items) = files.ok_or("There are no files on the clipboard to paste here.")?;
            let r = self.elsewhere(Ui::Window(owner), Act::Add(items, dest), step)?;
            return Ok(Outcome { kept: kind == Transfer::Move && r.done, ..r });
        }
        let _busy = Busy::new();
        let Some((kind, items)) = files else {
            // a copied picture or text becomes a file
            let (stem, dot, content) = clipboard::content(owner).map_err(|e| e.to_string())?.ok_or("There is nothing on the clipboard to paste here.")?;
            let made = archive::save_new(&dest, stem, dot, &content).map_err(|e| e.to_string())?;
            self.history.add(Kind::Made, vec![(made.clone(), made)]);
            s.refresh();
            return Ok(Outcome { done: true, undoable: 1, lost: 0, kept: false });
        };
        let r = self.transfer(kind, &items, &dest, Ui::Window(owner), step);
        if kind == Transfer::Move && r.as_ref().is_ok_and(|o| o.done) {
            let _ = clipboard::clear(owner);
        }
        r
    }
    /// Copies or moves files into a folder, wherever it is.
    pub fn transfer(&self, kind: Transfer, items: &[PathBuf], dest: &Path, ui: Ui, step: Step) -> Res<Outcome> {
        let _busy = Busy::new();
        if bin::is(dest) {
            let r = self.finish(Kind::Recycle, ops::recycle(items, ui));
            self.refresh_all();
            return r;
        }
        if away::is_place(dest) {
            let r = self.elsewhere(ui, Act::Add(items.to_vec(), dest.to_path_buf()), step)?;
            return Ok(Outcome { kept: kind == Transfer::Move && r.done, ..r });
        }
        if !dest.is_dir() {
            return Err("This folder isn't there any more.".into());
        }
        if kind == Transfer::Copy {
            self.can_pause();
        }
        let r = self.finish(if kind == Transfer::Move { Kind::Move } else { Kind::Copy }, ops::transfer_fast(kind, items, dest, ui, &Care { check: self.check.load(Ordering::Relaxed), notes: Some(copies_dir()) }, &mut |a, b| step(a, b)));
        self.refresh_all();
        if r.is_err() && kind == Transfer::Copy {
            self.tell(News::CutShort);
        }
        r
    }
    /// The copies that were cut short by a crash, a power cut or a drive that was pulled out. Quick.
    pub fn cut_short(&self) -> Vec<Note> {
        fastcopy::cut_short(&copies_dir())
    }
    pub fn resume(&self, note: &Note, step: Step) -> Res<Outcome> {
        let _busy = Busy::new();
        self.can_pause();
        let r = self.finish(Kind::Copy, fastcopy::resume(note, &copies_dir(), &mut |a, b| step(a, b)));
        self.refresh_all();
        self.tell(News::CutShort);
        r
    }
    pub fn leave(&self, note: &Note) {
        let _busy = Busy::new();
        fastcopy::forget(note, &copies_dir());
        self.refresh_all();
    }
    /// Copies or moves what is chosen in one pane into the folder of another.
    pub fn send_to(&self, s: &Session, ids: &[u32], to: &Session, kind: Transfer, ui: Ui, step: Step) -> Res<Outcome> {
        let items = if kind == Transfer::Move { chosen(s, ids)? } else { to_read(s, ids)? };
        let items = away::real(items, &mut |_, _| true).map_err(|e| e.to_string())?;
        self.transfer(kind, &items, &folder_of(to)?, ui, step)
    }
    /// Makes a copy of each item beside it.
    pub fn duplicate(&self, s: &Session, ids: &[u32], ui: Ui) -> Res<Outcome> {
        let (items, dir) = (chosen(s, ids)?, folder_of(s)?);
        if away::is_place(&dir) {
            return Err(PACKED.into());
        }
        let _busy = Busy::new();
        let r = self.finish(Kind::Copy, ops::transfer(Transfer::Copy, &items, &dir, ui));
        s.refresh();
        r
    }
    pub fn undo(&self, again: bool, ui: Ui) -> Res<String> {
        let _busy = Busy::new();
        let r = if again { self.history.redo(ui) } else { self.history.undo(ui) };
        self.refresh_all();
        or_cancelled(r).map(|r| r.unwrap_or_else(|| "Cancelled.".into()))
    }
    /// Packs items into a new archive, or unpacks one into a new folder. Returns the new name; nothing when cancelled.
    pub fn zip(&self, s: &Session, ids: &[u32], unpack: bool, kind: &str, step: Step) -> Res<Option<String>> {
        // without items, the archive that is open
        let items = match s.status().packed.filter(|_| unpack && ids.is_empty()) {
            Some(p) => vec![PathBuf::from(p)],
            None => chosen(s, ids)?,
        };
        let first = items.first().ok_or("Nothing is selected.")?;
        if unpack && packed::is_ours(first) {
            return Err("This archive is itself in another place. Copy it into a folder on this PC first, then unpack it there.".into());
        }
        let _busy = Busy::new();
        self.can_pause();
        let mut step = |a, b| step(a, b);
        let r = match if unpack { packed::unpack(first, &mut step) } else { archive::pack(&items, kind, &mut step) } {
            Ok(made) => {
                let name = made.file_name().unwrap_or_default().to_string_lossy().into_owned();
                self.history.add(Kind::Made, vec![(made.clone(), made)]);
                Ok(Some(name))
            }
            Err(ZipError::Cancelled) => Ok(None),
            Err(e) => Err(e.to_string()),
        };
        s.refresh();
        r
    }
    /// Makes a file of another kind out of each item. Returns how many; nothing when cancelled.
    pub fn convert(&self, s: &Session, ids: &[u32], to: &str, step: Step) -> Res<Option<usize>> {
        let items = chosen(s, ids)?;
        let _busy = Busy::new();
        let (mut made, all, mut wrong) = (Vec::new(), items.len() as u64, None);
        for (i, item) in items.iter().enumerate() {
            let i = i as u64;
            match convert_file::convert(item, to, &mut |at, of| step(i * 100 + at * 100 / of.max(1), all * 100)) {
                Ok(p) => made.push((p.clone(), p)),
                Err(e) => {
                    wrong = Some(e);
                    break;
                }
            }
            if !step((i + 1) * 100, all * 100) {
                wrong = Some(ZipError::Cancelled);
                break;
            }
        }
        let n = made.len();
        self.history.add(Kind::Made, made);
        s.refresh();
        match wrong {
            None => Ok(Some(n)),
            Some(ZipError::Cancelled) => Ok(None),
            Some(e) => Err(e.to_string()),
        }
    }
    pub fn run_rules(&self, steps: Vec<vynk_core::rules::Step>, ui: Ui, step: Step) -> Res<Outcome> {
        let _busy = Busy::new();
        let (reports, undoable, r) = self.rules.apply(steps, ui, &mut |a, b| step(a, b));
        let lost = reports.iter().map(|r| r.1.lost).sum();
        reports.into_iter().for_each(|(kind, r)| self.history.add(kind, r.pairs));
        self.refresh_all();
        or_cancelled(r).map(|r| Outcome { done: r.is_some(), undoable, lost, kept: false })
    }
}

impl Engine {
    // -------------------------------------------------------------- the tools
    pub fn plan_names(&self, s: &Session, ids: &[u32], rule: &renames::Rule) -> Res<Vec<renames::Plan>> {
        Ok(renames::plan(&in_order(s, ids)?, rule))
    }
    pub fn rename_all(&self, s: &Session, ids: Vec<u32>, rule: &renames::Rule, ui: Ui) -> Res<Outcome> {
        let _busy = Busy::new();
        let items = in_order(s, &ids)?;
        let r = self.finish(Kind::Rename, renames::rename(&items, rule, ui));
        let plan = renames::plan(&items, rule);
        for (id, (path, _)) in s.resync(ids, None).ids.into_iter().zip(&items) {
            if std::fs::symlink_metadata(paths::verbatim(path)).is_err()
                && let Some(p) = plan.iter().find(|p| path.file_name().is_some_and(|n| n.to_string_lossy() == p.old))
            {
                s.renamed(id, &p.new);
            }
        }
        s.refresh();
        r
    }
    /// Earlier versions of a file, or without one, the files that are gone from the open folder.
    pub fn versions(&self, s: &Session, id: Option<u32>) -> Res<Vec<Version>> {
        let l = self.library.clone()?;
        match id {
            Some(id) => Ok(l.versions(&chosen(s, &[id])?.remove(0))),
            None => Ok(l.deleted(&open_dir(s)?)),
        }
    }
    /// Puts an earlier version beside the file. Returns its name.
    pub fn bring_back(&self, s: &Session, version: i64) -> Res<String> {
        let _busy = Busy::new();
        let path = self.library.clone()?.bring_back(version)?;
        s.refresh();
        Ok(path.file_name().unwrap_or_default().to_string_lossy().into_owned())
    }
    /// Moves the chosen copies to the Recycle Bin. At least one of each stays.
    pub fn recycle_twins(&self, groups: &[vynk_core::disk::Twins], ids: &[u32], ui: Ui) -> Res<Outcome> {
        let _busy = Busy::new();
        let items = vynk_core::disk::spare(groups, ids)?;
        let r = self.finish(Kind::Recycle, ops::recycle(&items, ui));
        self.refresh_all();
        r
    }

    // -------------------------------------------------------------- other PCs
    pub fn answer(&self, id: u32, yes: bool) {
        if let Some(tx) = self.asked.lock().remove(&id) {
            let _ = tx.send(yes);
        }
    }
    pub fn send_near(&self, items: Vec<PathBuf>, to: &str, step: Step) -> Res<bool> {
        let _busy = Busy::new();
        let items = away::real(items, &mut |a, b| step(a, b)).map_err(|e| e.to_string())?;
        or_cancelled(self.nearby.send(to, &items, &mut |a, b| step(a, b))).map(|r| r == Some(true))
    }
}

/// The open folder, when it is one on this PC.
fn open_dir(s: &Session) -> Res<PathBuf> {
    let dir = s.folder().ok_or("These are search results. Open a folder to put something in it.")?;
    if away::is_place(&dir) { Err(PACKED.into()) } else { Ok(dir) }
}

/// Whether folders open with VynK Files, after changing that if asked to.
pub fn takes_over(on: Option<bool>) -> Res<bool> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if let Some(on) = on {
        // a program that is only tried out would leave folders that don't open
        if on && (cfg!(debug_assertions) || places::practice().is_some() || !exe.with_file_name("uninstall.exe").is_file()) {
            return Err("This works only once VynK Files is installed with its installer.".into());
        }
        takeover::set(&exe, on)?;
    }
    Ok(takeover::on(&exe))
}

/// The chosen items in the order they are shown, and whether each is a folder.
fn in_order(s: &Session, ids: &[u32]) -> Res<Vec<(PathBuf, bool)>> {
    let ids = s.resync(ids.to_vec(), None).ids;
    Ok(chosen(s, &ids)?.into_iter().map(|p| (p.is_dir(), p)).map(|(d, p)| (p, d)).collect())
}

/// Between the part that talks to other PCs and the windows.
struct Door;
/// Shows that files are arriving, until it is dropped.
struct Arriving {
    id: u32,
    stop: Arc<AtomicU8>,
    last: Instant,
    _busy: Busy,
}
impl Drop for Arriving {
    fn drop(&mut self) {
        engine().jobs.lock().remove(&self.id);
        engine().tell(News::Over(self.id));
    }
}
impl nearby::Host for Door {
    fn ask(&self, question: Question) -> bool {
        let (id, (tx, rx)) = (number(), std::sync::mpsc::channel());
        engine().asked.lock().insert(id, tx);
        engine().tell(News::Asks(id, question));
        let r = rx.recv_timeout(Duration::from_secs(115)).unwrap_or(false);
        engine().asked.lock().remove(&id);
        engine().tell(News::Over(id));
        r
    }
    fn receiving(&self, from: &str) -> Box<dyn FnMut(u64, u64) -> bool> {
        let id = number();
        let stop = engine().jobs.lock().entry(id).or_default().clone();
        engine().tell(News::Arriving(id, from.into()));
        let mut a = Arriving { id, stop, last: Instant::now(), _busy: Busy::new() };
        Box::new(move |done, total| {
            if a.last.elapsed() > Duration::from_millis(120) {
                a.last = Instant::now();
                engine().tell(News::Step { job: a.id, done, total });
            }
            a.stop.load(Ordering::Relaxed) != STOPPED
        })
    }
    fn received(&self, from: &str, result: Result<Vec<PathBuf>, OpError>) {
        let from = from.to_string();
        engine().tell(match result {
            Ok(made) => {
                let (items, folder) = (made.len(), made.first().and_then(|p| p.parent()).map(PathBuf::from));
                engine().history.add(Kind::Made, made.into_iter().map(|p| (p.clone(), p)).collect());
                engine().refresh_all();
                News::Arrived { from, items, folder, problem: None }
            }
            Err(OpError::Cancelled) => return,
            Err(e) => News::Arrived { from, items: 0, folder: None, problem: Some(e.to_string()) },
        });
    }
}

// ------------------------------------------------------------------ pictures
type Wanted = (String, PathBuf, i32, bool);
static WANTED: Mutex<Vec<Wanted>> = Mutex::new(Vec::new());
static MORE: parking_lot::Condvar = parking_lot::Condvar::new();

/// Asks for the picture of a file. The newest wish comes first: that is what is on the screen now.
pub fn draw(key: String, path: PathBuf, size: i32, icon: bool) {
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| (0..4).for_each(|_| _ = std::thread::spawn(draw_all)));
    WANTED.lock().push((key, path, size, icon));
    MORE.notify_one();
}
fn draw_all() {
    loop {
        let (key, path, size, icon) = {
            let mut w = WANTED.lock();
            loop {
                match w.pop() {
                    Some(x) => break x,
                    None => MORE.wait(&mut w),
                }
            }
        };
        engine().tell(News::Picture(key, preview::picture(&path, size, icon).ok().map(|b| Arc::new(Image::from_bytes(ImageFormat::Png, b)))));
    }
}
