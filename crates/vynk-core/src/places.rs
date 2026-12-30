use std::path::PathBuf;

use serde::Serialize;
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode};
use windows::core::PCWSTR;

use crate::paths::wide;

#[derive(Debug, Serialize)]
pub struct Place {
    pub kind: &'static str,
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Serialize)]
pub struct Drive {
    pub kind: &'static str,
    pub name: String,
    pub path: PathBuf,
    pub free: u64,
    pub total: u64,
}

/// A folder to use in place of the user's own, for trying things out: `VYNK_HOME`.
pub fn practice() -> Option<PathBuf> {
    std::env::var_os("VYNK_HOME").map(PathBuf::from).filter(|p| p.is_dir())
}

pub fn places() -> Vec<Place> {
    let practice = practice();
    [
        ("desktop", "Desktop", dirs::desktop_dir()),
        ("documents", "Documents", dirs::document_dir()),
        ("downloads", "Downloads", dirs::download_dir()),
        ("pictures", "Pictures", dirs::picture_dir()),
        ("music", "Music", dirs::audio_dir()),
        ("videos", "Videos", dirs::video_dir()),
    ]
    .into_iter()
    .filter_map(|(kind, name, path)| Some(Place { kind, name: name.into(), path: practice.as_ref().map(|p| p.join(name)).or(path).filter(|p| p.is_dir())? }))
    .collect()
}

/// Folders that a cloud program on this PC keeps in step.
pub fn clouds() -> Vec<Place> {
    let place = |name: &str, path: PathBuf| Place { kind: "cloud", name: name.into(), path };
    let mut all = Vec::new();
    if let Some(p) = practice() {
        all.push(place("OneDrive", p.join("OneDrive")));
    } else {
        for (var, name) in [("OneDriveConsumer", "OneDrive"), ("OneDriveCommercial", "OneDrive for work"), ("OneDrive", "OneDrive")] {
            all.extend(std::env::var_os(var).map(|p| place(name, p.into())));
        }
        // Dropbox writes down where its folders are
        let info = dirs::data_local_dir().and_then(|d| std::fs::read(d.join("Dropbox").join("info.json")).ok());
        if let Some(serde_json::Value::Object(o)) = info.and_then(|b| serde_json::from_slice(&b).ok()) {
            all.extend(o.values().filter_map(|v| Some(place("Dropbox", v.get("path")?.as_str()?.into()))));
        }
        if let Some(h) = dirs::home_dir() {
            all.extend([("iCloud Drive", "iCloudDrive"), ("Google Drive", "Google Drive"), ("Google Drive", "My Drive")].map(|(n, f)| place(n, h.join(f))));
        }
    }
    let mut seen: Vec<PathBuf> = Vec::new();
    all.retain(|p| p.path.is_dir() && !seen.contains(&p.path) && { seen.push(p.path.clone()); true });
    all
}

pub fn drives() -> Vec<Drive> {
    // without this an empty card reader makes Windows show "insert a disk"
    let _ = unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, None) };
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .filter_map(|i| {
            let letter = (b'A' + i) as char;
            let root = wide(format!("{letter}:\\"));
            let root_ptr = PCWSTR(root.as_ptr());
            let (kind, plain) = match unsafe { GetDriveTypeW(root_ptr) } {
                2 => ("usb", "Removable drive"),
                3 => ("disk", "Local Disk"),
                4 => ("network", "Network drive"),
                5 => ("cd", "CD drive"),
                6 => ("disk", "RAM disk"),
                _ => return None,
            };
            let (mut free, mut total, mut label) = (0, 0, String::new());
            // a network drive whose server is off would hold everything up for many seconds
            if kind != "network" {
                let mut buf = [0u16; 261];
                unsafe {
                    let ready = GetVolumeInformationW(root_ptr, Some(&mut buf), None, None, None, None).is_ok();
                    if !ready && matches!(kind, "usb" | "cd") {
                        return None;
                    }
                    let _ = GetDiskFreeSpaceExW(root_ptr, Some(&mut free), Some(&mut total), None);
                }
                label = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]);
            }
            let label = if label.is_empty() { plain } else { &label };
            Some(Drive { kind, name: format!("{label} ({letter}:)"), path: format!("{letter}:\\").into(), free, total })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_the_system_drive() {
        let d = super::drives();
        assert!(d.iter().any(|d| d.kind == "disk" && d.total > 0), "{d:?}");
    }
}
