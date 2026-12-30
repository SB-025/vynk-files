//! Disc images: Windows shows them as a drive, only to read. They are let go of when VynK Files closes.

use std::path::{Path, PathBuf};
use std::time::Duration;

use parking_lot::Mutex;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{GetLogicalDrives, QueryDosDeviceW};
use windows::Win32::Storage::Vhd::{
    ATTACH_VIRTUAL_DISK_FLAG_READ_ONLY, AttachVirtualDisk, DETACH_VIRTUAL_DISK_FLAG_NONE, DetachVirtualDisk, GetVirtualDiskPhysicalPath, OPEN_VIRTUAL_DISK_FLAG_NONE, OpenVirtualDisk, VIRTUAL_DISK_ACCESS_ATTACH_RO,
    VIRTUAL_DISK_ACCESS_DETACH, VIRTUAL_DISK_ACCESS_GET_INFO, VIRTUAL_STORAGE_TYPE, VIRTUAL_STORAGE_TYPE_DEVICE_ISO, VIRTUAL_STORAGE_TYPE_VENDOR_MICROSOFT,
};
use windows::core::{PCWSTR, PWSTR};

use crate::paths::wide;

struct Disc {
    image: PathBuf,
    drive: PathBuf,
    handle: HANDLE,
}
// SAFETY: the handle is only a number to Windows; it may be used from any thread
unsafe impl Send for Disc {}

static DISCS: Mutex<Vec<Disc>> = Mutex::new(Vec::new());

pub fn is_disc(name: &str) -> bool {
    name.len() > 4 && name.to_lowercase().ends_with(".iso")
}

/// The drive letter that stands for `\Device\CdRom1`.
fn letter(device: &str) -> Option<PathBuf> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8).filter(|i| mask & (1 << i) != 0).map(|i| char::from(b'A' + i)).find_map(|c| {
        let mut buf = [0u16; 512];
        let name = wide(format!("{c}:"));
        unsafe { QueryDosDeviceW(PCWSTR(name.as_ptr()), Some(&mut buf)) };
        let end = buf.iter().position(|&u| u == 0).unwrap_or(0);
        String::from_utf16_lossy(&buf[..end]).eq_ignore_ascii_case(device).then(|| format!("{c}:\\").into())
    })
}

/// Shows an image as a drive and returns the drive.
pub fn open(image: &Path) -> Result<PathBuf, String> {
    let mut discs = DISCS.lock();
    if let Some(d) = discs.iter().find(|d| d.image == image) {
        return Ok(d.drive.clone());
    }
    let p = wide(image);
    let kind = VIRTUAL_STORAGE_TYPE { DeviceId: VIRTUAL_STORAGE_TYPE_DEVICE_ISO, VendorId: VIRTUAL_STORAGE_TYPE_VENDOR_MICROSOFT };
    let mut handle = HANDLE::default();
    let no = |e: windows::core::Error| format!("This disc image can't be opened. It may be damaged, or open in another program. ({})", e.message());
    unsafe {
        OpenVirtualDisk(&kind, PCWSTR(p.as_ptr()), VIRTUAL_DISK_ACCESS_ATTACH_RO | VIRTUAL_DISK_ACCESS_GET_INFO | VIRTUAL_DISK_ACCESS_DETACH, OPEN_VIRTUAL_DISK_FLAG_NONE, None, &mut handle).ok().map_err(no)?;
        if let Err(e) = AttachVirtualDisk(handle, None, ATTACH_VIRTUAL_DISK_FLAG_READ_ONLY, 0, None, None).ok() {
            let _ = CloseHandle(handle);
            return Err(no(e));
        }
        let mut buf = [0u16; 260];
        let mut bytes = 520;
        let _ = GetVirtualDiskPhysicalPath(handle, &mut bytes, PWSTR(buf.as_mut_ptr()));
        let physical = String::from_utf16_lossy(&buf[..buf.iter().position(|&u| u == 0).unwrap_or(0)]);
        let device = physical.replace(r"\\.\", r"\Device\");
        for _ in 0..100 {
            // the letter comes a moment later, and the disc has to be readable too
            if let Some(drive) = letter(&device).filter(|d| std::fs::read_dir(d).is_ok()) {
                discs.push(Disc { image: image.into(), drive: drive.clone(), handle });
                return Ok(drive);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = CloseHandle(handle);
    }
    Err("Windows didn't give this disc image a drive letter.".into())
}

pub fn ours(drive: &Path) -> bool {
    DISCS.lock().iter().any(|d| d.drive == drive)
}

/// Takes the drive away again. The image stays as it is.
pub fn eject(drive: &Path) {
    let mut discs = DISCS.lock();
    if let Some(i) = discs.iter().position(|d| d.drive == drive) {
        let d = discs.remove(i);
        unsafe {
            let _ = DetachVirtualDisk(d.handle, DETACH_VIRTUAL_DISK_FLAG_NONE, 0);
            let _ = CloseHandle(d.handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_what_is_no_disc() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.iso");
        std::fs::write(&p, "nonsense".repeat(9000)).unwrap();
        assert!(open(&p).is_err());
        assert!(is_disc("a.ISO") && !is_disc(".iso") && !ours(Path::new("C:\\")));
    }
}
