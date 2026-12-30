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
const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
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

fn bytes(format: u32) -> Option<Vec<u8>> {
    unsafe {
        let g = HGLOBAL(GetClipboardData(format).ok()?.0);
        let n = GlobalSize(g);
        let p = GlobalLock(g) as *const u8;
        if p.is_null() {
            return None;
        }
        let out = std::slice::from_raw_parts(p, n).to_vec();
        let _ = GlobalUnlock(g);
        Some(out)
    }
}

/// A copied picture or text as a file: what to call it, its ending, and its content.
pub fn content(owner: isize) -> Result<Option<(&'static str, &'static str, Vec<u8>)>, OpError> {
    let _open = Open::new(owner)?;
    if let Some(png) = bytes(unsafe { RegisterClipboardFormatW(w!("PNG")) }).filter(|b| b.starts_with(b"\x89PNG")) {
        return Ok(Some(("Pasted picture", ".png", png)));
    }
    if let Some(png) = bytes(CF_DIB).and_then(|b| picture(&b)) {
        return Ok(Some(("Pasted picture", ".png", png)));
    }
    let Some(text) = bytes(CF_UNICODETEXT) else { return Ok(None) };
    let units: Vec<u16> = text.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    Ok((!units.is_empty()).then(|| ("Pasted text", ".txt", String::from_utf16_lossy(&units).into_bytes())))
}

/// Windows' own form of a copied picture as a PNG: the plain kinds with 24 or 32 bits for each dot.
fn picture(dib: &[u8]) -> Option<Vec<u8>> {
    let int = |at: usize| Some(i32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?));
    let (head, width, height, form) = (int(0)? as usize, int(4)?, int(8)?, int(16)?);
    let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?) as usize;
    if !(1..=30_000).contains(&width) || height == 0 || height.unsigned_abs() > 30_000 || !matches!((bits, form), (24, 0) | (32, 0) | (32, 3)) {
        return None;
    }
    let (w, h, each) = (width as usize, height.unsigned_abs() as usize, bits / 8);
    let line = (w * each).div_ceil(4) * 4;
    // the short header is followed by three masks when the form is 3
    let data = dib.get(head + if form == 3 && head == 40 { 12 } else { 0 }..)?;
    let mut rgb = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        // the bottom line is first, unless the height is negative
        let row = if height > 0 { h - 1 - y } else { y };
        for dot in data.get(row * line..row * line + w * each)?.chunks_exact(each) {
            rgb.extend([dot[2], dot[1], dot[0]]);
        }
    }
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w as u32, h as u32);
    e.set_color(png::ColorType::Rgb);
    e.write_header().ok()?.write_image_data(&rgb).ok()?;
    Some(out)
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
    fn copied_pictures() {
        // two dots wide, two high, 24 bits, the bottom line first, each line filled up to 8 bytes
        let mut dib = Vec::new();
        for v in [40i32, 2, 2, 1 | 24 << 16, 0, 0, 0, 0, 0, 0] {
            dib.extend(v.to_le_bytes());
        }
        dib.extend([0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0, 0, 0]);
        let png = picture(&dib).unwrap();
        let mut r = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
        let mut px = vec![0; 12];
        r.next_frame(&mut px).unwrap();
        assert_eq!(px, [0, 0, 255, 0, 0, 255, 255, 0, 0, 255, 0, 0]);
        assert!(picture(&dib[..50]).is_none() && picture(&[]).is_none());
    }

    #[test]
    fn drop_files_layout() {
        let b = drop_files(&[PathBuf::from("C:\\a"), PathBuf::from("D:\\")]);
        assert_eq!(&b[..4], &20u32.to_le_bytes());
        let text: Vec<u16> = b[20..].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        assert_eq!(String::from_utf16(&text).unwrap(), "C:\\a\0D:\\\0\0");
    }
}
