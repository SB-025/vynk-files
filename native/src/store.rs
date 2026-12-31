//! What the user chose, and the tabs for the next start: one small file.
use std::path::PathBuf;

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
    pub light: bool,
    pub sort: String,
    pub desc: bool,
    pub hidden: bool,
    pub group: String,
    /// "list", "tiles" or "columns".
    pub layout: String,
    pub details: bool,
    pub recent: bool,
    pub keep_tabs: bool,
    pub tabs: Vec<Kept>,
    pub active: usize,
    pub favourites: Vec<String>,
    /// None until the user changes the ones that are there at first.
    pub smart: Option<Vec<Smart>>,
    pub keys: std::collections::BTreeMap<String, Vec<String>>,
}
impl Default for Store {
    fn default() -> Self {
        Self {
            language: String::new(), light: false, sort: "name".into(), desc: false, hidden: false, group: "none".into(), layout: "list".into(), details: false, recent: true, keep_tabs: true,
            tabs: Vec::new(), active: 0, favourites: Vec::new(), smart: None, keys: Default::default(),
        }
    }
}

fn file() -> PathBuf {
    crate::engine::data_dir().join("window.json")
}

impl Store {
    pub fn read() -> Self {
        std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    /// Through a second file, so that a crash never leaves half of it.
    pub fn save(&self) {
        let (to, new) = (file(), file().with_extension("new"));
        let write = || {
            std::fs::create_dir_all(to.parent().unwrap_or(&to))?;
            std::fs::write(&new, serde_json::to_vec_pretty(self)?)?;
            std::fs::rename(&new, &to)
        };
        if let Err(e) = write() {
            eprintln!("the settings couldn't be saved: {e}");
        }
    }
}
