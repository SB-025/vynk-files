//! Copied and cut files on the Windows clipboard, in the form Explorer and other programs use.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;

use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW, SetClipboardData};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::w;

use crate::ops::{OpError, Transfer};

const CF_HDROP: u32 = 15;
const EFFECT_COPY: u32 = 1;
const EFFECT_MOVE: u32 = 2;

struct Open;
impl Open {
    fn new(owner: isize) -> Result<Self, OpError> {
        // another program may be holding it for a moment
        for _ in 0..20 {
            if unsafe { OpenClipboard(Some(HWND(owner as *mut _))) }.is_ok() {
                return Ok(Self);
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        Err(OpError::Refused("Another program is using the clipboard. Try again.".into()))
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

fn put(format: u32, bytes: &[u8]) -> Result<(), OpError> {
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        let p = GlobalLock(h);
        if p.is_null() {
            return Err(windows::core::Error::from_thread().into());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p.cast(), bytes.len());
        let _ = GlobalUnlock(h);
        // from here on the memory is Windows'
        SetClipboardData(format, Some(HANDLE(h.0)))?;
    }
    Ok(())
}

/// A DROPFILES block: a 20 byte header, then the paths in UTF-16, each ending in NUL, and one more NUL.
fn drop_files(paths: &[PathBuf]) -> Vec<u8> {
    let mut b = Vec::new();
    for v in [20u32, 0, 0, 0, 1] {
        b.extend(v.to_le_bytes());
    }
    for p in paths {
        b.extend(p.as_os_str().encode_wide().chain([0]).flat_map(u16::to_le_bytes));
    }
    b.extend([0, 0]);
    b
}

pub fn set_files(kind: Transfer, paths: &[PathBuf], owner: isize) -> Result<(), OpError> {
    let _open = Open::new(owner)?;
    unsafe { EmptyClipboard()? };
    let effect = if kind == Transfer::Move { EFFECT_MOVE } else { EFFECT_COPY };
    // the effect first: if the second step fails, there are no files to paste the wrong way
    put(unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) }, &effect.to_le_bytes())?;
    put(CF_HDROP, &drop_files(paths))
}

pub fn files(owner: isize) -> Result<Option<(Transfer, Vec<PathBuf>)>, OpError> {
    let _open = Open::new(owner)?;
    unsafe {
        let Ok(h) = GetClipboardData(CF_HDROP) else { return Ok(None) };
        let drop = HDROP(h.0);
        let n = DragQueryFileW(drop, u32::MAX, None);
        let mut paths = Vec::with_capacity(n as usize);
        for i in 0..n {
            let len = DragQueryFileW(drop, i, None) as usize;
            let mut buf = vec![0u16; len + 1];
            let got = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
            paths.push(PathBuf::from(OsString::from_wide(&buf[..got])));
        }
        let mut effect = EFFECT_COPY;
        if let Ok(h) = GetClipboardData(RegisterClipboardFormatW(w!("Preferred DropEffect"))) {
            let g = HGLOBAL(h.0);
            if GlobalSize(g) >= 4 {
                let p = GlobalLock(g) as *const u32;
                if !p.is_null() {
                    effect = p.read_unaligned();
                    let _ = GlobalUnlock(g);
                }
            }
        }
        let cut = effect & EFFECT_MOVE != 0 && effect & EFFECT_COPY == 0;
        Ok((!paths.is_empty()).then_some((if cut { Transfer::Move } else { Transfer::Copy }, paths)))
    }
}

/// After cut files were pasted they are no longer where the clipboard says.
pub fn clear(owner: isize) -> Result<(), OpError> {
    let _open = Open::new(owner)?;
    Ok(unsafe { EmptyClipboard()? })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_files_layout() {
        let b = drop_files(&[PathBuf::from("C:\\a"), PathBuf::from("D:\\")]);
        assert_eq!(&b[..4], &20u32.to_le_bytes());
        let text: Vec<u16> = b[20..].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        assert_eq!(String::from_utf16(&text).unwrap(), "C:\\a\0D:\\\0\0");
    }
}
