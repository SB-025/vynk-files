//! Pages of a PDF as pictures, drawn by Windows itself.
use std::path::Path;

use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows::core::Result;

pub struct Pdf {
    doc: PdfDocument,
    /// Width and height of each page.
    pub pages: Vec<(f32, f32)>,
}

impl Pdf {
    pub fn open(path: &Path) -> std::result::Result<Self, String> {
        let read = || -> Result<Self> {
            let doc = PdfDocument::LoadFromFileAsync(&crate::extract::stored(path)?)?.join()?;
            let mut pages = Vec::new();
            for n in 0..doc.PageCount()? {
                let s = doc.GetPage(n)?.Size()?;
                pages.push((s.Width, s.Height));
            }
            Ok(Self { doc, pages })
        };
        read().map_err(|e| e.message())
    }
    /// A page as a PNG, this many points wide.
    pub fn page(&self, n: usize, width: u32) -> std::result::Result<Vec<u8>, String> {
        let draw = || -> Result<Vec<u8>> {
            let stream = InMemoryRandomAccessStream::new()?;
            let options = PdfPageRenderOptions::new()?;
            options.SetDestinationWidth(width)?;
            self.doc.GetPage(n as u32)?.RenderWithOptionsToStreamAsync(&stream, &options)?.join()?;
            let size = stream.Size()? as u32;
            let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
            reader.LoadAsync(size)?.join()?;
            let mut out = vec![0; size as usize];
            reader.ReadBytes(&mut out)?;
            Ok(out)
        };
        draw().map_err(|e| e.message())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn draws_a_page() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.pdf");
        // with the table at the end that says where each part begins
        let (mut out, mut at) = (String::from("%PDF-1.4\n"), Vec::new());
        for (n, part) in ["<</Type/Catalog/Pages 2 0 R>>", "<</Type/Pages/Kids[3 0 R]/Count 1>>", "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]>>"].iter().enumerate() {
            at.push(out.len());
            out += &format!("{} 0 obj\n{part}\nendobj\n", n + 1);
        }
        let table = out.len();
        out += "xref\n0 4\n0000000000 65535 f \n";
        at.iter().for_each(|a| out += &format!("{a:010} 00000 n \n"));
        out += &format!("trailer\n<</Size 4/Root 1 0 R>>\nstartxref\n{table}\n%%EOF\n");
        std::fs::write(&p, out).unwrap();
        let f = Pdf::open(&p).unwrap();
        assert_eq!(f.pages.len(), 1);
        assert!(f.pages[0].0 > f.pages[0].1);
        assert!(f.page(0, 400).unwrap().starts_with(b"\x89PNG"));
        assert!(Pdf::open(&d.path().join("none.pdf")).is_err());
    }
}
