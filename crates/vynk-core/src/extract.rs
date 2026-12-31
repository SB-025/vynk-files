//! The words in a document or a picture. Runs in the helper process: a broken file may crash or hang what reads it.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use quick_xml::events::Event;
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{IRandomAccessStream, InMemoryRandomAccessStream};
use windows::Storage::{FileAccessMode, StorageFile};
use windows::core::{HSTRING, Interface};

use crate::preview;

const PLAIN: &[&str] = &["txt", "md", "csv", "log", "rst", "tex", "srt"];
const OFFICE: &[&str] = &["docx", "xlsx", "pptx", "odt", "ods", "odp"];
const PICTURES: &[&str] = &["png", "jpg", "jpeg", "jfif", "bmp", "tif", "tiff", "heic", "webp"];
/// As much text as is kept of one file.
const LIMIT: usize = 200_000;

pub fn is_picture(ext: &str) -> bool {
    PICTURES.contains(&ext)
}

pub fn readable(ext: &str) -> bool {
    ext == "pdf" || PLAIN.contains(&ext) || OFFICE.contains(&ext) || is_picture(ext)
}

pub fn text(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let mut t = if PLAIN.contains(&ext.as_str()) {
        preview::text(path, LIMIT).ok()??.0
    } else if OFFICE.contains(&ext.as_str()) {
        office(path, &ext)?
    } else if ext == "pdf" {
        let t = pdf_extract::extract_text(path).unwrap_or_default();
        // hardly a word: the pages are pictures, from a scanner
        if t.chars().filter(|c| c.is_alphanumeric()).count() < 40 { scanned(path).unwrap_or(t) } else { t }
    } else if is_picture(&ext) {
        picture(path).ok()?
    } else {
        return None;
    };
    if t.len() > LIMIT {
        t.truncate(t.floor_char_boundary(LIMIT));
    }
    Some(t.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn office(path: &Path, ext: &str) -> Option<String> {
    let mut zip = zip::ZipArchive::new(File::open(path).ok()?).ok()?;
    let mut parts: Vec<String> = zip
        .file_names()
        .filter_map(|n| n.ok().map(|n| n.into_owned()))
        .filter(|n| match ext {
            "docx" => n == "word/document.xml",
            "xlsx" => n == "xl/sharedStrings.xml",
            "pptx" => n.starts_with("ppt/slides/slide") && n.ends_with(".xml"),
            _ => n == "content.xml",
        })
        .collect();
    parts.sort_by(|a, b| crate::view::natural_cmp(a, b));
    let mut out = String::new();
    for part in parts {
        let mut xml = Vec::new();
        // a small file can unpack to an endless one
        zip.by_name(&part).ok()?.take(30 << 20).read_to_end(&mut xml).ok()?;
        xml_text(&xml, ext.starts_with("od"), &mut out);
        if out.len() > LIMIT {
            break;
        }
    }
    Some(out)
}

/// The text of `<w:t>`, `<a:t>` or `<t>`, or of everything in an OpenDocument file.
fn xml_text(xml: &[u8], everything: bool, out: &mut String) {
    let mut r = quick_xml::Reader::from_reader(xml);
    let mut inside = everything;
    while out.len() <= LIMIT {
        match r.read_event() {
            Ok(Event::Start(e)) if !everything => inside = e.local_name().as_ref() == "t",
            Ok(Event::End(e)) => {
                inside = everything;
                if matches!(e.local_name().as_ref(), "p" | "h" | "si" | "tc") {
                    out.push('\n');
                }
            }
            Ok(Event::Text(t)) if inside => out.push_str(&t),
            Ok(Event::GeneralRef(t)) if inside => match &*t {
                "amp" => out.push('&'),
                "lt" => out.push('<'),
                "gt" => out.push('>'),
                "quot" => out.push('"'),
                "apos" => out.push('\''),
                _ => out.extend(t.resolve_char_ref().ok().flatten()),
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
}

pub(crate) fn stored(path: &Path) -> windows::core::Result<StorageFile> {
    StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()
}

fn picture(path: &Path) -> windows::core::Result<String> {
    recognize(&stored(path)?.OpenAsync(FileAccessMode::Read)?.join()?)
}

/// Windows' own text recognition, in the languages the user has set up.
fn recognize(stream: &IRandomAccessStream) -> windows::core::Result<String> {
    let decoder = BitmapDecoder::CreateAsync(stream)?.join()?;
    let (w, h) = (decoder.PixelWidth()?, decoder.PixelHeight()?);
    let max = OcrEngine::MaxImageDimension()?.min(2600);
    let longest = w.max(h) as f64;
    let fit = (max as f64 / longest).min(1.0);
    let mut out = read_at(&decoder, w as f64 * fit, h as f64 * fit)?;
    // small print is read far better enlarged, but larger print sometimes worse: both readings are kept
    if longest < 1800.0 {
        let grow = (max as f64 / longest).min(2.5);
        out.push('\n');
        out += &read_at(&decoder, w as f64 * grow, h as f64 * grow)?;
    }
    Ok(out)
}

fn read_at(decoder: &BitmapDecoder, w: f64, h: f64) -> windows::core::Result<String> {
    let t = BitmapTransform::new()?;
    t.SetInterpolationMode(BitmapInterpolationMode::Cubic)?;
    t.SetScaledWidth((w as u32).max(1))?;
    t.SetScaledHeight((h as u32).max(1))?;
    let bitmap = decoder
        .GetSoftwareBitmapTransformedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Premultiplied, &t, ExifOrientationMode::RespectExifOrientation, ColorManagementMode::DoNotColorManage)?
        .join()?;
    Ok(OcrEngine::TryCreateFromUserProfileLanguages()?.RecognizeAsync(&bitmap)?.join()?.Text()?.to_string())
}

fn scanned(path: &Path) -> windows::core::Result<String> {
    let doc = PdfDocument::LoadFromFileAsync(&stored(path)?)?.join()?;
    let mut out = String::new();
    for n in 0..doc.PageCount()?.min(5) {
        let page = doc.GetPage(n)?;
        let stream = InMemoryRandomAccessStream::new()?;
        let options = PdfPageRenderOptions::new()?;
        options.SetDestinationWidth(1700)?;
        page.RenderWithOptionsToStreamAsync(&stream, &options)?.join()?;
        out += &recognize(&stream.cast()?)?;
        out.push('\n');
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn reads_office_files() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.docx");
        let mut z = zip::ZipWriter::new(File::create(&p).unwrap());
        z.start_file("word/document.xml", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"<w:document><w:p><w:r><w:instr>NOT THIS</w:instr><w:t>Rent &amp; pow</w:t><w:t>er</w:t></w:r></w:p><w:p><w:t>due &#8364;5</w:t></w:p></w:document>").unwrap();
        z.finish().unwrap();
        assert_eq!(text(&p).unwrap(), "Rent & power due €5");
        std::fs::write(d.path().join("bad.docx"), "not a zip").unwrap();
        assert_eq!(text(&d.path().join("bad.docx")), None);
    }
}
