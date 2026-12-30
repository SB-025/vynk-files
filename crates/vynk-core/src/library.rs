//! What VynK Files knows about the user's own folders: the words in documents, their meaning, and earlier versions of files.
//! Both parts are off until the user turns them on, and everything stays in one folder on this PC.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use notify::{RecursiveMode, Watcher};
use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
use windows::core::PCWSTR;

use crate::ask::Ask;
use crate::brain::Brain;
use crate::entry::Entry;
use crate::extract;
use crate::listing::list_dir;
use crate::paths::{verbatim, wide};

type Sql<T> = rusqlite::Result<T>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Search in the text and the meaning of files.
    pub smart: bool,
    /// Keep earlier versions.
    pub history: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Info {
    pub settings: Settings,
    /// "looking", "reading", "learning" or "" when there is nothing to do.
    pub doing: &'static str,
    pub left: usize,
    pub files: u64,
    pub versions: u64,
    /// Bytes that the earlier versions take up.
    pub stored: u64,
    pub problem: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Version {
    pub id: i64,
    pub name: String,
    pub size: u64,
    /// When the file had this content, in milliseconds since 1970.
    pub modified: i64,
    /// This is what the file holds now.
    pub current: bool,
}

/// Limits of the file history.
const MAX_FILE: u64 = 50 << 20;
const MAX_VERSIONS: usize = 50;
const MAX_STORE: u64 = 5 << 30;
const MIN_FREE: u64 = 5 << 30;

/// Folders full of files that programs made.
const SKIP: &[&str] = &["node_modules", "target", "dist", "build", "venv", "__pycache__", "site-packages", "vendor"];
pub(crate) const REPARSE: u32 = 0x400;
/// Only in the cloud: reading such a file would download it.
pub(crate) const ONLINE_ONLY: u32 = 0x1000 | 0x40_0000 | 0x4_0000;

const KEPT: &[&str] = &[
    "txt", "md", "csv", "rtf", "tex", "doc", "docx", "docm", "odt", "xls", "xlsx", "xlsm", "ods", "ppt", "pptx", "odp", "pdf", "psd", "ai", "svg", "fig", "blend", "dwg", "skp", "xd", "afphoto", "afdesign", "html", "css", "js",
    "ts", "tsx", "jsx", "json", "xml", "yaml", "yml", "toml", "ini", "py", "java", "c", "h", "cpp", "cs", "go", "rs", "php", "rb", "sql", "ipynb", "sh", "bat", "ps1", "tldr", "drawio", "one", "pages", "numbers", "key",
];

fn ext(p: &Path) -> String {
    p.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase()
}

fn key(p: &Path) -> String {
    p.to_string_lossy().trim_end_matches('\\').to_lowercase()
}

pub(crate) fn skipped(name: &str) -> bool {
    name.starts_with('.') || name.starts_with('$') || name.starts_with("~$") || SKIP.iter().any(|s| s.eq_ignore_ascii_case(name))
}

enum Msg {
    Settings,
    Changed(Vec<PathBuf>),
    /// Some changes were missed.
    Rescan,
}

pub type MakeBrain = Box<dyn Fn(bool) -> Box<dyn Brain> + Send + Sync>;

pub struct Library {
    dir: PathBuf,
    roots: Vec<PathBuf>,
    /// The worker's connection.
    db: Mutex<Connection>,
    /// The searches' own, so they never wait for the worker.
    reader: Mutex<Connection>,
    settings: Mutex<Settings>,
    state: Mutex<(&'static str, usize, Option<String>)>,
    brain: MakeBrain,
    /// The searches' own helper.
    asker: Mutex<Option<Box<dyn Brain>>>,
    tx: Sender<Msg>,
}

/// A file as the worker first sees it.
#[derive(Clone)]
struct Seen {
    path: PathBuf,
    size: u64,
    modified: i64,
}

impl Library {
    /// `roots`: the folders looked after. `brain` makes a helper, for background work or not.
    pub fn start(dir: PathBuf, roots: Vec<PathBuf>, brain: MakeBrain) -> Result<Arc<Self>, String> {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file = dir.join("library.db");
        let open = || -> Sql<(Connection, Connection)> {
            let db = Connection::open(&file)?;
            db.busy_timeout(Duration::from_secs(5))?;
            db.execute_batch(
                "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA secure_delete=ON;
                 CREATE TABLE IF NOT EXISTS files(id INTEGER PRIMARY KEY, key TEXT UNIQUE, path TEXT, size INT, modified INT, learned INT DEFAULT 0);
                 CREATE VIRTUAL TABLE IF NOT EXISTS words USING fts5(name, body, tokenize='porter unicode61 remove_diacritics 2');
                 CREATE TABLE IF NOT EXISTS parts(file INT, numbers BLOB);
                 CREATE INDEX IF NOT EXISTS parts_file ON parts(file);
                 CREATE TABLE IF NOT EXISTS versions(id INTEGER PRIMARY KEY, key TEXT, path TEXT, hash TEXT, size INT, stored INT, modified INT);
                 CREATE INDEX IF NOT EXISTS versions_key ON versions(key, id);
                 CREATE INDEX IF NOT EXISTS versions_hash ON versions(hash);",
            )?;
            let reader = Connection::open(&file)?;
            reader.busy_timeout(Duration::from_secs(5))?;
            Ok((db, reader))
        };
        let (db, reader) = open().map_err(|e| e.to_string())?;
        let settings = std::fs::read(dir.join("settings.json")).ok().and_then(|s| serde_json::from_slice(&s).ok()).unwrap_or_default();
        let (tx, rx) = channel();
        let lib = Arc::new(Self { dir, roots, db: db.into(), reader: reader.into(), settings: Mutex::new(settings), state: Mutex::default(), brain, asker: Mutex::default(), tx });
        let worker = Arc::downgrade(&lib);
        let events = lib.tx.clone();
        std::thread::spawn(move || {
            let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
            if let Some(lib) = worker.upgrade() {
                lib.work(rx, events);
            }
        });
        Ok(lib)
    }

    pub fn settings(&self) -> Settings {
        *self.settings.lock()
    }

    pub fn set(&self, new: Settings) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(&new).map_err(|e| e.to_string())?;
        std::fs::write(self.dir.join("settings.json"), json).map_err(|e| e.to_string())?;
        *self.settings.lock() = new;
        if !new.smart {
            // what was read from the user's documents does not stay behind
            *self.asker.lock() = None;
            self.db.lock().execute_batch("DELETE FROM files; DELETE FROM words; DELETE FROM parts; VACUUM; PRAGMA wal_checkpoint(TRUNCATE);").map_err(|e| e.to_string())?;
        }
        let _ = self.tx.send(Msg::Settings);
        Ok(())
    }

    /// Deletes all earlier versions. The files themselves stay as they are.
    pub fn forget_versions(&self) -> Result<(), String> {
        let db = self.db.lock();
        db.execute("DELETE FROM versions", []).map_err(|e| e.to_string())?;
        match std::fs::remove_dir_all(self.dir.join("versions")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }

    pub fn info(&self) -> Info {
        let (doing, left, problem) = self.state.lock().clone();
        let db = self.reader.lock();
        let one = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0) as u64;
        Info {
            settings: self.settings(),
            doing,
            left,
            files: one("SELECT count(*) FROM files"),
            versions: one("SELECT count(*) FROM versions"),
            stored: one("SELECT ifnull(sum(stored), 0) FROM (SELECT stored FROM versions GROUP BY hash)"),
            problem,
        }
    }

    // ------------------------------------------------------------ the worker

    fn work(&self, rx: Receiver<Msg>, tx: Sender<Msg>) {
        let mut watcher = None;
        let mut brain: Option<Box<dyn Brain>> = None;
        let mut queue: VecDeque<PathBuf> = VecDeque::new();
        // changed files wait until they have been left alone for a moment
        let mut due: HashMap<PathBuf, (Instant, u8)> = HashMap::new();
        let mut scan = true;
        let mut no_learning_until = Instant::now();
        loop {
            let on = self.settings();
            if !on.smart && !on.history {
                (watcher, brain, scan) = (None, None, true);
                queue.clear();
                due.clear();
                *self.state.lock() = Default::default();
                if rx.recv().is_err() {
                    return;
                }
                continue;
            }
            if watcher.is_none() {
                watcher = self.watch(tx.clone());
            }
            if scan {
                scan = false;
                *self.state.lock() = ("looking", 0, None);
                queue = self.scan(on);
            }
            let busy = !queue.is_empty();
            let wait = due.values().map(|(t, _)| t.saturating_duration_since(Instant::now())).min().unwrap_or(Duration::from_secs(60));
            let msg = if busy { rx.try_recv().map_err(|_| RecvTimeoutError::Timeout) } else { Err(RecvTimeoutError::Timeout) };
            let mut handle = |msg: Msg, due: &mut HashMap<PathBuf, (Instant, u8)>| match msg {
                Msg::Settings | Msg::Rescan => scan = true,
                Msg::Changed(paths) => due.extend(paths.into_iter().map(|p| (p, (Instant::now() + Duration::from_secs(2), 0)))),
            };
            if let Ok(m) = msg {
                handle(m, &mut due);
                continue;
            }
            let ready: Vec<PathBuf> = due.iter().filter(|(_, (t, _))| *t <= Instant::now()).map(|(p, _)| p.clone()).collect();
            for p in ready {
                let tries = due.remove(&p).map_or(0, |(_, n)| n);
                if !self.process(&p, on, &mut brain) && tries < 10 {
                    // in use by another program: again a little later
                    due.insert(p, (Instant::now() + Duration::from_secs(20), tries + 1));
                }
            }
            if let Some(p) = queue.pop_front() {
                *self.state.lock() = ("reading", queue.len() + 1, None);
                if !self.process(&p, on, &mut brain) {
                    due.insert(p, (Instant::now() + Duration::from_secs(20), 0));
                }
                continue;
            }
            if on.smart && Instant::now() >= no_learning_until {
                match self.learn(&mut brain) {
                    Ok(0) => {}
                    Ok(left) => {
                        *self.state.lock() = ("learning", left, None);
                        while let Ok(m) = rx.try_recv() {
                            handle(m, &mut due);
                        }
                        continue;
                    }
                    Err(e) => {
                        // most likely offline: words can be searched, meaning comes later
                        no_learning_until = Instant::now() + Duration::from_secs(300);
                        let _ = std::fs::write(self.dir.join("last-problem.txt"), &e);
                        *self.state.lock() = ("", 0, Some("Search by meaning isn't ready: its language model couldn't be downloaded or started. Trying again in a few minutes. Search by words works.".into()));
                    }
                }
            }
            {
                let mut s = self.state.lock();
                (s.0, s.1) = ("", 0);
            }
            match rx.recv_timeout(wait.max(Duration::from_millis(50))) {
                Ok(m) => handle(m, &mut due),
                Err(RecvTimeoutError::Timeout) if due.is_empty() => {
                    brain = None; // gives its memory back
                    *self.asker.lock() = None;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn watch(&self, tx: Sender<Msg>) -> Option<notify::RecommendedWatcher> {
        let roots = self.roots.clone();
        // only names below the folders looked after count: what those are in is not our choice
        let inside = move |p: &PathBuf| roots.iter().find_map(|r| p.strip_prefix(r).ok()).unwrap_or(p).to_path_buf();
        let mut w = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
            let msg = match e {
                Ok(e) if !e.need_rescan() => {
                    let paths: Vec<PathBuf> = e.paths.into_iter().filter(|p| !inside(p).iter().any(|c| skipped(&c.to_string_lossy()))).collect();
                    if paths.is_empty() {
                        return;
                    }
                    Msg::Changed(paths)
                }
                _ => Msg::Rescan,
            };
            let _ = tx.send(msg);
        })
        .ok()?;
        for r in &self.roots {
            let _ = w.watch(r, RecursiveMode::Recursive);
        }
        Some(w)
    }

    fn wanted(on: Settings, p: &Path) -> (bool, bool) {
        let e = ext(p);
        (on.smart && extract::readable(&e), on.history && KEPT.contains(&e.as_str()))
    }

    /// Looks through all folders for what is new or changed since last time, and forgets what is gone.
    fn scan(&self, on: Settings) -> VecDeque<PathBuf> {
        let (known, kept) = {
            let db = self.db.lock();
            let load = |sql: &str| -> Sql<HashMap<String, (u64, i64)>> {
                db.prepare(sql)?.query_map([], |r| Ok((r.get(0)?, (r.get::<_, i64>(1)? as u64, r.get(2)?))))?.collect()
            };
            (load("SELECT key, size, modified FROM files").unwrap_or_default(), load("SELECT key, size, modified FROM versions GROUP BY key HAVING id = max(id)").unwrap_or_default())
        };
        let (mut found, mut unread, mut seen) = (Vec::new(), Vec::new(), HashSet::new());
        let mut folders = self.roots.clone();
        while let Some(dir) = folders.pop() {
            if self.settings() != on {
                return VecDeque::new(); // the change is on its way as a message, with a new scan
            }
            let r = list_dir(&dir, 1024, &|| false, &mut |batch| {
                for e in batch.into_iter().filter(|e| !e.hidden() && !skipped(&e.name)) {
                    let path = e.path(&dir);
                    if e.is_dir() {
                        if e.attrs & REPARSE == 0 {
                            folders.push(path);
                        }
                        continue;
                    }
                    let (smart, history) = Self::wanted(on, &path);
                    if !smart && !history {
                        continue;
                    }
                    let k = key(&path);
                    let is = Some(&(e.size, e.modified));
                    if e.attrs & ONLINE_ONLY == 0 && ((smart && known.get(&k) != is) || (history && e.size <= MAX_FILE && kept.get(&k) != is)) {
                        found.push(Seen { path, size: e.size, modified: e.modified });
                    }
                    seen.insert(k);
                }
            });
            if r.is_err() {
                unread.push(key(&dir) + "\\");
            }
        }
        if on.smart {
            let db = self.db.lock();
            for k in known.keys().filter(|k| !seen.contains(*k) && !unread.iter().any(|u| k.starts_with(u))) {
                let _ = forget(&db, k);
            }
        }
        // this week's files first, then documents before pictures; the latest first
        let week = chrono::Local::now().timestamp_millis() - 7 * 86_400_000;
        found.sort_by_key(|f| (f.modified < week, extract::is_picture(&ext(&f.path)), f.size > 20 << 20, std::cmp::Reverse(f.modified)));
        found.into_iter().map(|f| f.path).collect()
    }

    /// Brings one file up to date. False when it can't be read at the moment.
    fn process(&self, path: &Path, on: Settings, brain: &mut Option<Box<dyn Brain>>) -> bool {
        let Ok(meta) = std::fs::symlink_metadata(verbatim(path)) else {
            if on.smart {
                let db = self.db.lock();
                let k = key(path);
                let _ = forget(&db, &k);
                // it may have been a folder
                let inside: Vec<String> = db
                    .prepare("SELECT key FROM files WHERE substr(key, 1, length(?1)) = ?1")
                    .and_then(|mut q| q.query_map([k + "\\"], |r| r.get(0))?.collect())
                    .unwrap_or_default();
                inside.iter().for_each(|k| drop(forget(&db, k)));
            }
            return true;
        };
        use std::os::windows::fs::MetadataExt;
        if meta.is_dir() {
            // one that was moved here brings files that nothing was said about
            if meta.file_attributes() & REPARSE == 0 {
                let mut inside = Vec::new();
                let _ = list_dir(path, 1024, &|| false, &mut |b| inside.extend(b.into_iter().filter(|e| !e.hidden() && !skipped(&e.name)).map(|e| e.path(path))));
                let old = |p: &PathBuf| p.is_file() && self.up_to_date(p, on);
                let _ = self.tx.send(Msg::Changed(inside.into_iter().filter(|p| !old(p) && (p.is_dir() && !self.knows_inside(p) || p.is_file())).collect()));
            }
            return true;
        }
        if meta.file_attributes() & (ONLINE_ONLY | crate::entry::HIDDEN) != 0 {
            return true;
        }
        let (smart, history) = Self::wanted(on, path);
        let modified = millis(&meta);
        let mut ok = true;
        if history && meta.len() <= MAX_FILE {
            match self.keep(path, meta.len(), modified) {
                Ok(()) => {}
                Err(Keep::Busy) => ok = false,
                Err(Keep::Full) => self.state.lock().2 = Some("File history is paused: this drive has less than 5 GB free.".into()),
            }
        }
        if smart && !self.same(path, meta.len(), modified) {
            let body = brain.get_or_insert_with(|| (self.brain)(true)).read(path).unwrap_or_default();
            // turned off while the file was read
            if self.settings().smart {
                let _ = self.store(path, meta.len(), modified, &body);
            }
        }
        ok
    }

    fn up_to_date(&self, p: &Path, on: Settings) -> bool {
        let Ok(meta) = std::fs::metadata(verbatim(p)) else { return true };
        let (smart, history) = Self::wanted(on, p);
        (!smart || self.same(p, meta.len(), millis(&meta))) && (!history || self.latest(&key(p)).is_some_and(|(_, _, size, modified)| (size, modified) == (meta.len(), millis(&meta))))
    }

    fn knows_inside(&self, dir: &Path) -> bool {
        let k = key(dir) + "\\";
        let db = self.db.lock();
        let any = |table: &str| db.query_row(&format!("SELECT 1 FROM {table} WHERE key >= ?1 AND key < ?1 || char(1114111) LIMIT 1"), [&k], |_| Ok(())).is_ok();
        any("files") || any("versions")
    }

    fn same(&self, path: &Path, size: u64, modified: i64) -> bool {
        self.db.lock().query_row("SELECT 1 FROM files WHERE key = ?1 AND size = ?2 AND modified = ?3", params![key(path), size as i64, modified], |_| Ok(())).is_ok()
    }

    fn store(&self, path: &Path, size: u64, modified: i64, body: &str) -> Sql<()> {
        let mut db = self.db.lock();
        let t = db.transaction()?;
        let k = key(path);
        forget(&t, &k)?;
        t.execute("INSERT INTO files(key, path, size, modified) VALUES(?1, ?2, ?3, ?4)", params![k, path.to_string_lossy(), size as i64, modified])?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        t.execute("INSERT INTO words(rowid, name, body) VALUES(?1, ?2, ?3)", params![t.last_insert_rowid(), name, body])?;
        t.commit()
    }

    /// Works out the meaning of the next few files. Returns how many are left, itself included.
    fn learn(&self, brain: &mut Option<Box<dyn Brain>>) -> Result<usize, String> {
        let next = {
            let db = self.db.lock();
            let left: i64 = db.query_row("SELECT count(*) FROM files WHERE learned = 0", [], |r| r.get(0)).map_err(|e| e.to_string())?;
            let row = db
                .prepare_cached("SELECT f.id, f.path, substr(w.body, 1, 9000) FROM files f JOIN words w ON w.rowid = f.id WHERE f.learned = 0 LIMIT 8")
                .and_then(|mut q| q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?.collect::<Sql<Vec<_>>>())
                .map_err(|e| e.to_string())?;
            (left as usize, row)
        };
        let (left, files) = next;
        if files.is_empty() {
            return Ok(0);
        }
        let mut texts = Vec::new();
        let mut of = Vec::new();
        for (id, path, body) in &files {
            for t in pieces(Path::new(path), body) {
                texts.push(t);
                of.push(*id);
            }
        }
        let numbers = if texts.is_empty() { Vec::new() } else { brain.get_or_insert_with(|| (self.brain)(true)).embed(&texts)? };
        let mut db = self.db.lock();
        let mut save = || -> Sql<()> {
            let t = db.transaction()?;
            for (id, n) in of.iter().zip(&numbers) {
                let bytes: Vec<u8> = n.iter().flat_map(|f| f.to_le_bytes()).collect();
                // not for a file that changed or was forgotten meanwhile
                t.execute("INSERT INTO parts(file, numbers) SELECT id, ?2 FROM files WHERE id = ?1", params![id, bytes])?;
            }
            for (id, ..) in &files {
                t.execute("UPDATE files SET learned = 1 WHERE id = ?1", [id])?;
            }
            t.commit()
        };
        save().map_err(|e| e.to_string())?;
        Ok(left)
    }

    // ------------------------------------------------------------ searching

    /// Files whose text holds all the words, best first.
    pub fn by_words(&self, ask: &Ask, base: Option<&Path>) -> Vec<Entry> {
        if !self.settings().smart || ask.words.is_empty() {
            return Vec::new();
        }
        // each word in quotes, so nothing in it is taken for a command
        let terms: Vec<String> = ask.words.iter().map(|w| format!("\"{}\"*", w.replace('"', ""))).collect();
        let sql = "SELECT f.path, snippet(words, 1, '', '', '…', 14), words.rowid IN (SELECT rowid FROM words WHERE words MATCH ?2) FROM words JOIN files f ON f.id = words.rowid WHERE words MATCH ?1 ORDER BY bm25(words, 4.0, 1.0) LIMIT 1000";
        let rows: Vec<(String, String, bool)> = {
            let db = self.reader.lock();
            db.prepare_cached(sql)
                .and_then(|mut q| q.query_map(params![terms.join(" "), month_query(ask)], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect())
                .unwrap_or_default()
        };
        let mut out = Vec::new();
        for (path, note, about_month) in rows {
            if let Some(mut e) = entry(Path::new(&path), base).filter(|e| ask.fits(e) && (about_month || ask.in_dates(e.modified))) {
                e.rank = ask.rank(&e).unwrap_or(10 + out.len().min(99) as u8);
                e.note = Some(note.trim().to_string()).filter(|n| !n.is_empty());
                out.push(e);
            }
        }
        out
    }

    /// Files about the same thing in other words.
    pub fn by_meaning(&self, ask: &Ask, base: Option<&Path>) -> Vec<Entry> {
        if !self.settings().smart || ask.words.is_empty() {
            return Vec::new();
        }
        let wanted = {
            let mut asker = self.asker.lock();
            // nothing learned yet: don't start the model, which may still be downloading
            if self.reader.lock().query_row("SELECT 1 FROM parts LIMIT 1", [], |_| Ok(())).is_err() {
                return Vec::new();
            }
            match asker.get_or_insert_with(|| (self.brain)(false)).embed(&[ask.words.join(" ")]) {
                Ok(mut n) if !n.is_empty() => n.remove(0),
                _ => return Vec::new(),
            }
        };
        let mut best: HashMap<i64, f32> = HashMap::new();
        let db = self.reader.lock();
        let mut look = || -> Sql<()> {
            let mut q = db.prepare_cached("SELECT file, numbers FROM parts")?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let score: f32 = r.get_ref(1)?.as_blob()?.chunks_exact(4).zip(&wanted).map(|(b, w)| f32::from_le_bytes([b[0], b[1], b[2], b[3]]) * w).sum();
                let s = best.entry(r.get(0)?).or_insert(score);
                *s = s.max(score);
            }
            Ok(())
        };
        let _ = look();
        let mut top: Vec<(i64, f32)> = best.into_iter().filter(|(_, s)| *s >= CLOSE).collect();
        top.sort_by(|a, b| b.1.total_cmp(&a.1));
        let least = top.first().map_or(0.0, |t| t.1 * OF_BEST);
        top.retain(|t| t.1 >= least);
        let mut out = Vec::new();
        for (id, _) in top.into_iter().take(60) {
            let row = db.query_row("SELECT f.path, substr(w.body, 1, 120), f.id IN (SELECT rowid FROM words WHERE words MATCH ?2) FROM files f JOIN words w ON w.rowid = f.id WHERE f.id = ?1", params![id, month_query(ask)], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?))
            });
            let Ok((path, start, about_month)) = row else { continue };
            if let Some(mut e) = entry(Path::new(&path), base).filter(|e| ask.fits(e) && (about_month || ask.in_dates(e.modified))) {
                e.rank = 120 + out.len() as u8;
                e.note = Some(format!("Similar: {}", start.trim()));
                out.push(e);
            }
            if out.len() == 25 {
                break;
            }
        }
        out
    }

    // ------------------------------------------------------------ earlier versions

    /// The newest version: id, hash, size, date.
    fn latest(&self, k: &str) -> Option<(i64, String, u64, i64)> {
        let sql = "SELECT id, hash, size, modified FROM versions WHERE key = ?1 ORDER BY id DESC LIMIT 1";
        self.db.lock().query_row(sql, [k], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as u64, r.get(3)?))).optional().ok()?
    }

    fn blob(&self, hash: &str) -> PathBuf {
        self.dir.join("versions").join(&hash[..2]).join(hash)
    }

    fn keep(&self, path: &Path, size: u64, modified: i64) -> Result<(), Keep> {
        let k = key(path);
        let last = self.latest(&k);
        if last.as_ref().is_some_and(|l| (l.2, l.3) == (size, modified)) {
            return Ok(());
        }
        let data = std::fs::read(verbatim(path)).map_err(|_| Keep::Busy)?;
        // written to while it was read: a mix of old and new
        let after = std::fs::metadata(verbatim(path)).map_err(|_| Keep::Busy)?;
        if (after.len(), millis(&after)) != (size, modified) || data.len() as u64 != size {
            return Err(Keep::Busy);
        }
        let hash = blake3::hash(&data).to_hex().to_string();
        if let Some((id, h, ..)) = &last
            && *h == hash
        {
            let _ = self.db.lock().execute("UPDATE versions SET modified = ?2 WHERE id = ?1", params![id, modified]);
            return Ok(());
        }
        // half-saved: many programs empty a file before they write it
        if data.is_empty() {
            return Ok(());
        }
        let blob = self.blob(&hash);
        if !blob.exists() {
            if free(&self.dir) < MIN_FREE {
                return Err(Keep::Full);
            }
            let write = || -> std::io::Result<()> {
                std::fs::create_dir_all(blob.parent().unwrap_or(&self.dir))?;
                let tmp = blob.with_extension("new");
                let mut f = std::fs::File::create(&tmp)?;
                f.write_all(&zstd::encode_all(&data[..], 3)?)?;
                f.sync_all()?;
                drop(f);
                std::fs::rename(&tmp, &blob)
            };
            write().map_err(|_| Keep::Busy)?;
        }
        let stored = std::fs::metadata(&blob).map_or(0, |m| m.len());
        {
            let db = self.db.lock();
            if last.is_none() {
                // a file that is gone had just this content last: it was renamed or moved, and its history comes along.
                // Older content does not count: a copy of an old version must not take the history over
                let gone: Option<(String, String)> = db
                    .prepare("SELECT key, path FROM versions v WHERE hash = ?1 AND NOT EXISTS(SELECT 1 FROM versions n WHERE n.key = v.key AND n.id > v.id)")
                    .and_then(|mut q| q.query_map([&hash], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Sql<Vec<_>>>())
                    .unwrap_or_default()
                    .into_iter()
                    .find(|(_, p): &(String, String)| std::fs::symlink_metadata(verbatim(Path::new(p))).is_err());
                if let Some((old, _)) = gone {
                    let _ = db.execute("UPDATE versions SET key = ?2, path = ?3 WHERE key = ?1", params![old, k, path.to_string_lossy()]);
                    return Ok(());
                }
            }
            let sql = "INSERT INTO versions(key, path, hash, size, stored, modified) VALUES(?1, ?2, ?3, ?4, ?5, ?6)";
            db.execute(sql, params![k, path.to_string_lossy(), hash, size as i64, stored as i64, modified]).map_err(|_| Keep::Busy)?;
        }
        self.thin(&k, MAX_VERSIONS, MAX_STORE);
        Ok(())
    }

    /// Makes room. Of one file's versions, the one closest in time to the one before it goes first; its first and latest stay.
    fn thin(&self, k: &str, most: usize, store: u64) {
        let db = self.db.lock();
        let all: Vec<(i64, i64, String)> = db
            .prepare_cached("SELECT id, modified, hash FROM versions WHERE key = ?1 ORDER BY id")
            .and_then(|mut q| q.query_map([k], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect())
            .unwrap_or_default();
        if all.len() > most
            && let Some(w) = all[..all.len() - 1].windows(2).min_by_key(|w| w[1].1 - w[0].1)
        {
            self.drop_version(&db, w[1].0, &w[1].2);
        }
        let total = |db: &Connection| db.query_row("SELECT ifnull(sum(stored), 0) FROM (SELECT stored FROM versions GROUP BY hash)", [], |r| r.get::<_, i64>(0)).unwrap_or(0) as u64;
        while total(&db) > store {
            // the oldest one that is not a file's latest
            let old = db.query_row("SELECT id, hash FROM versions v WHERE EXISTS(SELECT 1 FROM versions n WHERE n.key = v.key AND n.id > v.id) ORDER BY modified LIMIT 1", [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)));
            let Ok((id, hash)) = old else { break };
            self.drop_version(&db, id, &hash);
        }
    }

    fn drop_version(&self, db: &Connection, id: i64, hash: &str) {
        let _ = db.execute("DELETE FROM versions WHERE id = ?1", [id]);
        if db.query_row("SELECT 1 FROM versions WHERE hash = ?1", [hash], |_| Ok(())).is_err() {
            let _ = std::fs::remove_file(self.blob(hash));
        }
    }

    /// The versions of a file, the latest first.
    pub fn versions(&self, path: &Path) -> Vec<Version> {
        let now = std::fs::metadata(verbatim(path)).ok().map(|m| (m.len() as i64, millis(&m)));
        self.list("SELECT id, path, size, modified FROM versions WHERE key = ?1 ORDER BY id DESC", &key(path), |size, modified| now == Some((size, modified)))
    }

    /// The last version of each file that was in this folder and is gone.
    pub fn deleted(&self, dir: &Path) -> Vec<Version> {
        let prefix = key(dir) + "\\";
        let sql = "SELECT id, path, size, modified FROM versions WHERE substr(key, 1, length(?1)) = ?1 AND instr(substr(key, length(?1) + 1), '\\') = 0 GROUP BY key HAVING id = max(id) ORDER BY modified DESC";
        self.list(sql, &prefix, |_, _| false).into_iter().filter(|v| std::fs::symlink_metadata(verbatim(&dir.join(&v.name))).is_err()).collect()
    }

    fn list(&self, sql: &str, arg: &str, current: impl Fn(i64, i64) -> bool) -> Vec<Version> {
        let db = self.reader.lock();
        db.prepare(sql)
            .and_then(|mut q| {
                q.query_map([arg], |r| {
                    let (path, size, modified): (String, i64, i64) = (r.get(1)?, r.get(2)?, r.get(3)?);
                    let name = Path::new(&path).file_name().unwrap_or_default().to_string_lossy().into_owned();
                    Ok(Version { id: r.get(0)?, name, size: size as u64, modified, current: current(size, modified) })
                })?
                .collect()
            })
            .unwrap_or_default()
    }

    /// Puts a version beside the file, under a name of its own; the file as it is now is never touched. Returns the new path.
    /// A file that is gone gets its old name back.
    pub fn bring_back(&self, id: i64) -> Result<PathBuf, String> {
        let (path, hash, modified): (String, String, i64) = self
            .reader
            .lock()
            .query_row("SELECT path, hash, modified FROM versions WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|_| "This version isn't there any more.")?;
        let path = PathBuf::from(path);
        let data = std::fs::File::open(self.blob(&hash)).and_then(zstd::decode_all).map_err(|e| format!("This version can't be read: {e}"))?;
        if blake3::hash(&data).to_hex().as_str() != hash {
            return Err("This version is damaged.".into());
        }
        if !path.parent().is_some_and(Path::is_dir) {
            return Err("The folder this file was in doesn't exist any more.".into());
        }
        use chrono::TimeZone;
        let date = chrono::Local.timestamp_millis_opt(modified).earliest().map(|d| d.format("%Y-%m-%d %H.%M").to_string()).unwrap_or_default();
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let dot = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let names = std::iter::once(path.clone())
            .chain((1..100).map(|n| path.with_file_name(if n == 1 { format!("{stem} (version {date}){dot}") } else { format!("{stem} (version {date}) {n}{dot}") })));
        for to in names {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(verbatim(&to)) {
                Ok(mut f) => {
                    return match f.write_all(&data).and_then(|()| f.sync_all()) {
                        Ok(()) => Ok(to),
                        Err(e) => {
                            drop(f);
                            let _ = std::fs::remove_file(verbatim(&to)); // our own half-written one
                            Err(e.to_string())
                        }
                    };
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        Err("There are too many copies of this version already.".into())
    }
}

enum Keep {
    Busy,
    Full,
}

/// How alike two meanings must be to be shown. Measured with 26 searches over 12 documents: this found all 16 that belong
/// and 3 of 296 that do not; 0.33 missed 5.
const CLOSE: f32 = 0.28;
/// And how much of the best match's likeness.
const OF_BEST: f32 = 0.72;

fn forget(db: &Connection, k: &str) -> Sql<()> {
    if let Some(id) = db.query_row("SELECT id FROM files WHERE key = ?1", [k], |r| r.get::<_, i64>(0)).optional()? {
        for sql in ["DELETE FROM words WHERE rowid = ?1", "DELETE FROM parts WHERE file = ?1", "DELETE FROM files WHERE id = ?1"] {
            db.execute(sql, [id])?;
        }
    }
    Ok(())
}

/// Finds documents that name the month, in full or as "Dec".
fn month_query(ask: &Ask) -> String {
    ask.month.map_or("nomonthasked".into(), |m| format!("\"{m}\" OR \"{}\"", &m[..3]))
}

/// The passages of a file whose meaning is worked out, each with the file's name for context.
fn pieces(path: &Path, body: &str) -> Vec<String> {
    let name = path.file_stem().unwrap_or_default().to_string_lossy().replace(['_', '-'], " ");
    let words: Vec<&str> = body.split_whitespace().collect();
    if words.len() < 4 {
        // a photo without text tells nothing by a name like IMG_2041
        return if extract::is_picture(&ext(path)) { Vec::new() } else { vec![name] };
    }
    words.chunks(130).take(8).map(|c| format!("{name}. {}", c.join(" "))).collect()
}

pub(crate) fn millis(m: &std::fs::Metadata) -> i64 {
    use std::os::windows::fs::MetadataExt;
    (m.last_write_time() / 10_000) as i64 - 11_644_473_600_000
}

fn entry(path: &Path, base: Option<&Path>) -> Option<Entry> {
    use std::os::windows::fs::MetadataExt;
    if base.is_some_and(|b| !key(path).starts_with(&(key(b) + "\\"))) {
        return None;
    }
    let m = std::fs::symlink_metadata(verbatim(path)).ok()?;
    let name = path.file_name()?.to_str()?.to_string();
    Some(Entry { id: 0, name, raw: None, size: m.len(), modified: millis(&m), attrs: m.file_attributes(), folder: Some(Arc::new(path.parent()?.into())), rank: 0, note: None })
}

pub(crate) fn free(dir: &Path) -> u64 {
    let mut n = 0;
    let w = wide(dir);
    let _ = unsafe { GetDiskFreeSpaceExW(PCWSTR(w.as_ptr()), Some(&mut n), None, None) };
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Reads files itself, and knows three meanings.
    struct Fake;
    impl Brain for Fake {
        fn read(&mut self, path: &Path) -> Option<String> {
            extract::text(path)
        }
        fn embed(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
            let has = |t: &str, w: &[&str]| w.iter().any(|w| t.to_lowercase().contains(w));
            Ok(texts.iter().map(|t| if has(t, &["power", "electricity"]) { vec![1.0, 0.0, 0.0] } else if has(t, &["cat"]) { vec![0.0, 1.0, 0.0] } else { vec![0.0, 0.0, 1.0] }).collect())
        }
    }
    const ON: Settings = Settings { smart: true, history: true };

    fn library(d: &Path) -> Arc<Library> {
        fs::create_dir_all(d.join("mine")).unwrap();
        Library::start(d.join("data"), vec![d.join("mine")], Box::new(|_| Box::new(Fake))).unwrap()
    }
    fn until(what: &str, f: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !f() {
            assert!(Instant::now() < end, "never happened: {what}");
            std::thread::sleep(Duration::from_millis(40));
        }
    }
    fn found(l: &Library, text: &str) -> (Vec<String>, Vec<String>) {
        let a = Ask::new(text).unwrap();
        let names = |v: Vec<Entry>| v.into_iter().map(|e| e.name).collect();
        (names(l.by_words(&a, None)), names(l.by_meaning(&a, None)))
    }

    #[test]
    fn finds_words_and_meaning_and_follows_changes() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("mine/sub/node_modules")).unwrap();
        let p = |s: &str| d.path().join("mine").join(s);
        fs::write(p("sub/doc.txt"), "Your electricity invoice: 120 kWh used").unwrap();
        fs::write(p("pets.txt"), "The cat sleeps a lot today").unwrap();
        fs::write(p("sub/node_modules/x.txt"), "electricity").unwrap();
        let l = library(d.path());
        assert!(found(&l, "electricity").0.is_empty() && l.info().files == 0, "off until turned on");
        l.set(Settings { smart: true, history: false }).unwrap();
        until("learned", || found(&l, "power use").1 == ["doc.txt"]);
        assert_eq!(found(&l, "invoice kwh").0, ["doc.txt"]);
        assert_eq!(l.by_words(&Ask::new("invoices").unwrap(), Some(&p("sub")))[0].note.as_deref(), Some("Your electricity invoice: 120 kWh used"));
        assert!(l.by_words(&Ask::new("invoice").unwrap(), Some(&p("su"))).is_empty(), "only inside the folder");
        fs::write(p("b.txt"), "Duplicate gas bill DEC - 16, decided").unwrap();
        fs::File::options().write(true).open(p("b.txt")).unwrap().set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_600_000_000)).unwrap();
        until("short month", || found(&l, "gas bill from december").0 == ["b.txt"]);
        assert!(found(&l, "gas bill from may").0.is_empty());
        fs::remove_file(p("b.txt")).unwrap();
        assert_eq!(found(&l, "\" OR NOT ( *").0.len(), 0);

        fs::write(p("pets.txt"), "The dog barks at the moon").unwrap();
        until("change seen", || found(&l, "moon").0 == ["pets.txt"] && found(&l, "sleeps").0.is_empty());
        fs::rename(p("sub"), d.path().join("mine/other")).unwrap();
        until("move seen", || l.by_words(&Ask::new("invoice").unwrap(), Some(&p("other"))).len() == 1);
        fs::remove_file(p("pets.txt")).unwrap();
        until("removal seen", || l.info().files == 1);
        l.set(Settings::default()).unwrap();
        assert_eq!(l.info().files, 0);
    }

    #[test]
    fn keeps_versions_and_brings_them_back() {
        let d = tempfile::tempdir().unwrap();
        let l = library(d.path());
        let p = d.path().join("mine").join("letter.txt");
        fs::write(&p, "one").unwrap();
        l.set(ON).unwrap();
        until("first version", || l.versions(&p).len() == 1);
        fs::write(&p, "two!").unwrap();
        until("second version", || l.versions(&p).len() == 2);
        let v = l.versions(&p);
        assert!(v[0].current && !v[1].current);
        let back = l.bring_back(v[1].id).unwrap();
        assert_eq!((fs::read_to_string(&back).unwrap(), fs::read_to_string(&p).unwrap()), ("one".into(), "two!".into()));
        assert!(back.file_name().unwrap().to_string_lossy().starts_with("letter (version 20"));

        let new = p.with_file_name("renamed.txt");
        fs::rename(&p, &new).unwrap();
        until("history follows a rename", || l.versions(&new).len() == 2);
        fs::remove_file(&new).unwrap();
        let gone = l.deleted(&d.path().join("mine"));
        assert_eq!(gone.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["renamed.txt"]);
        assert_eq!(l.bring_back(gone[0].id).unwrap(), new);
        assert_eq!(fs::read_to_string(&new).unwrap(), "two!");
        l.forget_versions().unwrap();
        assert!(l.info().versions == 0 && new.exists() && !d.path().join("data/versions").exists());
    }

    #[test]
    fn thins_out_but_keeps_first_and_latest() {
        let d = tempfile::tempdir().unwrap();
        let l = library(d.path());
        let p = d.path().join("mine").join("a.txt");
        for (n, at) in [100, 200, 201, 300, 400].into_iter().enumerate() {
            fs::write(&p, format!("text {n}")).unwrap();
            let when = std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + at);
            fs::File::options().write(true).open(&p).unwrap().set_modified(when).unwrap();
            let m = fs::metadata(&p).unwrap();
            assert!(l.keep(&p, m.len(), millis(&m)).is_ok());
        }
        l.thin(&key(&p), 4, u64::MAX);
        let times: Vec<i64> = l.versions(&p).iter().map(|v| v.modified / 1000 - 1_700_000_000).collect();
        assert_eq!(times, [400, 300, 200, 100]);
        l.thin(&key(&p), 4, 0);
        assert_eq!(l.versions(&p).len(), 1, "the latest always stays");
    }
}
