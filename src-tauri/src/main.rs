#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::Serialize;
use tauri::http::{Request, Response, StatusCode};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use vynk_core::archive::{self, ZipError};
use vynk_core::ask::Ask;
use vynk_core::brain::Helper;
use vynk_core::recent::{self, Recent};
use vynk_core::disk::{self, Space, KindRow, SpaceView, Twins};
use vynk_core::entry::Entry;
use vynk_core::index::Index;
use vynk_core::library::{Info, Library, Settings, Version};
use vynk_core::ops::{self, OpError, Transfer, Ui};
use vynk_core::places::{Drive, Place};
use vynk_core::nearby::{self, Nearby, Question};
use vynk_core::rules::{FolderRule, Rules, Step as RuleStep};
use vynk_core::search::Scope;
use vynk_core::session::{Finder, Groups, Resync, Rows, Session, Status};
use vynk_core::undo::{History, Kind, Report};
use vynk_core::view::ViewSpec;
use vynk_core::renames::{self, Plan, Rule};
use vynk_core::details::Details;
use vynk_core::disk::Block;
use vynk_core::away::{self, Act};
use vynk_core::remote::{self, Wish};
use vynk_core::{bin, iso, phone, convert as convert_file, details, packed, takeover, tags, clipboard, paths, places, preview, shell};

#[derive(Default)]
struct Tabs(Mutex<HashMap<u32, Arc<Session>>>);

type Res<T> = Result<T, String>;

/// What the interface hears after a file operation.
#[derive(Serialize)]
struct Outcome {
    /// False when the user cancelled.
    done: bool,
    /// How many items Ctrl+Z would take back.
    undoable: usize,
    /// How many can't be taken back: they replaced a file or were deleted for good.
    lost: usize,
    /// Asked to move, but only copied: the originals are still where they were.
    kept: bool,
}

/// Notes what was done, so that it can be undone; also what was done before a cancel or a failure.
fn finish(history: &History, kind: Kind, (report, result): (Report, Result<(), OpError>)) -> Res<Outcome> {
    let (undoable, lost) = (report.pairs.len(), report.lost);
    history.add(kind, report.pairs);
    match result {
        Ok(()) => Ok(Outcome { done: true, undoable, lost, kept: false }),
        Err(OpError::Cancelled) => Ok(Outcome { done: false, undoable, lost, kept: false }),
        Err(e) => Err(e.to_string()),
    }
}

/// Changes something in an archive, on a server or on a phone. Only an archive can be put back as it was.
async fn elsewhere(app: AppHandle, ui: Ui, what: Act, id: u32) -> Res<Outcome> {
    let handle = app.clone();
    job(app, id, move |step| {
        let _busy = Busy::new();
        let (pairs, result) = match away::act(what, ui, &mut |a, b| step(a, b)) {
            Ok(p) => (p, Ok(())),
            Err(e) => (Vec::new(), Err(e)),
        };
        let r = finish(&handle.state::<History>(), Kind::Edit, (Report::of(pairs), result));
        refresh_all(&handle);
        r
    })
    .await?
}

fn refresh_all(app: &AppHandle) {
    let all: Vec<Arc<Session>> = app.state::<Tabs>().0.lock().values().cloned().collect();
    all.iter().for_each(|s| s.refresh());
}

/// The Recycle Bin, where it is open.
fn refresh_bin(app: &AppHandle) {
    let all: Vec<Arc<Session>> = app.state::<Tabs>().0.lock().values().filter(|s| in_bin(s)).cloned().collect();
    all.iter().for_each(|s| s.refresh());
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

fn kind_of(t: Transfer) -> Kind {
    if t == Transfer::Move { Kind::Move } else { Kind::Copy }
}

impl Tabs {
    fn get_or_new(&self, app: AppHandle, tab: u32) -> Arc<Session> {
        let new = || {
            Session::new(tab, Arc::new(move |s: Status| {
                let _ = app.emit("status", s);
            }))
        };
        self.0.lock().entry(tab).or_insert_with(new).clone()
    }

    fn get(&self, tab: u32) -> Res<Arc<Session>> {
        self.0.lock().get(&tab).cloned().ok_or_else(|| "This tab is closed.".into())
    }
}

const PACKED: &str = "This works only with files on this PC. Copy them out first.";

/// Items to do something to.
fn chosen(s: &Session, ids: &[u32]) -> Res<Vec<PathBuf>> {
    let items = to_read(s, ids)?;
    if items.iter().any(|p| away::within(p)) { Err(PACKED.into()) } else { Ok(items) }
}

/// Items only to look at or copy; they may be in an archive.
fn to_read(s: &Session, ids: &[u32]) -> Res<Vec<PathBuf>> {
    if in_bin(s) {
        return Err("This is in the Recycle Bin. Restore it first.".into());
    }
    listed(s, ids)
}

fn in_bin(s: &Session) -> bool {
    s.folder().is_some_and(|f| bin::is(&f))
}

fn listed(s: &Session, ids: &[u32]) -> Res<Vec<PathBuf>> {
    s.paths(ids).ok_or_else(|| "The folder has changed since you selected these items. Select them again.".into())
}

fn open_dir(s: &Session) -> Res<PathBuf> {
    let dir = folder_of(s)?;
    if away::is_place(&dir) { Err(PACKED.into()) } else { Ok(dir) }
}

/// The open folder, wherever it is.
fn folder_of(s: &Session) -> Res<PathBuf> {
    s.folder().ok_or_else(|| "These are search results. Open a folder to put something in it.".into())
}

fn hwnd(w: &WebviewWindow) -> Res<isize> {
    w.hwnd().map(|h| h.0 as isize).map_err(|e| e.to_string())
}

/// Disk work runs off the window's thread and off the async threads.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Res<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|_| "The operation stopped unexpectedly.".to_string())
}

#[tauri::command]
async fn open_folder(app: AppHandle, tabs: State<'_, Tabs>, tab: u32, path: String, spec: ViewSpec) -> Res<Status> {
    let path = paths::parse(&path).ok_or("Type a full path, such as C:\\Users.")?;
    let session = tabs.get_or_new(app, tab);
    blocking(move || {
        session.open(&path, spec);
        session.status()
    })
    .await
}

