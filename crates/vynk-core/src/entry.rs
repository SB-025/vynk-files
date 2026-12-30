use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const HIDDEN: u32 = 0x2;
pub const DIRECTORY: u32 = 0x10;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Stable while the folder stays open, also across refreshes. Never reused within a session.
    pub id: u32,
    pub name: String,
    /// The exact name, only for the rare one that is not valid Unicode: `name` would lead to another file.
    pub raw: Option<OsString>,
    pub size: u64,
    /// Milliseconds since 1970, UTC.
    pub modified: i64,
    pub attrs: u32,
    /// The folder it is in, for a search result; otherwise it is in the open folder.
    pub folder: Option<Arc<PathBuf>>,
    /// How well a search result matches, best first.
    pub rank: u8,
    /// The passage that matched, for a file found by its content.
    pub note: Option<String>,
}

impl Entry {
    pub fn is_dir(&self) -> bool {
        self.attrs & DIRECTORY != 0
    }
    pub fn hidden(&self) -> bool {
        self.attrs & HIDDEN != 0
    }
    pub fn ext(&self) -> &str {
        if self.is_dir() {
            return "";
        }
        match self.name.rfind('.') {
            Some(i) if i > 0 => &self.name[i + 1..],
            _ => "",
        }
    }
    pub fn path(&self, dir: &Path) -> PathBuf {
        let dir = self.folder.as_ref().map_or(dir, |f| f.as_path());
        match &self.raw {
            Some(raw) => dir.join(raw),
            None => dir.join(&self.name),
        }
    }
}
