use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::Path;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FIND_FIRST_EX_LARGE_FETCH, FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW, WIN32_FIND_DATAW,
};
use windows::core::PCWSTR;

use crate::entry::Entry;
use crate::paths::{verbatim, wide};

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ListError {
    #[error("This folder doesn't exist any more, or was moved.")]
    NotFound,
    #[error("You don't have permission to open this folder.")]
    AccessDenied,
    #[error("The drive isn't ready. Is it plugged in?")]
    NotReady,
    #[error("The network location can't be reached.")]
    Network,
    #[error("Cancelled")]
    Cancelled,
    #[error("Windows couldn't read this folder (error {0}).")]
    Os(u32),
}

fn classify(e: &windows::core::Error) -> ListError {
    match e.code().0 as u32 & 0xFFFF {
        2 | 3 | 123 | 267 => ListError::NotFound,
        5 => ListError::AccessDenied,
        21 | 1112 => ListError::NotReady,
        51 | 53 | 64 | 67 | 121 | 1203 | 1231 => ListError::Network,
        code => ListError::Os(code),
    }
}

struct Find(HANDLE);
impl Drop for Find {
    fn drop(&mut self) {
        let _ = unsafe { FindClose(self.0) };
    }
}

fn to_entry(d: &WIN32_FIND_DATAW) -> Option<Entry> {
    let len = d.cFileName.iter().position(|&c| c == 0).unwrap_or(d.cFileName.len());
    let units = &d.cFileName[..len];
    if units == [0x2e] || units == [0x2e, 0x2e] {
        return None;
    }
    let (name, raw) = match String::from_utf16(units) {
        Ok(n) => (n, None),
        Err(_) => (String::from_utf16_lossy(units), Some(OsString::from_wide(units))),
    };
    // what is still being copied shows only among the hidden files
    let attrs = if crate::fastcopy::is_part(&name) { d.dwFileAttributes | crate::entry::HIDDEN } else { d.dwFileAttributes };
    let ticks = (d.ftLastWriteTime.dwHighDateTime as i64) << 32 | d.ftLastWriteTime.dwLowDateTime as i64;
    Some(Entry {
        id: 0,
        name,
        raw,
        size: (d.nFileSizeHigh as u64) << 32 | d.nFileSizeLow as u64,
        modified: ticks / 10_000 - 11_644_473_600_000,
        attrs,
        folder: None,
        rank: 0,
        note: None,
    })
}

/// Reads `dir`, handing entries over in batches so a slow folder can show its first files early.
pub fn list_dir(dir: &Path, batch: usize, cancelled: &dyn Fn() -> bool, on_batch: &mut dyn FnMut(Vec<Entry>)) -> Result<(), ListError> {
    let pattern = wide(verbatim(&dir.join("*")));
    let mut data = WIN32_FIND_DATAW::default();
    let first = unsafe {
        FindFirstFileExW(PCWSTR(pattern.as_ptr()), FindExInfoBasic, &mut data as *mut _ as *mut _, FindExSearchNameMatch, None, FIND_FIRST_EX_LARGE_FETCH)
    };
    let find = match first {
        Ok(h) => Find(h),
        // an empty drive has not even "." to find
        Err(e) if e.code().0 as u32 & 0xFFFF == 2 && dir.is_dir() => return Ok(()),
        Err(e) => return Err(classify(&e)),
    };
    let mut out = Vec::with_capacity(batch);
    loop {
        out.extend(to_entry(&data));
        if out.len() >= batch {
            on_batch(std::mem::replace(&mut out, Vec::with_capacity(batch)));
            if cancelled() {
                return Err(ListError::Cancelled);
            }
        }
        if let Err(e) = unsafe { FindNextFileW(find.0, &mut data) } {
            if e.code().0 as u32 & 0xFFFF != 18 {
                return Err(classify(&e));
            }
            break;
        }
    }
    if !out.is_empty() {
        on_batch(out);
    }
    Ok(())
}