/// Looks for `text` in the folder `base` and everything in it, or on the whole PC when `base` is empty.
#[tauri::command]
async fn search(app: AppHandle, tabs: State<'_, Tabs>, index: State<'_, Names>, library: State<'_, Shelf>, tab: u32, label: String, base: String, text: String, spec: ViewSpec) -> Res<Status> {
    let query = Ask::new(&text).ok_or("Type something to look for.")?;
    // "tag:red" is no search in names but a list of its own
    let colour = text.strip_prefix("tag:").filter(|c| base.is_empty() && tags::COLOURS.contains(c)).map(str::to_string);
    let folder = if base.is_empty() { None } else { Some(paths::parse(&base).filter(|f| away::far(f).is_none()).ok_or("Searching in subfolders works only on this PC. Here you can filter the open folder.")?) };
    let session = tabs.get_or_new(app, tab);
    let library = library.0.clone();
    let index = index.0.clone();
    blocking(move || {
        let mut more: Vec<Finder> = Vec::new();
        let nowhere = Scope { stages: Vec::new(), skip: Vec::new() };
        if let Some(c) = colour {
            session.search(label, &nowhere, None, &query, spec, vec![Box::new(move || tags::with(&c))]);
            return session.status();
        }
        if let Ok(l) = library {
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
        session.search(label, &scope, Some(&index), &query, spec, more);
        session.status()
    })
    .await
}

/// The names on the PC's own drives.
struct Names(Arc<Index>);

#[derive(Serialize)]
struct Hit {
    id: usize,
    path: PathBuf,
    dir: bool,
    at: i64,
}

/// The best few names that fit, while somebody is still typing. Empty until the names are known.
#[tauri::command]
async fn quick(app: AppHandle, text: String) -> Res<Vec<Hit>> {
    blocking(move || {
        let index = &app.state::<Names>().0;
        let Some(query) = Ask::new(&text).filter(|_| index.ready()) else { return Vec::new() };
        let mut found: Vec<Entry> = Vec::new();
        for (stage, scope) in Scope::this_pc().stages.into_iter().enumerate() {
            for root in scope {
                if stage == 0 || places::practice().is_none() {
                    found.extend(index.find(&root, &query, false, &[], 5000, &|| false));
                }
            }
        }
        // the best match first, then what changed last; the user's own folders come before the rest
        let mine: Vec<PathBuf> = places::places().into_iter().map(|p| p.path).collect();
        found.sort_by_cached_key(|e| {
            let path = e.path(std::path::Path::new(""));
            (e.rank, !mine.iter().any(|m| path.starts_with(m)), std::cmp::Reverse(e.modified))
        });
        let shown = app.state::<Shown>();
        let mut out: Vec<Hit> = Vec::new();
        for e in found {
            let path = e.path(std::path::Path::new(""));
            if out.len() == 8 {
                break;
            }
            if !out.iter().any(|h| h.path == path) {
                out.push(Hit { id: shown.id(&path), dir: e.is_dir(), at: e.modified, path });
            }
        }
        out
    })
    .await
}

/// Ends a search or a slow folder when the tab goes Home.
#[tauri::command]
async fn stop(tabs: State<'_, Tabs>, tab: u32) -> Res<()> {
    match tabs.get(tab) {
        Ok(s) => blocking(move || s.close()).await,
        Err(_) => Ok(()), // nothing was opened in it yet
    }
}

#[tauri::command]
async fn resolve(base: String, text: String) -> Res<Option<PathBuf>> {
    blocking(move || paths::resolve(&base, &text)).await
}

#[tauri::command]
async fn close_tab(tabs: State<'_, Tabs>, tab: u32) -> Res<()> {
    let session = tabs.0.lock().remove(&tab);
    if let Some(s) = session {
        blocking(move || s.close()).await?;
    }
    Ok(())
}

#[tauri::command]
async fn refresh(tabs: State<'_, Tabs>, tab: u32) -> Res<()> {
    let s = tabs.get(tab)?;
    blocking(move || s.refresh()).await
}

#[tauri::command]
async fn set_view(tabs: State<'_, Tabs>, tab: u32, spec: ViewSpec) -> Res<()> {
    let s = tabs.get(tab)?;
    blocking(move || s.set_spec(spec)).await
}

#[tauri::command]
async fn rows(tabs: State<'_, Tabs>, tab: u32, start: usize, end: usize) -> Res<Rows> {
    Ok(tabs.get(tab)?.rows(start, end))
}

#[tauri::command]
async fn groups(tabs: State<'_, Tabs>, tab: u32) -> Res<Groups> {
    let s = tabs.get(tab)?;
    blocking(move || s.groups()).await
}

#[tauri::command]
async fn range(tabs: State<'_, Tabs>, tab: u32, a: usize, b: usize) -> Res<Vec<u32>> {
    Ok(tabs.get(tab)?.range(a, b))
}

#[tauri::command]
async fn resync(tabs: State<'_, Tabs>, tab: u32, ids: Vec<u32>, focus: Option<u32>) -> Res<Resync> {
    Ok(tabs.get(tab)?.resync(ids, focus))
}

#[tauri::command]
async fn locate(tabs: State<'_, Tabs>, tab: u32, name: String) -> Res<Option<(usize, u32)>> {
    Ok(tabs.get(tab)?.locate(&name))
}

#[tauri::command]
async fn find_prefix(tabs: State<'_, Tabs>, tab: u32, text: String, from: usize) -> Res<Option<(usize, u32)>> {
    Ok(tabs.get(tab)?.find_prefix(&text, from))
}

#[derive(Serialize)]
struct Home {
    places: Vec<Place>,
    drives: Vec<Drive>,
    clouds: Vec<Place>,
    /// Drives that are disc images we opened.
    discs: Vec<PathBuf>,
    remotes: Vec<Place>,
}

#[tauri::command]
async fn home() -> Res<Home> {
    blocking(|| {
        let drives = places::drives();
        let discs = drives.iter().map(|d| d.path.clone()).filter(|d| iso::ours(d)).collect();
        let remotes = remote::connections().into_iter().map(|c| Place { path: PathBuf::from(remote::ROOT).join(&c.name), name: c.name, kind: if matches!(c.kind.as_str(), "sftp" | "ftp") { "network" } else { "cloud" } }).collect();
        Home { places: places::places(), drives, clouds: places::clouds(), discs, remotes }
    })
    .await
}

/// The phones and cameras that are connected. On its own, because one that is locked or asleep answers late.
#[tauri::command]
async fn phones() -> Res<Vec<Place>> {
    blocking(|| phone::connected().into_iter().map(|n| Place { kind: "phone", path: PathBuf::from(phone::ROOT).join(&n), name: n }).collect()).await
}

#[tauri::command]
async fn eject(drive: PathBuf) -> Res<()> {
    blocking(move || iso::eject(&drive)).await
}

/// Whether the helper for connections is there.
#[tauri::command]
async fn can_connect() -> Res<bool> {
    blocking(remote::ready).await
}

fn or_cancelled<T>(r: Result<T, OpError>) -> Res<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(OpError::Cancelled) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Fetches that helper. False when cancelled.
#[tauri::command]
async fn get_helper(app: AppHandle, id: u32) -> Res<bool> {
    job(app, id, |step| or_cancelled(remote::install(&mut |a, b| step(a, b))).map(|r| r.is_some())).await?
}

/// What tells an SFTP server from another: its keys, and a short form to compare.
#[tauri::command]
async fn probe(host: String, port: String) -> Res<(String, String)> {
    blocking(move || remote::probe(host.trim(), port.trim())).await?.map_err(|e| e.to_string())
}

/// Makes a connection and returns the folder to open. Nothing when cancelled.
#[tauri::command]
async fn connect(app: AppHandle, wish: Wish, id: u32) -> Res<Option<PathBuf>> {
    job(app, id, move |step| or_cancelled(remote::add(&wish, &mut |a, b| step(a, b))).map(|n| n.map(|n| PathBuf::from(remote::ROOT).join(n)))).await?
}

#[tauri::command]
async fn disconnect(name: String) -> Res<()> {
    blocking(move || remote::remove(&name)).await?.map_err(|e| e.to_string())
}

/// Puts a copy that was changed in another program back where it came from. False when cancelled.
#[tauri::command]
async fn save_back(app: AppHandle, window: WebviewWindow, copy: u32, id: u32) -> Res<Outcome> {
    let ui = Ui::Window(hwnd(&window)?);
    let handle = app.clone();
    job(app, id, move |step| {
        let _busy = Busy::new();
        let (pairs, result) = match away::bring_back(copy, ui, &mut |a, b| step(a, b)) {
            Ok(p) => (p, Ok(())),
            Err(e) => (Vec::new(), Err(e)),
        };
        let r = finish(&handle.state::<History>(), Kind::Edit, (Report::of(pairs), result));
        refresh_all(&handle);
        r
    })
    .await?
}

/// The windows by name and handle, and what a new one is to open: its tabs, as the interface wrote them.
#[derive(Default)]
struct Windows {
    open: Mutex<Vec<(String, isize)>>,
    handed: Mutex<HashMap<String, String>>,
}

/// The window that hears about things from outside: the one in front, or the first.
fn front(app: &AppHandle) -> Option<WebviewWindow> {
    let labels: Vec<String> = app.state::<Windows>().open.lock().iter().map(|w| w.0.clone()).collect();
    let all: Vec<WebviewWindow> = labels.iter().filter_map(|l| app.get_webview_window(l)).collect();
    all.iter().find(|w| w.is_focused().unwrap_or(false)).or(all.first()).cloned()
}

#[derive(Clone, Serialize)]
struct Told<T: Clone> {
    window: String,
    what: T,
}

/// Every window hears an event; the one that is meant knows itself by its name.
fn tell<T: Clone + Serialize>(app: &AppHandle, event: &str, what: T) {
    if let Some(w) = front(app) {
        let _ = app.emit(event, Told { window: w.label().into(), what });
    }
}

/// Opens another window with these tabs, at a place on the screen when one is given.
#[tauri::command]
async fn new_window(app: AppHandle, tabs: String, at: Option<(f64, f64)>) -> Res<()> {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let label = format!("win-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let mut config = app.config().app.windows.first().cloned().ok_or("No window can be made.")?;
    config.label = label.clone();
    if let Some((x, y)) = at {
        (config.x, config.y) = (Some(x), Some(y));
    }
    let known = app.state::<Windows>();
    known.handed.lock().insert(label.clone(), tabs);
    let window = WebviewWindowBuilder::from_config(&app, &config).and_then(|b| b.build()).map_err(|e| e.to_string())?;
    known.open.lock().push((label, hwnd(&window)?));
    Ok(())
}

/// The tabs that a new window was given. Asked for once.
#[tauri::command]
fn handed(window: WebviewWindow, known: State<'_, Windows>) -> Option<String> {
    known.handed.lock().remove(window.label())
}

/// How far the numbers of one window's tabs are from the next one's.
const APART: u32 = 1_000_000;

/// Lets go of everything a closed window had open.
fn forget(app: &AppHandle, label: &str) {
    let n = label.strip_prefix("win-").and_then(|n| n.parse::<u32>().ok()).unwrap_or(0);
    let gone: Vec<Arc<Session>> = {
        let tabs = app.state::<Tabs>();
        let mut all = tabs.0.lock();
        let ids: Vec<u32> = all.keys().copied().filter(|t| t / APART == n).collect();
        ids.iter().filter_map(|i| all.remove(i)).collect()
    };
    gone.iter().for_each(|s| s.close());
    app.state::<Found>().0.lock().remove(label);
}

/// Every file the Home page has shown, so that it can only ask for those. A number stays with its file.
#[derive(Default)]
struct Shown(Mutex<Vec<PathBuf>>);
impl Shown {
    fn id(&self, path: &PathBuf) -> usize {
        let mut all = self.0.lock();
        all.iter().position(|p| p == path).unwrap_or_else(|| {
            all.push(path.clone());
            all.len() - 1
        })
    }
}

#[derive(Serialize)]
struct RecentRow {
    id: usize,
    #[serde(flatten)]
    file: Recent,
}

#[tauri::command]
async fn recent(app: AppHandle) -> Res<Vec<RecentRow>> {
    blocking(move || {
        let files = recent::recent(8);
        let shown = app.state::<Shown>();
        files.into_iter().map(|file| RecentRow { id: shown.id(&file.path), file }).collect()
    })
    .await
}

#[tauri::command]
async fn open_recent(shown: State<'_, Shown>, id: usize) -> Res<Option<PathBuf>> {
    let path = shown.0.lock().get(id).cloned().ok_or("This file isn't in the list any more.")?;
    blocking(move || launch(path)).await?
}

/// Opens a file with its program. A disc image becomes a drive instead, which is returned.
fn launch(path: PathBuf) -> Res<Option<PathBuf>> {
    if iso::is_disc(&path.to_string_lossy()) {
        return iso::open(&path).map(Some);
    }
    shell::open(path).map(|()| None).map_err(|e| e.to_string())
}

#[tauri::command]
async fn open_file(tabs: State<'_, Tabs>, tab: u32, id: u32) -> Res<Option<PathBuf>> {
    let path = to_read(&*tabs.get(tab)?, &[id])?.remove(0);
    blocking(move || {
        if away::within(&path) {
            let copy = away::look(&path, &mut |_, _| true).map_err(|e| e.to_string())?;
            // an archive in an archive is gone into as well
            if copy.file_name().is_some_and(|n| packed::is_archive(&n.to_string_lossy())) {
                away::opened(&copy, &path);
                return Ok(Some(copy));
            }
            away::opened(&copy, &path);
            return launch(copy);
        }
        launch(path)
    })
    .await?
}

/// Takes items out of an archive ahead of copying, dragging or (with `look`) showing them, with progress. False when cancelled.
#[tauri::command]
async fn fetch(app: AppHandle, tabs: State<'_, Tabs>, tab: u32, ids: Vec<u32>, look: bool, id: u32) -> Res<bool> {
    let items = to_read(&*tabs.get(tab)?, &ids)?;
    job(app, id, move |step| {
        let mut step = |a, b| step(a, b);
        let r = if look { away::look(&items[0], &mut step).map(|_| ()) } else { away::real(items, &mut step).map(|_| ()) };
        match r {
            Ok(()) => Ok(true),
            Err(ZipError::Cancelled) => Ok(false),
            Err(e) => Err(e.to_string()),
        }
    })
    .await?
}

/// Gives the password of the open archive, or of the chosen one. False when it is the wrong one.
#[tauri::command]
async fn unlock(tabs: State<'_, Tabs>, tab: u32, id: Option<u32>, password: String) -> Res<bool> {
    let s = tabs.get(tab)?;
    let path = match id {
        Some(id) => to_read(&s, &[id])?.remove(0),
        None => s.status().packed.ok_or("This archive isn't open any more.")?.into(),
    };
    blocking(move || match packed::unlock(&path, &password) {
        Ok(()) => {
            s.refresh();
            Ok(true)
        }
        Err(ZipError::Locked) => Ok(false),
        Err(e) => Err(e.to_string()),
    })
    .await?
}

#[tauri::command]
async fn new_folder(app: AppHandle, window: WebviewWindow, tabs: State<'_, Tabs>, tab: u32, job: u32) -> Res<String> {
    let s = tabs.get(tab)?;
    let dir = folder_of(&s)?;
    if away::is_place(&dir) {
        let (d, ui) = (dir.clone(), Ui::Window(hwnd(&window)?));
        let name = blocking(move || away::new_name(&d)).await??;
        elsewhere(app, ui, Act::Folder(dir.join(&name)), job).await?;
        return Ok(name);
    }
    blocking(move || {
        let name = ops::new_folder(&dir).map_err(|e| e.to_string())?;
        let made = dir.join(&name);
        app.state::<History>().add(Kind::NewFolder, vec![(made.clone(), made)]);
        s.refresh();
        Ok(name)
    })
    .await?
}

#[tauri::command]
async fn rename(app: AppHandle, window: WebviewWindow, tabs: State<'_, Tabs>, tab: u32, id: u32, name: String, job: u32) -> Res<Outcome> {
    let (s, ui) = (tabs.get(tab)?, Ui::Window(hwnd(&window)?));
    let path = to_read(&s, &[id])?.remove(0);
    if away::within(&path) {
        return elsewhere(app, ui, Act::Rename(path, name), job).await;
    }
    blocking(move || {
        let _busy = Busy::new();
        let r = finish(&app.state::<History>(), Kind::Rename, ops::rename(&path, &name, ui));
        if r.as_ref().is_ok_and(|o| o.undoable > 0) {
            s.renamed(id, &name);
        }
        s.refresh();
        r
    })
    .await?
}

/// The chosen items in the order they are shown, and whether each is a folder.
fn in_order(s: &Session, ids: &[u32]) -> Res<Vec<(PathBuf, bool)>> {
    let ids = s.resync(ids.to_vec(), None).ids;
    Ok(chosen(s, &ids)?.into_iter().map(|p| (p.is_dir(), p)).map(|(d, p)| (p, d)).collect())
}

#[tauri::command]
async fn plan_names(tabs: State<'_, Tabs>, tab: u32, ids: Vec<u32>, rule: Rule) -> Res<Vec<Plan>> {
    let s = tabs.get(tab)?;
    blocking(move || Ok(renames::plan(&in_order(&s, &ids)?, &rule))).await?
}

#[tauri::command]
async fn rename_all(app: AppHandle, window: WebviewWindow, tabs: State<'_, Tabs>, tab: u32, ids: Vec<u32>, rule: Rule) -> Res<Outcome> {
    let (s, ui) = (tabs.get(tab)?, Ui::Window(hwnd(&window)?));
    blocking(move || {
        let _busy = Busy::new();
        let items = in_order(&s, &ids)?;
        let r = finish(&app.state::<History>(), Kind::Rename, renames::rename(&items, &rule, ui));
        for (id, (path, _)) in s.resync(ids, None).ids.into_iter().zip(&items) {
            if std::fs::symlink_metadata(paths::verbatim(path)).is_err()
                && let Some(p) = renames::plan(&items, &rule).iter().find(|p| path.file_name().is_some_and(|n| n.to_string_lossy() == p.old))
            {
                s.renamed(id, &p.new);
            }
        }
        s.refresh();
        r
    })
    .await?
}

#[tauri::command]
async fn recycle(app: AppHandle, window: WebviewWindow, tabs: State<'_, Tabs>, tab: u32, ids: Vec<u32>, job: u32) -> Res<Outcome> {
    let (s, ui) = (tabs.get(tab)?, Ui::Window(hwnd(&window)?));
    let items = to_read(&s, &ids)?;
    if items.iter().any(|p| away::within(p)) {
        return elsewhere(app, ui, Act::Delete(items), job).await;
    }
    blocking(move || {
        let _busy = Busy::new();
        let r = finish(&app.state::<History>(), Kind::Recycle, ops::recycle(&items, ui));
        s.refresh();
        refresh_bin(&app);
        r
    })
    .await?
}

/// Items in the open Recycle Bin, or without any chosen, everything in it.
fn thrown(s: &Session, ids: &[u32]) -> Res<Vec<PathBuf>> {
    match (in_bin(s), ids.is_empty()) {
        (false, _) => Err("The Recycle Bin isn't open here.".into()),
        (_, true) => Ok(bin::list().iter().map(|e| e.path(std::path::Path::new(""))).collect()),
        _ => listed(s, ids),
    }
}

#[tauri::command]
async fn restore(app: AppHandle, window: WebviewWindow, tabs: State<'_, Tabs>, tab: u32, ids: Vec<u32>) -> Res<Outcome> {
    let (s, ui) = (tabs.get(tab)?, Ui::Window(hwnd(&window)?));
    blocking(move || {
        let _busy = Busy::new();
        let r = finish(&app.state::<History>(), Kind::Made, bin::put_back(&thrown(&s, &ids)?, ui));
        refresh_all(&app);
        r
    })
    .await?
}

/// Deletes for good. The interface has asked.
#[tauri::command]
async fn erase(app: AppHandle, tabs: State<'_, Tabs>, tab: u32, ids: Vec<u32>, id: u32) -> Res<bool> {
    let s = tabs.get(tab)?;
    let handle = app.clone();
    job(app, id, move |step| {
        let _busy = Busy::new();
        let r = or_cancelled(bin::erase_all(&thrown(&s, &ids)?, &mut |a, b| step(a, b)));
        refresh_bin(&handle);
        r.map(|r| r.is_some())
    })
    .await?
}

#[tauri::command]
async fn copy(window: WebviewWindow, tabs: State<'_, Tabs>, tab: u32, ids: Vec<u32>, kind: Transfer) -> Res<()> {
    let s = tabs.get(tab)?;
    let (items, owner) = (if kind == Transfer::Move { chosen(&s, &ids)? } else { to_read(&s, &ids)? }, hwnd(&window)?);
    blocking(move || {
        let items = away::real(items, &mut |_, _| true).map_err(|e| e.to_string())?;
        clipboard::set_files(kind, &items, owner).map_err(|e| e.to_string())
    })
    .await?
}

#[tauri::command]
async fn paste(app: AppHandle, window: WebviewWindow, tabs: State<'_, Tabs>, tab: u32, job: u32) -> Res<Outcome> {
    let (s, owner) = (tabs.get(tab)?, hwnd(&window)?);
    let dest = folder_of(&s)?;
    if away::is_place(&dest) {
        let (kind, items) = blocking(move || clipboard::files(owner)).await?.map_err(|e| e.to_string())?.ok_or("There are no files on the clipboard to paste here.")?;
        let r = elsewhere(app, Ui::Window(owner), Act::Add(items, dest), job).await?;
        return Ok(Outcome { kept: kind == Transfer::Move && r.done, ..r });
    }
    self::job(app.clone(), job, move |step| {
        let _busy = Busy::new();
        let Some((kind, items)) = clipboard::files(owner).map_err(|e| e.to_string())? else {
            // a copied picture or text becomes a file
            let Some((stem, dot, content)) = clipboard::content(owner).map_err(|e| e.to_string())? else {
                return Err("There is nothing on the clipboard to paste here.".into());
            };
            let made = archive::save_new(&dest, stem, dot, &content).map_err(|e| e.to_string())?;
            app.state::<History>().add(Kind::Made, vec![(made.clone(), made)]);
            s.refresh();
            return Ok(Outcome { done: true, undoable: 1, lost: 0, kept: false });
        };
        let r = finish(&app.state::<History>(), kind_of(kind), ops::transfer_fast(kind, &items, &dest, Ui::Window(owner), &mut |a, b| step(a, b)));
        if kind == Transfer::Move && r.as_ref().is_ok_and(|o| o.done) {
            let _ = clipboard::clear(owner);
        }
        s.refresh();
        r
    })
    .await?
}

/// Makes a file of another kind out of each item. Returns how many were made; what went wrong is an error, with those before it kept.
#[tauri::command]
async fn convert(app: AppHandle, tabs: State<'_, Tabs>, tab: u32, ids: Vec<u32>, to: String, id: u32) -> Res<Option<usize>> {
    let s = tabs.get(tab)?;
    let items = chosen(&s, &ids)?;
    let handle = app.clone();
    job(app, id, move |step| {
        let _busy = Busy::new();
        let (mut made, all) = (Vec::new(), items.len() as u64);
        let mut wrong = None;
        for (i, item) in items.iter().enumerate() {
            // each file is a hundredth part done after another
            match convert_file::convert(item, &to, &mut |at, of| step(i as u64 * 100 + at * 100 / of.max(1), all * 100)) {
                Ok(p) => made.push((p.clone(), p)),
                Err(e) => {
                    wrong = Some(e);
                    break;
                }
            }
            if !step((i as u64 + 1) * 100, all * 100) {
                wrong = Some(ZipError::Cancelled);
                break;
            }
        }
        let n = made.len();
        handle.state::<History>().add(Kind::Made, made);
        s.refresh();
        match wrong {
            None => Ok(Some(n)),
            Some(ZipError::Cancelled) => Ok(None),
            Some(e) => Err(e.to_string()),
        }
    })
    .await?
}

/// Whether folders open in VynK Files instead of File Explorer, and with `on`, changes it.
#[tauri::command]
async fn takes_over(on: Option<bool>) -> Res<bool> {
    blocking(move || {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        if let Some(on) = on {
            // a program that is only tried out would leave folders that don't open
            if on && (cfg!(debug_assertions) || places::practice().is_some() || !exe.with_file_name("uninstall.exe").is_file()) {
                return Err("This works only once VynK Files is installed with its installer.".into());
            }
            takeover::set(&exe, on)?;
        }
        Ok(takeover::on(&exe))
    })
    .await?
}

/// The folder the program was started with. Asked for once.
struct Start(Mutex<Option<String>>);

#[tauri::command]
fn started_with(start: State<'_, Start>) -> Option<String> {
    start.0.lock().take()
}

/// What Windows hands over when a folder is to be opened: a folder, or a file to show.
fn asked_for(args: impl IntoIterator<Item = String>) -> Option<String> {
    let path = paths::parse(&args.into_iter().nth(1)?)?;
    let folder = away::is_place(&path) || path.is_dir();
    Some(if folder { path } else { path.parent()?.into() }.to_string_lossy().into_owned())
}

/// Makes a copy of each item beside it.
#[tauri::command]
async fn duplicate(app: AppHandle, window: WebviewWindow, tabs: State<'_, Tabs>, tab: u32, ids: Vec<u32>) -> Res<Outcome> {
    let (s, ui) = (tabs.get(tab)?, Ui::Window(hwnd(&window)?));
    let (items, dir) = (chosen(&s, &ids)?, open_dir(&s)?);
    blocking(move || {
        let _busy = Busy::new();
        let r = finish(&app.state::<History>(), Kind::Copy, ops::transfer(Transfer::Copy, &items, &dir, ui));
        s.refresh();
        r
    })
    .await?
}

/// Gives items a colour, or takes it away.
#[tauri::command]
async fn set_tag(app: AppHandle, tabs: State<'_, Tabs>, tab: u32, ids: Vec<u32>, colour: Option<String>) -> Res<()> {
    let items = chosen(&*tabs.get(tab)?, &ids)?;
    blocking(move || {
        tags::set(&items, colour.as_deref())?;
        let all: Vec<Arc<Session>> = app.state::<Tabs>().0.lock().values().cloned().collect();
        all.iter().for_each(|s| s.redraw());
        Ok(())
    })
    .await?
}

/// How the items of one pane differ from those of the other.
#[tauri::command]
async fn compare(tabs: State<'_, Tabs>, tab: u32, other: u32) -> Res<Vec<(u32, &'static str)>> {
    let (s, o) = (tabs.get(tab)?, tabs.get(other)?);
    blocking(move || s.compare(&o)).await
}

#[tauri::command]
async fn read_details(tabs: State<'_, Tabs>, tab: u32, id: u32) -> Res<Details> {
    let path = chosen(&*tabs.get(tab)?, &[id])?.remove(0);
    blocking(move || details::details(&path)).await
}

#[derive(Serialize)]
struct Total {
    size: u64,
    files: u64,
}

/// Adds up everything in the chosen items. Nothing when cancelled.
#[tauri::command]
async fn folder_size(app: AppHandle, tabs: State<'_, Tabs>, tab: u32, ids: Vec<u32>, id: u32) -> Res<Option<Total>> {
    let items = chosen(&*tabs.get(tab)?, &ids)?;
    job(app, id, move |step| {
        let mut all = Total { size: 0, files: 0 };
        for p in items {
            let meta = std::fs::symlink_metadata(paths::verbatim(&p)).map_err(|e| e.to_string())?;
            if meta.is_dir() {
                let before = all.files;
                let Some(v) = Space::read(&p, &|n| step(before + n, 0)).and_then(|s| s.view(0)) else { return Ok(None) };
                (all.size, all.files) = (all.size + v.size, all.files + u64::from(v.files));
            } else {
                (all.size, all.files) = (all.size + meta.len(), all.files + 1);
            }
        }
        Ok(Some(all))
    })
    .await?
}

/// Files dropped on the window. `folder` is the folder row under the pointer, if any; `to` a folder elsewhere in the window. From another program a drop copies
/// (Shift moves); from this window it moves (Ctrl copies).
#[tauri::command]
async fn drop_files(app: AppHandle, window: WebviewWindow, tabs: State<'_, Tabs>, tab: u32, files: Vec<PathBuf>, folder: Option<u32>, to: Option<String>, internal: bool, job: u32) -> Res<Outcome> {
    let (ctrl, shift) = shell::modifiers();
    let kind = if shift || (internal && !ctrl) { Transfer::Move } else { Transfer::Copy };
    let ui = Ui::Window(hwnd(&window)?);
    let dest = match (to, folder) {
        (Some(to), _) => paths::parse(&to).ok_or("Nothing can be put here.")?,
        (_, Some(id)) => to_read(&*tabs.get(tab)?, &[id])?.remove(0),
        _ => folder_of(&*tabs.get(tab)?)?,
    };
    if bin::is(&dest) {
        return blocking(move || {
            let _busy = Busy::new();
            let r = finish(&app.state::<History>(), Kind::Recycle, ops::recycle(&files, ui));
            refresh_all(&app);
            r
        })
        .await?;
    }
    if away::is_place(&dest) {
        let r = elsewhere(app, ui, Act::Add(files, dest), job).await?;
        return Ok(Outcome { kept: kind == Transfer::Move && r.done, ..r });
    }
    let handle = app.clone();
    self::job(app, job, move |step| {
        let _busy = Busy::new();
        if !dest.is_dir() {
            return Err("This folder isn't there any more.".into());
        }
        let r = finish(&handle.state::<History>(), kind_of(kind), ops::transfer_fast(kind, &files, &dest, ui, &mut |a, b| step(a, b)));
        refresh_all(&handle);
        r
    })
    .await?
}

#[tauri::command]
async fn windows_menu(window: WebviewWindow, tabs: State<'_, Tabs>, tab: u32, ids: Vec<u32>) -> Res<()> {
    let (items, owner) = (chosen(&*tabs.get(tab)?, &ids)?, hwnd(&window)?);
    blocking(move || shell::show_menu(items, owner)).await?.map_err(|e| e.to_string())
}

/// Resolves when the drag has ended.
#[tauri::command]
async fn drag_out(window: WebviewWindow, tabs: State<'_, Tabs>, tab: u32, ids: Vec<u32>) -> Res<()> {
    let (items, owner) = (to_read(&*tabs.get(tab)?, &ids)?, hwnd(&window)?);
    blocking(move || {
        let items = away::real(items, &mut |_, _| true).map_err(|e| e.to_string())?;
        shell::drag(&items, owner).map_err(|e| e.to_string())
    })
    .await?
}

/// Long work that can be stopped, by the number the interface gave it.
#[derive(Default)]
struct Jobs(Mutex<HashMap<u32, Arc<AtomicBool>>>);

#[derive(Clone, Serialize)]
struct Step {
    job: u32,
    done: u64,
    /// 0 when it is not known.
    total: u64,
}

/// Runs `f` as a job. `f` gets a function that reports progress and answers whether to go on.
async fn job<T: Send + 'static>(app: AppHandle, id: u32, f: impl FnOnce(&(dyn Fn(u64, u64) -> bool + Sync)) -> T + Send + 'static) -> Res<T> {
    // it may have been cancelled before it got here
    let stop = app.state::<Jobs>().0.lock().entry(id).or_default().clone();
    let handle = app.clone();
    let r = blocking(move || {
        let last = Mutex::new(Instant::now());
        f(&|done, total| {
            // a few times a second is enough
            if done == u64::MAX {
                let _ = handle.emit("step", Step { job: id, done, total });
            } else if let Some(mut l) = last.try_lock()
                && l.elapsed() > Duration::from_millis(120)
            {
                *l = Instant::now();
                let _ = handle.emit("step", Step { job: id, done, total });
            }
            !stop.load(Ordering::Relaxed)
        })
    })
    .await;
    app.state::<Jobs>().0.lock().remove(&id);
    r
}

#[tauri::command]
fn cancel(jobs: State<'_, Jobs>, id: u32) {
    jobs.0.lock().entry(id).or_default().store(true, Ordering::Relaxed);
}

/// Packs items into a new archive, or with `unpack` a zip file into a new folder. Returns the new name; nothing when cancelled.
#[tauri::command]
async fn zip(app: AppHandle, tabs: State<'_, Tabs>, tab: u32, ids: Vec<u32>, unpack: bool, kind: String, id: u32) -> Res<Option<String>> {
    let s = tabs.get(tab)?;
    // without items, the archive that is open
    let mut items = match s.status().packed.filter(|_| unpack && ids.is_empty()) {
        Some(p) => vec![PathBuf::from(p)],
        None => chosen(&s, &ids)?,
    };
    if unpack && packed::is_ours(&items[0]) {
        return Err("This archive is itself in another place. Copy it into a folder on this PC first, then unpack it there.".into());
    }
    let handle = app.clone();
    job(app, id, move |step| {
        let _busy = Busy::new();
        let mut step = |a, b| step(a, b);
        let r = if unpack { packed::unpack(&items.remove(0), &mut step) } else { archive::pack(&items, &kind, &mut step) };
        let r = match r {
            Ok(made) => {
                let name = made.file_name().unwrap_or_default().to_string_lossy().into_owned();
                handle.state::<History>().add(Kind::Made, vec![(made.clone(), made)]);
                Ok(Some(name))
            }
            Err(ZipError::Cancelled) => Ok(None),
            Err(e) => Err(e.to_string()),
        };
        s.refresh();
        r
    })
    .await?
}

/// What was found out for the open tool window. Each window can have one, and must only ever act on its own.
#[derive(Default)]
struct Found(Mutex<HashMap<String, Arc<Finds>>>);
impl Found {
    fn of(&self, w: &WebviewWindow) -> Arc<Finds> {
        self.0.lock().entry(w.label().into()).or_default().clone()
    }
}

#[derive(Default)]
struct Finds {
    space: Mutex<Option<Space>>,
    twins: Mutex<Vec<Twins>>,
    /// What the folder rules would do, as it was shown.
    steps: Mutex<Vec<RuleStep>>,
}

/// Works out what fills a folder or drive. Nothing when cancelled.
#[tauri::command]
async fn read_space(app: AppHandle, window: WebviewWindow, path: String, id: u32) -> Res<Option<SpaceView>> {
    let base = paths::parse(&path).ok_or("This folder can't be read.")?;
    let finds = app.state::<Found>().of(&window);
    job(app, id, move |step| {
        let space = Space::read(&base, &|n| step(n, 0))?;
        let view = space.view(0);
        *finds.space.lock() = Some(space);
        view
    })
    .await
}

#[tauri::command]
fn view_space(window: WebviewWindow, found: State<'_, Found>, node: u32) -> Option<SpaceView> {
    found.of(&window).space.lock().as_ref()?.view(node)
}

#[tauri::command]
async fn view_map(app: AppHandle, window: WebviewWindow, node: u32) -> Res<Option<Block>> {
    let finds = app.state::<Found>().of(&window);
    blocking(move || finds.space.lock().as_ref()?.map(node)).await
}

/// What sorts of files fill a folder that was read.
#[tauri::command]
async fn view_types(app: AppHandle, window: WebviewWindow, node: u32) -> Res<Option<Vec<KindRow>>> {
    let finds = app.state::<Found>().of(&window);
    blocking(move || finds.space.lock().as_ref()?.types(node)).await
}

/// Finds files that are there more than once, in a folder or, without one, in all of the user's own.
#[tauri::command]
async fn find_twins(app: AppHandle, window: WebviewWindow, path: String, id: u32) -> Res<Option<Vec<Twins>>> {
    let roots = if path.is_empty() { places::places().into_iter().map(|p| p.path).collect() } else { vec![paths::parse(&path).ok_or("This folder can't be read.")?] };
    let finds = app.state::<Found>().of(&window);
    job(app, id, move |step| {
        let twins = disk::twins(&roots, &|n| step(n, 0))?;
        *finds.twins.lock() = twins.clone();
        Some(twins)
    })
    .await
}

/// Moves the chosen copies to the Recycle Bin. At least one of each stays.
#[tauri::command]
async fn recycle_twins(app: AppHandle, window: WebviewWindow, ids: Vec<u32>) -> Res<Outcome> {
    let ui = Ui::Window(hwnd(&window)?);
    let finds = app.state::<Found>().of(&window);
    blocking(move || {
        let _busy = Busy::new();
        let items = disk::spare(&finds.twins.lock(), &ids)?;
        let r = finish(&app.state::<History>(), Kind::Recycle, ops::recycle(&items, ui));
        let all: Vec<Arc<Session>> = app.state::<Tabs>().0.lock().values().cloned().collect();
        all.iter().for_each(|s| s.refresh());
        r
    })
    .await?
}

#[tauri::command]
async fn pick_folder(window: WebviewWindow) -> Res<Option<PathBuf>> {
    let owner = hwnd(&window)?;
    blocking(move || shell::pick_folder(owner)).await?.map_err(|e| e.to_string())
}

#[tauri::command]
fn rules(all: State<'_, Rules>) -> Vec<FolderRule> {
    all.all()
}

#[tauri::command]
async fn set_rules(app: AppHandle, rules: Vec<FolderRule>) -> Res<()> {
    blocking(move || app.state::<Rules>().set(rules)).await?
}

#[derive(Serialize)]
struct Planned {
    steps: Vec<RuleStep>,
    more: usize,
}

/// What the rules would do now. It is kept, so that exactly this can be done.
#[tauri::command]
async fn plan_rules(app: AppHandle, window: WebviewWindow) -> Res<Planned> {
    let finds = app.state::<Found>().of(&window);
    blocking(move || {
        let all: Vec<_> = app.state::<Rules>().all().into_iter().enumerate().collect();
        let steps = vynk_core::rules::plan(&all, &|_, _| false);
        let shown = Planned { steps: steps.iter().take(500).cloned().collect(), more: steps.len().saturating_sub(500) };
        *finds.steps.lock() = steps;
        shown
    })
    .await
}

fn run_rules(app: &AppHandle, steps: Vec<RuleStep>, ui: Ui, step: &(dyn Fn(u64, u64) -> bool + Sync)) -> Res<Outcome> {
    let _busy = Busy::new();
    let (reports, undoable, r) = app.state::<Rules>().apply(steps, ui, &mut |a, b| step(a, b));
    let history = app.state::<History>();
    let lost = reports.iter().map(|r| r.1.lost).sum();
    reports.into_iter().for_each(|(kind, r)| history.add(kind, r.pairs));
    refresh_all(app);
    or_cancelled(r).map(|r| Outcome { done: r.is_some(), undoable, lost, kept: false })
}

#[tauri::command]
async fn apply_rules(app: AppHandle, window: WebviewWindow, id: u32) -> Res<Outcome> {
    let ui = Ui::Window(hwnd(&window)?);
    let steps = std::mem::take(&mut *app.state::<Found>().of(&window).steps.lock());
    let handle = app.clone();
    job(app, id, move |step| run_rules(&handle, steps, ui, step)).await?
}

/// What the user is being asked by another PC, and who waits for the answer.
#[derive(Default)]
struct Asked(Mutex<HashMap<u32, std::sync::mpsc::Sender<bool>>>);

/// Between the part that talks to other PCs and the windows.
struct Door(AppHandle);

#[derive(Clone, Serialize)]
struct Asking {
    id: u32,
    question: Question,
}

#[derive(Clone, Serialize)]
struct Arrived {
    from: String,
    items: usize,
    folder: Option<PathBuf>,
    problem: Option<String>,
}

/// Numbers for what starts here and not in a window, far from those of the windows.
fn number() -> u32 {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(4_000_000_000);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Shows that files are arriving, until it is dropped.
struct Arriving {
    app: AppHandle,
    id: u32,
    stop: Arc<AtomicBool>,
    last: Instant,
    _busy: Busy,
}
impl Drop for Arriving {
    fn drop(&mut self) {
        self.app.state::<Jobs>().0.lock().remove(&self.id);
        let _ = self.app.emit("nearby-over", self.id);
    }
}

impl nearby::Host for Door {
    fn ask(&self, question: Question) -> bool {
        let (id, (tx, rx)) = (number(), std::sync::mpsc::channel());
        let asked = self.0.state::<Asked>();
        asked.0.lock().insert(id, tx);
        if let Some(w) = front(&self.0) {
            let _ = w.request_user_attention(Some(tauri::UserAttentionType::Informational));
        }
        tell(&self.0, "nearby-asks", Asking { id, question });
        let r = rx.recv_timeout(Duration::from_secs(115)).unwrap_or(false);
        asked.0.lock().remove(&id);
        let _ = self.0.emit("nearby-over", id);
        r
    }

    fn receiving(&self, from: &str) -> Box<dyn FnMut(u64, u64) -> bool> {
        let id = number();
        let stop = self.0.state::<Jobs>().0.lock().entry(id).or_default().clone();
        tell(&self.0, "nearby-arriving", (id, from.to_string()));
        let mut a = Arriving { app: self.0.clone(), id, stop, last: Instant::now(), _busy: Busy::new() };
        Box::new(move |done, total| {
            if a.last.elapsed() > Duration::from_millis(120) {
                a.last = Instant::now();
                let _ = a.app.emit("step", Step { job: a.id, done, total });
            }
            !a.stop.load(Ordering::Relaxed)
        })
    }

    fn received(&self, from: &str, result: Result<Vec<PathBuf>, OpError>) {
        let mut what = Arrived { from: from.into(), items: 0, folder: None, problem: None };
        match result {
            Ok(made) => {
                what.items = made.len();
                what.folder = made.first().and_then(|p| p.parent()).map(PathBuf::from);
                self.0.state::<History>().add(Kind::Made, made.into_iter().map(|p| (p.clone(), p)).collect());
                refresh_all(&self.0);
            }
            Err(OpError::Cancelled) => return,
            Err(e) => what.problem = Some(e.to_string()),
        }
        tell(&self.0, "nearby-arrived", what);
    }
}

type Near<'a> = State<'a, Arc<Nearby>>;

#[tauri::command]
async fn nearby(near: Near<'_>) -> Res<nearby::State> {
    Ok(near.state())
}

#[tauri::command]
async fn set_nearby(near: Near<'_>, on: bool, name: String, folder: PathBuf) -> Res<()> {
    let n = near.inner().clone();
    blocking(move || n.set(on, &name, &folder)).await?.map_err(|e| e.to_string())
}

/// Pairs with the PC at an address. False when it was called off.
#[tauri::command]
async fn pair(app: AppHandle, near: Near<'_>, address: String, id: u32) -> Res<bool> {
    let n = near.inner().clone();
    job(app, id, move |step| or_cancelled(n.pair(&address, &mut || step(0, 0))).map(|r| r == Some(true))).await?
}

#[tauri::command]
async fn forget_pc(near: Near<'_>, id: String) -> Res<()> {
    let n = near.inner().clone();
    blocking(move || n.forget(&id)).await?.map_err(|e| e.to_string())
}

#[tauri::command]
async fn send_near(app: AppHandle, near: Near<'_>, tabs: State<'_, Tabs>, tab: u32, ids: Vec<u32>, to: String, id: u32) -> Res<bool> {
    let n = near.inner().clone();
    let items = to_read(&*tabs.get(tab)?, &ids)?;
    job(app, id, move |step| {
        let _busy = Busy::new();
        let items = away::real(items, &mut |a, b| step(a, b)).map_err(|e| e.to_string())?;
        or_cancelled(n.send(&to, &items, &mut |a, b| step(a, b))).map(|r| r == Some(true))
    })
    .await?
}

#[tauri::command]
fn answer(asked: State<'_, Asked>, id: u32, yes: bool) {
    if let Some(tx) = asked.0.lock().remove(&id) {
        let _ = tx.send(yes);
    }
}

/// Lets go of what the tool window needed.
#[tauri::command]
fn drop_found(window: WebviewWindow, found: State<'_, Found>) {
    found.0.lock().remove(window.label());
}

#[tauri::command]
fn quit() {
    std::process::exit(0);
}

/// The library, or why it could not be opened. Everything else works without it.
struct Shelf(Res<Arc<Library>>);

/// How a search was understood; empty when it is plain words.
#[tauri::command]
fn explain(text: String) -> String {
    Ask::new(&text).map(|a| a.explain()).unwrap_or_default()
}

#[tauri::command]
async fn library(shelf: State<'_, Shelf>) -> Res<Info> {
    let l = shelf.0.clone()?;
    blocking(move || l.info()).await
}

#[tauri::command]
async fn set_library(shelf: State<'_, Shelf>, settings: Settings) -> Res<Info> {
    let l = shelf.0.clone()?;
    blocking(move || l.set(settings).map(|()| l.info())).await?
}

#[tauri::command]
async fn forget_versions(shelf: State<'_, Shelf>) -> Res<Info> {
    let l = shelf.0.clone()?;
    blocking(move || l.forget_versions().map(|()| l.info())).await?
}

/// Earlier versions of a file, or without one, the files that are gone from the open folder.
#[tauri::command]
async fn versions(shelf: State<'_, Shelf>, tabs: State<'_, Tabs>, tab: u32, id: Option<u32>) -> Res<Vec<Version>> {
    let (l, s) = (shelf.0.clone()?, tabs.get(tab)?);
    match id {
        Some(id) => {
            let path = chosen(&s, &[id])?.remove(0);
            blocking(move || l.versions(&path)).await
        }
        None => {
            let dir = open_dir(&s)?;
            blocking(move || l.deleted(&dir)).await
        }
    }
}

/// Puts an earlier version beside the file. Returns its folder and name.
#[tauri::command]
async fn bring_back(shelf: State<'_, Shelf>, tabs: State<'_, Tabs>, tab: u32, version: i64) -> Res<String> {
    let (l, s) = (shelf.0.clone()?, tabs.get(tab)?);
    blocking(move || {
        let _busy = Busy::new();
        let path = l.bring_back(version)?;
        s.refresh();
        Ok(path.file_name().unwrap_or_default().to_string_lossy().into_owned())
    })
    .await?
}

/// Copies or moves items to the folder open in another pane.
#[tauri::command]
async fn send_to(app: AppHandle, window: WebviewWindow, tabs: State<'_, Tabs>, tab: u32, ids: Vec<u32>, to: u32, kind: Transfer, job: u32) -> Res<Outcome> {
    let (s, other, ui) = (tabs.get(tab)?, tabs.get(to)?, Ui::Window(hwnd(&window)?));
    let (items, dest) = (if kind == Transfer::Move { chosen(&s, &ids)? } else { to_read(&s, &ids)? }, folder_of(&other)?);
    if away::is_place(&dest) {
        // between two places that aren't on this PC it goes by way of it
        let items = blocking(move || away::real(items, &mut |_, _| true)).await?.map_err(|e| e.to_string())?;
        let r = elsewhere(app, ui, Act::Add(items, dest), job).await?;
        return Ok(Outcome { kept: kind == Transfer::Move && r.done, ..r });
    }
    let handle = app.clone();
    self::job(app, job, move |step| {
        let _busy = Busy::new();
        let items = away::real(items, &mut |_, _| true).map_err(|e| e.to_string())?;
        let r = finish(&handle.state::<History>(), kind_of(kind), ops::transfer_fast(kind, &items, &dest, ui, &mut |a, b| step(a, b)));
        s.refresh();
        other.refresh();
        r
    })
    .await?
}

#[tauri::command]
async fn undo(app: AppHandle, window: WebviewWindow, again: bool) -> Res<String> {
    let ui = Ui::Window(hwnd(&window)?);
    blocking(move || {
        let _busy = Busy::new();
        let history = app.state::<History>();
        let r = if again { history.redo(ui) } else { history.undo(ui) };
        let all: Vec<Arc<Session>> = app.state::<Tabs>().0.lock().values().cloned().collect();
        all.iter().for_each(|s| s.refresh());
        match r {
            Err(OpError::Cancelled) => Ok("Cancelled.".into()),
            r => r.map_err(|e| e.to_string()),
        }
    })
    .await?
}

#[derive(Serialize)]
struct Text {
    text: String,
    more: bool,
}

/// The start of a file as text, or nothing when it is not text.
#[tauri::command]
async fn preview_text(tabs: State<'_, Tabs>, tab: u32, id: u32) -> Res<Option<Text>> {
    let mut path = listed(&*tabs.get(tab)?, &[id])?.remove(0);
    let read = blocking(move || {
        if away::within(&path) {
            path = away::look(&path, &mut |_, _| true).map_err(|e| e.to_string())?;
        }
        preview::text(&path, 256 << 10).map_err(|e| e.to_string())
    })
    .await??;
    Ok(read.map(|(text, more)| Text { text, more }))
}

/// Few pictures at a time: a folder of photos must not take the whole computer.
struct Gate(Mutex<usize>, parking_lot::Condvar);
static PICTURES: Gate = Gate(Mutex::new(4), parking_lot::Condvar::new());
impl Gate {
    fn pass<T>(&self, f: impl FnOnce() -> T) -> T {
        let mut free = self.0.lock();
        while *free == 0 {
            self.1.wait(&mut free);
        }
        *free -= 1;
        drop(free);
        let r = f();
        *self.0.lock() += 1;
        self.1.notify_one();
        r
    }
}

/// How the interface may show a file itself. Anything else, web pages above all, is never handed over to be run.
fn media_type(path: &std::path::Path) -> Option<&'static str> {
    Some(match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" | "jfif" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "svg" => "image/svg+xml",
        "mp4" | "m4v" | "mov" => "video/mp4",
        "webm" | "mkv" => "video/webm",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "ogg" | "opus" => "audio/ogg",
        "pdf" => "application/pdf",
        _ => return None,
    })
}

