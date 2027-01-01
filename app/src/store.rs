//! What the user chose, and the tabs for the next start: one small file.
use std::path::PathBuf;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Kept {
    pub paths: Vec<String>,
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Smart {
    pub name: String,
    pub path: String,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Store {
    pub language: String,
    /// "light", "system" or empty for the dark one.
    pub theme: String,
    /// Headings that stand still.
    pub still: bool,
    pub sort: String,
    pub desc: bool,
    pub hidden: bool,
    pub group: String,
    /// "list", "tiles" or "columns".
    pub layout: String,
    pub details: bool,
    pub recent: bool,
    pub keep_tabs: bool,
    /// Compare every copy with its original.
    pub check: bool,
    pub tabs: Vec<Kept>,
    pub active: usize,
    pub favourites: Vec<String>,
    /// None until the user changes the ones that are there at first.
    pub smart: Option<Vec<Smart>>,
    pub keys: std::collections::BTreeMap<String, Vec<String>>,
    /// Of a window that isn't the first: its tabs aren't kept.
    #[serde(skip)]
    pub second: bool,
}
/// As it was saved last, by whichever window.
static NOW: Mutex<Option<Store>> = Mutex::new(None);
impl Default for Store {
    fn default() -> Self {
        Self {
            language: String::new(), theme: String::new(), still: false, sort: "name".into(), desc: false, hidden: false, group: "none".into(), layout: "list".into(), details: false, recent: true, keep_tabs: true, check: true,
            tabs: Vec::new(), active: 0, favourites: Vec::new(), smart: None, keys: Default::default(), second: false,
        }
    }
}

fn file() -> PathBuf {
    crate::engine::data_dir().join("window.json")
}

impl Store {
    pub fn read() -> Self {
        match std::fs::read(file()) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
            // the first start since the window was a browser's
            Err(_) => crate::moved::read().unwrap_or_default(),
        }
    }
    /// What another window has changed meanwhile.
    pub fn sync(&mut self) {
        if let Some(now) = NOW.lock().clone() {
            *self = Self { second: self.second, tabs: std::mem::take(&mut self.tabs), active: self.active, ..now };
        }
    }
    /// Through a second file, so that a crash never leaves half of it.
    pub fn save(&self) {
        let mut now = NOW.lock();
        let mut all = self.clone();
        if self.second {
            let first = now.take().unwrap_or_else(Self::read);
            (all.tabs, all.active) = (first.tabs, first.active);
        }
        let (to, new) = (file(), file().with_extension("new"));
        let write = || {
            std::fs::create_dir_all(to.parent().unwrap_or(&to))?;
            std::fs::write(&new, serde_json::to_vec_pretty(&all)?)?;
            std::fs::rename(&new, &to)
        };
        if let Err(e) = write() {
            eprintln!("the settings couldn't be saved: {e}");
        }
        *now = Some(all);
    }
}
