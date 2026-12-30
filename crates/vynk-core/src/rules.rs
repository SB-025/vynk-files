//! Folder rules: what is to happen by itself, or at a press, with files that turn up in a folder.
//!
//! A rule never deletes for good and never replaces a file: a name that is taken gets a number. Only files directly in the
//! folder count, never folders. The first rule that fits a file is the one that acts. What was done can be undone, and a file
//! that is put back where a rule took it from is left alone from then on.

use std::path::{Component, Path, PathBuf};

use chrono::{Datelike, Local, TimeZone};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::entry::Entry;
use crate::kinds::{KINDS, ending, kind};
use crate::listing::list_dir;
use crate::ops::{self, OpError, Ui};
use crate::paths::{bad_name, verbatim};
use crate::undo::{Kind, Report, put_back};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "what", content = "value", rename_all = "lowercase")]
pub enum When {
    Any,
    /// Part of the name, in any letters.
    Name(String),
    /// Endings, with commas or spaces between them.
    Ending(String),
    /// One of `KINDS`.
    Kind(String),
    /// Megabytes.
    Larger(f64),
    Smaller(f64),
    /// Days since it was last changed.
    Older(f64),
    Newer(f64),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "lowercase")]
pub enum Then {
    /// Into a folder, or with `sub`, into one in it that is named after the file, such as `{kind}\{year}`.
    Move { to: PathBuf, sub: String },
    /// A new name, such as `{date} {name}`. The ending stays.
    Rename { name: String },
    Recycle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FolderRule {
    pub name: String,
    pub folder: PathBuf,
    /// Runs by itself.
    pub auto: bool,
    /// All of these must be so.
    pub when: Vec<When>,
    pub then: Then,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Step {
    pub from: PathBuf,
    /// None for the Recycle Bin.
    pub to: Option<PathBuf>,
    /// Which rule, by its place in the list.
    pub rule: usize,
    #[serde(skip)]
    modified: i64,
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    rules: Vec<FolderRule>,
    /// Files a rule has already dealt with, by path and date.
    done: Vec<(PathBuf, i64)>,
}

/// Rules and what they need to remember.
pub struct Rules {
    file: PathBuf,
    kept: Mutex<Kept>,
    /// What was there at the last look: path, size, date. Only what has stopped changing is touched by itself.
    seen: Mutex<Vec<(PathBuf, u64, i64)>>,
    /// One run at a time.
    running: Mutex<()>,
}

const REMEMBERED: usize = 2000;
/// Downloads that aren't finished, and what other programs keep for themselves.
const UNFINISHED: &[&str] = &["crdownload", "part", "partial", "tmp", "temp", "download", "opdownload", "aria2", "lock"];

impl FolderRule {
    /// Why it can't be used.
    pub fn problem(&self) -> Option<String> {
        let says = |s: &str| Some(s.to_string());
        if !self.folder.is_absolute() || crate::away::is_place(&self.folder) {
            return says("Choose a folder on this PC to look after.");
        }
        if self.folder.parent().is_none() || ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"].iter().filter_map(std::env::var_os).any(|d| inside(&self.folder, Path::new(&d))) {
            return says("Rules don't work on a whole drive or on folders of Windows and programs.");
        }
        if self.when.is_empty() {
            return says("Say which files the rule is for.");
        }
        for w in &self.when {
            match w {
                When::Name(t) | When::Ending(t) if t.trim().is_empty() => return says("A condition is still empty."),
                When::Kind(k) if !KINDS.contains(&k.as_str()) => return says("Choose a kind of file."),
                When::Larger(n) | When::Smaller(n) | When::Older(n) | When::Newer(n) if !n.is_finite() || *n < 0.0 => return says("A number is missing."),
                _ => {}
            }
        }
        match &self.then {
            Then::Move { to, .. } if !to.is_absolute() || crate::away::is_place(to) => says("Choose the folder to move files to."),
            Then::Move { to, sub } if sub.trim().is_empty() && same(to, &self.folder) => says("The files are in that folder already."),
            Then::Move { sub, .. } => sub_of(sub, &sample()).err(),
            Then::Rename { name } if !name.contains("{name}") => says("The new name needs {name} in it, or all files would be called the same."),
            Then::Rename { name } => bad_name(&fill(name, &sample())).map(str::to_string),
            Then::Recycle if self.when.iter().all(|w| *w == When::Any) => says("A rule can't recycle every file. Say which ones."),
            Then::Recycle => None,
        }
    }

    fn fits(&self, e: &Entry, now: i64) -> bool {
        let days = |n: f64| (n * 86_400_000.0) as i64;
        self.when.iter().all(|w| match w {
            When::Any => true,
            When::Name(t) => e.name.to_lowercase().contains(&t.trim().to_lowercase()),
            When::Ending(t) => t.split([',', ' ', ';']).map(|x| x.trim().trim_start_matches(['*', '.']).to_lowercase()).any(|x| !x.is_empty() && e.name.to_lowercase().ends_with(&format!(".{x}"))),
            When::Kind(k) => KINDS[kind(&ending(&e.name))] == k,
            When::Larger(n) => e.size as f64 > n * 1_048_576.0,
            When::Smaller(n) => (e.size as f64) < n * 1_048_576.0,
            When::Older(n) => now - e.modified > days(*n),
            When::Newer(n) => now - e.modified < days(*n),
        })
    }
}

fn sample() -> Entry {
    Entry { id: 0, name: "Name.txt".into(), raw: None, size: 1, modified: 1_700_000_000_000, attrs: 0, folder: None, rank: 0, note: None }
}

fn key(p: &Path) -> String {
    p.to_string_lossy().trim_end_matches('\\').to_lowercase()
}
fn same(a: &Path, b: &Path) -> bool {
    key(a) == key(b)
}
fn inside(p: &Path, dir: &Path) -> bool {
    Path::new(&key(p)).starts_with(key(dir))
}

/// The words in braces, as they are for a file.
fn fill(template: &str, e: &Entry) -> String {
    let day = Local.timestamp_millis_opt(e.modified).earliest().unwrap_or_else(Local::now);
    let end = ending(&e.name);
    let stem = if end.is_empty() { &e.name } else { &e.name[..e.name.len() - end.len() - 1] };
    template
        .replace("{year}", &format!("{:04}", day.year()))
        .replace("{month}", &format!("{:02}", day.month()))
        .replace("{day}", &format!("{:02}", day.day()))
        .replace("{date}", &day.format("%Y-%m-%d").to_string())
        .replace("{kind}", FOLDERS[kind(&end)])
        .replace("{ending}", &if end.is_empty() { "NONE".into() } else { end.to_uppercase() })
        // last, as a file's own name may have braces in it
        .replace("{name}", stem)
        .trim()
        .to_string()
}

/// What the kinds are called as folders, in the order of `KINDS`.
const FOLDERS: [&str; KINDS.len()] = ["Videos", "Pictures", "Music", "Documents", "Archives", "Code", "Data", "Programs", "Other"];

/// The folder below, which must stay below.
fn sub_of(template: &str, e: &Entry) -> Result<PathBuf, String> {
    let mut out = PathBuf::new();
    for part in template.split(['\\', '/']).filter(|p| !p.trim().is_empty()) {
        let name = fill(part, e);
        match bad_name(&name) {
            Some(why) => return Err(why.into()),
            None if Path::new(&name).components().all(|c| matches!(c, Component::Normal(_))) => out.push(name),
            None => return Err("This can't be the name of a folder.".into()),
        }
    }
    Ok(out)
}

/// "name.txt", or "name (2).txt" when that is taken on the disk or in the plan.
fn free(dir: &Path, stem: &str, end: &str, taken: &std::collections::HashSet<String>) -> Option<PathBuf> {
    let dot = if end.is_empty() { String::new() } else { format!(".{end}") };
    (1..10_000).map(|n| dir.join(if n == 1 { format!("{stem}{dot}") } else { format!("{stem} ({n}){dot}") })).find(|p| !taken.contains(&key(p)) && std::fs::symlink_metadata(verbatim(p)).is_err())
}

/// What the rules would do in their folders now. Nothing is changed.
pub fn plan(rules: &[(usize, FolderRule)], skip: &dyn Fn(&Path, &Entry) -> bool) -> Vec<Step> {
    let now = Local::now().timestamp_millis();
    let mut folders: Vec<&Path> = Vec::new();
    for (_, r) in rules {
        if r.problem().is_none() && !folders.iter().any(|f| same(f, &r.folder)) {
            folders.push(&r.folder);
        }
    }
    let mut steps = Vec::new();
    let mut taken = std::collections::HashSet::new();
    for folder in folders {
        let mut found: Vec<Entry> = Vec::new();
        let _ = list_dir(folder, 1024, &|| false, &mut |b| found.extend(b));
        found.sort_by(|a, b| crate::view::natural_cmp(&a.name, &b.name));
        for e in found {
            // folders, links, files that are only online, hidden ones and those of the system
            if e.is_dir() || e.attrs & (0x400 | 0x1000 | 0x40_0000 | 0x2 | 0x4) != 0 || UNFINISHED.contains(&ending(&e.name).as_str()) || e.name.starts_with("~$") {
                continue;
            }
            let from = e.path(folder);
            let Some((at, rule)) = rules.iter().find(|(_, r)| same(&r.folder, folder) && r.problem().is_none() && r.fits(&e, now)) else { continue };
            if skip(&from, &e) {
                continue;
            }
            let end = e.name.rsplit_once('.').filter(|(s, _)| !s.is_empty()).map_or("", |x| x.1);
            let stem = if end.is_empty() { e.name.as_str() } else { &e.name[..e.name.len() - end.len() - 1] };
            let to = match &rule.then {
                Then::Recycle => None,
                Then::Move { to, sub } => {
                    let Ok(sub) = sub_of(sub, &e) else { continue };
                    let dir = to.join(sub);
                    if same(&dir, folder) {
                        continue;
                    }
                    match free(&dir, stem, end, &taken) {
                        Some(p) => Some(p),
                        None => continue,
                    }
                }
                Then::Rename { name } => {
                    let new = fill(name, &e);
                    if new == stem || bad_name(&new).is_some() {
                        continue;
                    }
                    match free(folder, &new, end, &taken) {
                        Some(p) => Some(p),
                        None => continue,
                    }
                }
            };
            if let Some(t) = &to {
                taken.insert(key(t));
            }
            steps.push(Step { from, to, rule: *at, modified: e.modified });
        }
    }
    steps
}

/// What a run did: for the history, and in how many files.
pub type Ran = (Vec<(Kind, Report)>, usize, Result<(), OpError>);

impl Rules {
    pub fn read(file: PathBuf) -> Self {
        let kept = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { file, kept: Mutex::new(kept), seen: Mutex::default(), running: Mutex::default() }
    }