const PART: u64 = 4 << 20;
const WHOLE: u64 = 300 << 20;

/// `thumb/<tab>/<id>/<size>`, `icon/<tab>/<id>/<size>` or `file/<tab>/<id>`: only items on show in an open tab can be asked for.
fn serve(app: &AppHandle, request: &Request<Vec<u8>>) -> Option<Response<Vec<u8>>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut parts = request.uri().path().trim_start_matches('/').split('/');
    let what = parts.next()?;
    let mut number = || parts.next()?.parse::<u32>().ok();
    let (tab, id) = (number()?, number()?);
    let mut path = app.state::<Tabs>().get(tab).ok()?.paths(&[id])?.remove(0);
    if away::within(&path) {
        path = away::look(&path, &mut |_, _| true).ok()?;
    }
    // the address changes with the file's date, so an answer stays right
    let answer = Response::builder().header("Cache-Control", "private, max-age=3600").header("X-Content-Type-Options", "nosniff");
    if what != "file" {
        let size = number()?.clamp(16, 1600) as i32;
        let png = PICTURES.pass(|| preview::picture(&path, size, what == "icon")).ok()?;
        return answer.header("Content-Type", "image/png").body(png).ok();
    }
    let answer = answer.header("Content-Type", media_type(&path)?).header("Accept-Ranges", "bytes");
    let mut file = std::fs::File::open(paths::verbatim(&path)).ok()?;
    let len = file.metadata().ok()?.len();
    let range = request.headers().get("range").and_then(|r| r.to_str().ok()).and_then(|r| {
        let (a, b) = r.strip_prefix("bytes=")?.split_once('-')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()))
    });
    let mut out = Vec::new();
    match range {
        Some((a, _)) if a >= len => answer.status(StatusCode::RANGE_NOT_SATISFIABLE).header("Content-Range", format!("bytes */{len}")).body(out).ok(),
        Some((a, b)) => {
            let end = b.unwrap_or(u64::MAX).min(a + PART - 1).min(len - 1);
            file.seek(SeekFrom::Start(a)).ok()?;
            file.take((end + 1).saturating_sub(a)).read_to_end(&mut out).ok()?;
            answer.status(StatusCode::PARTIAL_CONTENT).header("Content-Range", format!("bytes {a}-{end}/{len}")).body(out).ok()
        }
        None if len > WHOLE => None,
        None => {
            file.read_to_end(&mut out).ok()?;
            answer.body(out).ok()
        }
    }
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == "--helper") {
        return vynk_core::brain::serve(&PathBuf::from(args.next().unwrap_or_default()));
    }
    let mut builder = tauri::Builder::default();
    // a second start only opens a tab in the first; when trying things out, each one is on its own
    if places::practice().is_none() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _| {
            tell(app, "open-folder", asked_for(args).unwrap_or_default());
            if let Some(w) = front(app) {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }));
    }
    builder
        .setup(|app| {
            let dir = match places::practice() {
                Some(p) => Ok(p.join("data")),
                None => app.path().app_local_data_dir().map(|d| d.join("library")).map_err(|e| e.to_string()),
            };
            if let Ok(d) = &dir {
                tags::start(d.join("tags.json"));
                remote::start(d.join("connections"));
            }
            app.manage(Rules::read(dir.as_ref().map(|d| d.join("rules.json")).unwrap_or_default()));
            let arrivals = places::places().into_iter().find(|p| p.kind == "downloads").map(|p| p.path).unwrap_or_default();
            app.manage(Nearby::start(dir.as_ref().map(|d| d.join("nearby.json")).unwrap_or_default(), arrivals, Arc::new(Door(app.handle().clone()))));
            let handle = app.handle().clone();
            let pause = Duration::from_secs(if places::practice().is_some() { 1 } else { 10 });
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(pause);
                    let steps = handle.state::<Rules>().look();
                    if !steps.is_empty()
                        && let Ok(o) = run_rules(&handle, steps, Ui::Silent, &|_, _| true)
                        && o.undoable > 0
                    {
                        tell(&handle, "rules-ran", o.undoable);
                    }
                }
            });
            let library = dir.and_then(|dir| {
                let model = dir.join("model");
                let roots = places::places().into_iter().map(|p| p.path).collect();
                Library::start(dir, roots, Box::new(move |background| Box::new(Helper::new(model.clone(), background))))
            });
            app.manage(Shelf(library));
            std::thread::spawn(packed::tidy);
            let (roots, left_out) = match places::practice() {
                Some(p) => (vec![p], Vec::new()),
                None => (places::drives().into_iter().filter(|d| d.kind == "disk").map(|d| d.path).collect(), std::env::var_os("SystemRoot").map(PathBuf::from).into_iter().collect()),
            };
            app.manage(Names(Index::start(roots, left_out)));
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_millis(1200));
                    for (copy, from) in away::saved() {
                        let place = if away::far(&from).is_some() { "place" } else { "archive" };
                        tell(&handle, "copy-saved", (copy, from.file_name().unwrap_or_default().to_string_lossy().into_owned(), place));
                    }
                }
            });
            // Now and then the event loop goes to sleep after its window has closed, or never hears that it did when that was
            // during the start, and the program stays behind unseen. So the windows themselves are watched.
            if let Some(w) = app.get_webview_window("main") {
                app.state::<Windows>().open.lock().push(("main".into(), hwnd(&w)?));
            }
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                loop {
                    let known = handle.state::<Windows>();
                    let gone: Vec<_> = known.open.lock().extract_if(.., |w| !shell::window_exists(w.1)).collect();
                    gone.iter().for_each(|w| forget(&handle, &w.0));
                    if known.open.lock().is_empty() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(400));
                }
                handle.exit(0);
                std::thread::sleep(Duration::from_secs(2));
                std::process::exit(0);
            });
            Ok(())
        })
        .manage(Tabs::default())
        .manage(Start(Mutex::new(asked_for(std::env::args_os().map(|a| a.to_string_lossy().into_owned())))))
        .manage(History::default())
        .manage(Jobs::default())
        .manage(Asked::default())
        .manage(Found::default())
        .manage(Shown::default())
        .manage(Windows::default())
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event
                && BUSY.load(Ordering::SeqCst) > 0
            {
                api.prevent_close();
                let _ = window.emit("still-busy", ());
            }
        })
        .register_asynchronous_uri_scheme_protocol("vynk", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                let none = || Response::builder().status(StatusCode::NOT_FOUND).body(Vec::new()).unwrap_or_default();
                responder.respond(serve(&app, &request).unwrap_or_else(none));
            });
        })
        .invoke_handler(tauri::generate_handler![
            open_folder, search, stop, resolve, close_tab, refresh, set_view, nearby, set_nearby, pair, forget_pc, send_near, answer, pick_folder, rules, set_rules, plan_rules, apply_rules, rows, groups, restore, erase, range, resync, locate, find_prefix, home, open_file, new_folder, rename, recycle, copy, paste,
            drop_files, windows_menu, drag_out, send_to, undo, preview_text, explain, library, set_library,
            forget_versions, versions, bring_back, cancel, zip, convert, takes_over, started_with, duplicate, set_tag, compare, read_details, folder_size, view_map, fetch, unlock, read_space, view_space, view_types, recent, open_recent, quick, plan_names, rename_all, find_twins, recycle_twins, drop_found, quit,
            phones, eject, can_connect, get_helper, probe, connect, disconnect, save_back, new_window, handed
        ])
        .run(tauri::generate_context!())
        .expect("VynK Files could not start");
}
