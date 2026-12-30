//! Which sort of file an ending belongs to, in words anyone knows.

/// In the order they are drawn. The last one is for everything else.
pub const KINDS: [&str; 9] = ["video", "picture", "music", "document", "archive", "code", "data", "app", "other"];
pub const OTHER: usize = KINDS.len() - 1;

const ENDINGS: [&str; OTHER] = [
    "mp4 mkv mov avi webm wmv m4v mpg mpeg flv 3gp vob m2ts mts",
    "png jpg jpeg jfif gif webp bmp svg heic heif avif ico tif tiff raw cr2 cr3 nef arw dng psd ai xcf",
    "mp3 wav flac m4a ogg opus aac wma aiff mid midi",
    "pdf doc docx docm odt rtf txt md tex epub mobi xls xlsx xlsm ods csv tsv ppt pptx odp key one pst ost eml msg",
    "zip 7z rar tar gz tgz xz bz2 zst iso img cab vhd vhdx vmdk wim esd jar",
    "js mjs cjs ts tsx jsx rs py pyc ipynb java class c cc cpp h hpp cs go rb php html htm css scss json xml yml yaml toml sh ps1 bat cmd sql map rlib rmeta pdb o obj lib a",
    "dat bin db sqlite sqlite3 db-wal pak wad vpk ucas utoc uasset assets bundle ress cache idx pack log etl evtx onnx gguf safetensors pt ttf otf ttc woff woff2",
    "exe dll sys msi msp msix appx msixbundle appxbundle ocx drv mui winmd pyd so node efi apk cat manifest lnk",
];

/// The ending of a name in small letters; empty when it has none worth telling.
pub fn ending(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, e)) if !stem.is_empty() && !e.is_empty() && e.len() <= 12 && e.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') => e.to_ascii_lowercase(),
        _ => String::new(),
    }
}

pub fn kind(ending: &str) -> usize {
    ENDINGS.iter().position(|l| l.split(' ').any(|e| e == ending)).unwrap_or(OTHER)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_endings() {
        let k = |n: &str| KINDS[kind(&ending(n))];
        assert_eq!((k("a.MP4"), k("b.tar.gz"), k("pagefile.sys"), k("bill.pdf")), ("video", "archive", "app", "document"));
        assert_eq!((k("README"), k(".gitignore"), k("a."), k("a.b c")), ("other", "other", "other", "other"));
        let mut all: Vec<&str> = ENDINGS.iter().flat_map(|l| l.split(' ')).collect();
        let n = all.len();
        all.sort();
        all.dedup();
        assert_eq!(n, all.len(), "an ending belongs to one kind only");
    }
}