    pub fn all(&self) -> Vec<FolderRule> {
        self.kept.lock().rules.clone()
    }

    pub fn set(&self, rules: Vec<FolderRule>) -> Result<(), String> {
        if let Some((r, why)) = rules.iter().find_map(|r| Some((r, r.problem()?))) {
            return Err(format!("{}: {why}", if r.name.is_empty() { "The new rule" } else { &r.name }));
        }
        let mut k = self.kept.lock();
        k.rules = rules;
        self.save(&k)
    }

    fn save(&self, k: &Kept) -> Result<(), String> {
        let write = || -> std::io::Result<()> {
            if let Some(d) = self.file.parent() {
                std::fs::create_dir_all(d)?;
            }
            let new = self.file.with_extension("new");
            std::fs::write(&new, serde_json::to_vec(k)?)?;
            std::fs::rename(new, &self.file)
        };
        write().map_err(|e| format!("The rules couldn't be saved: {e}"))
    }

    /// Does what was planned and shown. A file that has changed since is left alone.
    pub fn apply(&self, steps: Vec<Step>, ui: Ui, progress: crate::archive::Progress) -> Ran {
        let _one = self.running.lock();
        let (mut moved, mut bin, mut wrong, mut stopped) = (Vec::new(), Vec::new(), None, false);
        let total = steps.len() as u64;
        for (n, s) in steps.into_iter().enumerate() {
            if !progress(n as u64, total) {
                stopped = true;
                break;
            }
            let still = std::fs::symlink_metadata(verbatim(&s.from)).is_ok_and(|m| crate::library::millis(&m) == s.modified);
            if !still {
                continue;
            }
            // noted first: should it be put back, it stays there
            self.remember(&[(s.from.clone(), s.modified)]);
            let Some(to) = s.to else {
                bin.push(s.from);
                continue;
            };
            let made = to.parent().map_or(Ok(()), |d| std::fs::create_dir_all(verbatim(d)));
            match made.map_err(OpError::from).and_then(|()| put_back(&to, &s.from, ui)) {
                Ok(()) => {
                    self.remember(&[(to.clone(), s.modified)]);
                    moved.push((s.from, to));
                }
                Err(e) => drop(wrong.get_or_insert(e)),
            }
        }
        let mut out = Vec::new();
        let mut n = moved.len();
        if !moved.is_empty() {
            out.push((Kind::Move, Report::of(moved)));
        }
        if !bin.is_empty() && !stopped {
            let (r, e) = ops::recycle(&bin, ui);
            n += r.pairs.len();
            out.push((Kind::Recycle, r));
            if let Err(e) = e {
                wrong.get_or_insert(e);
            }
        }
        let k = self.kept.lock();
        let saved = self.save(&k);
        drop(k);
        let r = match (stopped, wrong) {
            (true, _) => Err(OpError::Cancelled),
            (_, Some(e)) => Err(e),
            _ => saved.map_err(OpError::Refused),
        };
        (out, n, r)
    }

