//! Small pictures of files, and the start of a text file.

use std::io::Read;
use std::path::Path;

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW, HBITMAP, ReleaseDC};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_ICONONLY, SIIGBF_THUMBNAILONLY};
use windows::core::PCWSTR;

use crate::ops::{OpError, on_shell_thread};
use crate::paths::{shell_safe, verbatim, wide};

struct Bitmap(HBITMAP);
impl Drop for Bitmap {
    fn drop(&mut self) {
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

/// Windows' picture of a file as a PNG, at most `size` pixels each way. `icon`: the file's icon instead of its content.
pub fn picture(path: &Path, size: i32, icon: bool) -> Result<Vec<u8>, OpError> {
    if !shell_safe(path) {
        return Err(OpError::Refused("No picture for this name.".into()));
    }
    on_shell_thread(|| unsafe {
        let w = wide(path);
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None)?;
        let kind: SIIGBF = if icon { SIIGBF_ICONONLY } else { SIIGBF_THUMBNAILONLY };
        let bitmap = Bitmap(factory.GetImage(SIZE { cx: size, cy: size }, kind)?);
        let mut info = BITMAP::default();
        GetObjectW(bitmap.0.into(), size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as *mut _));
        let (width, height) = (info.bmWidth, info.bmHeight.abs());
        if width <= 0 || height <= 0 || width > 4096 || height > 4096 {
            return Err(OpError::Refused("No picture.".into()));
        }
        let mut px = vec![0u8; (width * height * 4) as usize];
        let mut head = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // the top row first
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = GetDC(None);
        let lines = GetDIBits(dc, bitmap.0, 0, height as u32, Some(px.as_mut_ptr().cast()), &mut head, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if lines == 0 {
            return Err(OpError::Refused("No picture.".into()));
        }
        // blue-green-red with the colours already multiplied by the opacity; a picture without any opacity is a solid one
        let solid = px.chunks_exact(4).all(|p| p[3] == 0);
        for p in px.chunks_exact_mut(4) {
            p.swap(0, 2);
            match p[3] {
                _ if solid => p[3] = 255,
                0 | 255 => {}
                a => p[..3].iter_mut().for_each(|c| *c = (*c as u32 * 255 / a as u32).min(255) as u8),
            }
        }
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, width as u32, height as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_compression(png::Compression::Fast);
        let bad = |_| OpError::Refused("No picture.".into());
        enc.write_header().map_err(bad)?.write_image_data(&px).map_err(bad)?;
        Ok(out)
    })
}

/// The start of a text file, and whether there is more. `None` when it is not text.
pub fn text(path: &Path, limit: usize) -> std::io::Result<Option<(String, bool)>> {
    let mut raw = Vec::new();
    std::fs::File::open(verbatim(path))?.take(limit as u64 + 1).read_to_end(&mut raw)?;
    let more = raw.len() > limit;
    raw.truncate(limit);
    Ok(decode(&raw, more).map(|t| (t, more)))
}

pub fn decode(raw: &[u8], cut: bool) -> Option<String> {
    let utf16 = |raw: &[u8], f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&raw.chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>());
    match raw {
        [0xFF, 0xFE, rest @ ..] => return Some(utf16(rest, u16::from_le_bytes)),
        [0xFE, 0xFF, rest @ ..] => return Some(utf16(rest, u16::from_be_bytes)),
        _ => {}
    }
    if raw.contains(&0) {
        return None;
    }
    let raw = raw.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(raw);
    match std::str::from_utf8(raw) {
        Ok(t) => Some(t.into()),
        // cut off in the middle of a letter
        Err(e) if cut && e.error_len().is_none() => Some(String::from_utf8_lossy(&raw[..e.valid_up_to()]).into_owned()),
        Err(_) => {
            let odd = raw.iter().filter(|&&b| b < 32 && !matches!(b, 9 | 10 | 12 | 13 | 27)).count();
            // an older file in a Western encoding, unless it is full of control characters
            (odd * 100 <= raw.len()).then(|| raw.iter().map(|&b| b as char).collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes() {
        assert_eq!(decode("héllo".as_bytes(), false).unwrap(), "héllo");
        assert_eq!(decode(b"\xFF\xFEh\0i\0", false).unwrap(), "hi");
        assert_eq!(decode(b"caf\xE9", false).unwrap(), "café");
        assert_eq!(decode(&"é".as_bytes()[..1], true).unwrap(), "");
        assert_eq!(decode(b"PK\0\x01", false), None);
    }

    #[test]
    fn pictures() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("red.bmp");
        // a 2 x 2 bitmap
        let mut b = b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x02\0\0\0\x02\0\0\0\x01\0\x18\0\0\0\0\0\x10\0\0\0".to_vec();
        b.extend([0; 16]);
        b.extend([0, 0, 255, 0, 0, 255, 0, 0, 0, 0, 255, 0, 0, 255, 0, 0]);
        std::fs::write(&p, b).unwrap();
        for icon in [false, true] {
            assert!(picture(&p, 64, icon).unwrap().starts_with(b"\x89PNG"), "icon: {icon}");
        }
    }
}
