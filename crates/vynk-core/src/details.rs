//! What Windows knows about a file beyond name, size and date: how long a song is, how large a photo, who wrote a document.

use std::path::Path;

use serde::Serialize;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::PropertiesSystem::{GPS_DEFAULT, IPropertyStore, PDFF_DEFAULT, PSFormatForDisplayAlloc, PSGetPropertyKeyFromName, SHGetPropertyStoreFromParsingName};
use windows::core::{PCWSTR, w};

use crate::ops::on_shell_thread;
use crate::paths::{shell_safe, verbatim, wide};

#[derive(Debug, Default, Serialize)]
pub struct Details {
    pub created: Option<i64>,
    /// Name and value, both ready to show.
    pub facts: Vec<(&'static str, String)>,
}

const FACTS: [(&str, PCWSTR); 13] = [
    ("Kind", w!("System.ItemTypeText")),
    ("Title", w!("System.Title")),
    ("Artist", w!("System.Music.Artist")),
    ("Album", w!("System.Music.AlbumTitle")),
    ("Length", w!("System.Media.Duration")),
    ("Dimensions", w!("System.Image.Dimensions")),
    ("Video width", w!("System.Video.FrameWidth")),
    ("Video height", w!("System.Video.FrameHeight")),
    ("Taken", w!("System.Photo.DateTaken")),
    ("Camera", w!("System.Photo.CameraModel")),
    ("Pages", w!("System.Document.PageCount")),
    ("Author", w!("System.Author")),
    ("Version", w!("System.FileVersion")),
];

/// Its content is in the cloud: asking for more would download it.
const ELSEWHERE: u32 = 0x1000 | 0x40_0000;

pub fn details(path: &Path) -> Details {
    let Ok(meta) = std::fs::symlink_metadata(verbatim(path)) else { return Details::default() };
    let created = meta.created().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64);
    let mut out = Details { created, facts: Vec::new() };
    if meta.is_dir() || !shell_safe(path) || std::os::windows::fs::MetadataExt::file_attributes(&meta) & ELSEWHERE != 0 {
        return out;
    }
    let facts = on_shell_thread(|| unsafe {
        let p = wide(path);
        let store: IPropertyStore = SHGetPropertyStoreFromParsingName(PCWSTR(p.as_ptr()), None, GPS_DEFAULT)?;
        let mut facts = Vec::new();
        for (label, name) in FACTS {
            let mut key = PROPERTYKEY::default();
            if PSGetPropertyKeyFromName(name, &mut key).is_err() {
                continue;
            }
            let Ok(value) = store.GetValue(&key) else { continue };
            if value.is_empty() {
                continue;
            }
            let Ok(text) = PSFormatForDisplayAlloc(&key, &value, PDFF_DEFAULT) else { continue };
            // Windows puts marks for the writing direction around dates and sizes
            let shown: String = text.to_string().unwrap_or_default().chars().filter(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}')).collect();
            CoTaskMemFree(Some(text.0.cast()));
            if !shown.trim().is_empty() {
                facts.push((label, shown.trim().to_string()));
            }
        }
        Ok(facts)
    });
    out.facts = facts.unwrap_or_default();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_a_pictures_size() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.png");
        let mut e = png::Encoder::new(std::fs::File::create(&p).unwrap(), 30, 20);
        e.set_color(png::ColorType::Grayscale);
        e.write_header().unwrap().write_image_data(&[0; 600]).unwrap();
        let got = details(&p);
        let size = got.facts.iter().find(|f| f.0 == "Dimensions").map(|f| f.1.clone()).unwrap_or_default();
        assert!(size.contains("30") && size.contains("20"), "{got:?}");
        assert!(got.created.is_some());
        assert!(details(d.path()).facts.is_empty());
        assert!(details(&d.path().join("none")).created.is_none());
    }
}