    fn remember(&self, files: &[(PathBuf, i64)]) {
        let mut k = self.kept.lock();
        k.done.extend_from_slice(files);
        let over = k.done.len().saturating_sub(REMEMBERED);
        k.done.drain(..over);
    }

    /// A look at the folders whose rules run by themselves. A file is taken only once it was the same at two looks.
    pub fn look(&self) -> Vec<Step> {
        let (rules, done) = {
            let k = self.kept.lock();
            let rules: Vec<(usize, FolderRule)> = k.rules.iter().cloned().enumerate().filter(|(_, r)| r.auto).collect();
            if rules.is_empty() {
                return Vec::new();
            }
            (rules, k.done.clone())
        };
        let before = std::mem::take(&mut *self.seen.lock());
        let now = Mutex::new(Vec::new());
        let steps = plan(&rules, &|p, e| {
            if done.iter().any(|(d, m)| *m == e.modified && same(d, p)) {
                return true;
            }
            let seen = (p.to_path_buf(), e.size, e.modified);
            let new = !before.contains(&seen);
            now.lock().push(seen);
            // one that another program is still writing to can't be opened alone
            new || std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 1 | 4).open(verbatim(p)).is_err()
        });
        *self.seen.lock() = now.into_inner();
        steps
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn rule(folder: &Path, when: Vec<When>, then: Then) -> FolderRule {
        FolderRule { name: "r".into(), folder: folder.into(), auto: true, when, then }
    }
    fn go(_: u64, _: u64) -> bool {
        true
    }

    #[test]
    fn sorts_and_never_overwrites() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s.replace('/', "\\"));
        fs::create_dir_all(p("in/a folder.pdf")).unwrap();
        fs::create_dir_all(p("out/Documents")).unwrap();
        fs::write(p("out/Documents/bill.pdf"), "old").unwrap();
        for n in ["bill.pdf", "Photo.JPG", "half.pdf.crdownload", "keep.txt", "x.zip"] {
            fs::write(p("in").join(n), n).unwrap();
        }
        let rules = Rules::read(p("rules.json"));
        rules
            .set(vec![
                rule(&p("in"), vec![When::Ending("pdf, .doc".into())], Then::Move { to: p("out"), sub: "{kind}".into() }),
                rule(&p("in"), vec![When::Kind("picture".into())], Then::Move { to: p("out"), sub: "{kind}/{year}".into() }),
                rule(&p("in"), vec![When::Name("KEEP".into())], Then::Rename { name: "{name} - kept".into() }),
            ])
            .unwrap();
        assert_eq!(Rules::read(p("rules.json")).all().len(), 3, "kept on the disk");
        assert!(rules.look().is_empty(), "first it only looks");
        fs::write(p("in/x.zip"), "more").unwrap();
        let steps = rules.look();
        let year = Local::now().year().to_string();
        let want = [("in/bill.pdf", "out/Documents/bill (2).pdf".to_string()), ("in/keep.txt", "in/keep - kept.txt".into()), ("in/Photo.JPG", format!("out/Pictures/{year}/Photo.JPG"))];
        assert_eq!(steps.iter().map(|s| (s.from.clone(), s.to.clone().unwrap())).collect::<Vec<_>>(), want.map(|(a, b)| (p(a), p(&b))));
        let (reports, n, r) = rules.apply(steps, Ui::Silent, &mut go);
        r.unwrap();
        assert_eq!((n, reports.len()), (3, 1));
        assert_eq!(fs::read_to_string(p("out/Documents/bill.pdf")).unwrap(), "old");
        assert_eq!(fs::read_to_string(p("out/Documents/bill (2).pdf")).unwrap(), "bill.pdf");
        assert!(p("in/half.pdf.crdownload").exists() && p("in/a folder.pdf").is_dir());
        // a renamed file isn't renamed again, and one that is put back stays
        put_back(&p("in/bill.pdf"), &p("out/Documents/bill (2).pdf"), Ui::Silent).unwrap();
        rules.look();
        assert!(rules.look().is_empty());
        // also after a restart
        let again = Rules::read(p("rules.json"));
        again.look();
        assert!(again.look().is_empty());
        // but at a press they are taken
        let all: Vec<_> = again.all().into_iter().enumerate().collect();
        assert_eq!(plan(&all, &|_, _| false).len(), 2);
    }

    #[test]
    fn leaves_files_in_use() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("in")).unwrap();
        let rules = Rules::read(d.path().join("r"));
        rules.set(vec![rule(&d.path().join("in"), vec![When::Larger(0.0)], Then::Recycle)]).unwrap();
        let f = d.path().join("in").join("a.txt");
        fs::write(&f, "a").unwrap();
        let held = fs::OpenOptions::new().append(true).open(&f).unwrap();
        rules.look();
        assert!(rules.look().is_empty(), "somebody is writing to it");
        drop(held);
        let steps = rules.look();
        assert_eq!((steps.len(), steps[0].to.clone()), (1, None));
        // changed between the look and the deed
        fs::write(&f, "other").unwrap();
        fs::File::options().write(true).open(&f).unwrap().set_modified(std::time::UNIX_EPOCH).unwrap();
        assert_eq!(rules.apply(steps, Ui::Silent, &mut go).1, 0);
        assert!(f.exists());
    }

    #[test]
    fn refuses_what_would_do_harm() {
        let d = tempfile::tempdir().unwrap();
        let bad = |f: &str, when: Vec<When>, then: Then| rule(Path::new(f), when, then).problem().is_some();
        let pdf = || vec![When::Ending("pdf".into())];
        assert!(bad("C:\\", pdf(), Then::Recycle) && bad("C:\\Windows\\System32", pdf(), Then::Recycle) && bad("Downloads", pdf(), Then::Recycle));
        assert!(bad("C:\\a", vec![], Then::Recycle) && bad("C:\\a", vec![When::Any], Then::Recycle) && bad("C:\\a", vec![When::Name(" ".into())], Then::Recycle));
        for sub in ["..\\x", "a:b", "con"] {
            assert!(bad("C:\\a", pdf(), Then::Move { to: d.path().into(), sub: sub.into() }), "{sub}");
        }
        assert!(bad("C:\\a", pdf(), Then::Move { to: "C:\\A\\".into(), sub: String::new() }));
        assert!(bad("C:\\a", pdf(), Then::Rename { name: "same".into() }));
        assert!(!bad("C:\\a", pdf(), Then::Rename { name: "{date} {name}".into() }));
    }
}
