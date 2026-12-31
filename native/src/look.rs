//! Colours, pictures of things and small pieces that look the same everywhere.
use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::paths::ext;

static LIGHT: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy)]
pub struct Colours {
    pub bg: Rgba,
    pub panel: Rgba,
    pub line: Rgba,
    pub text: Rgba,
    pub soft: Rgba,
    pub hover: Rgba,
    pub sel: Rgba,
    pub accent: Rgba,
    pub warn: Rgba,
}
/// The colours now.
pub fn c() -> Colours {
    let of = |light: u32, dark: u32| rgb(if LIGHT.load(Ordering::Relaxed) { light } else { dark });
    Colours {
        bg: of(0xf6f2ee, 0x000000),
        panel: of(0xffffff, 0x0d0c0b),
        line: of(0xe6ddd5, 0x2b2520),
        text: of(0x1c1714, 0xf6f1ec),
        soft: of(0x6f635a, 0xa89c92),
        hover: of(0xf1e9e2, 0x1e1916),
        sel: of(0xffe0c7, 0x45230a),
        accent: of(0xb04600, 0xff7a1a),
        warn: of(0xb3261e, 0xff6470),
    }
}
/// Changes the colours, also those of text boxes and scroll bars.
pub fn set_light(light: bool, cx: &mut App) {
    use gpui_kit::component::{Theme, ThemeMode};
    LIGHT.store(light, Ordering::Relaxed);
    Theme::change(if light { ThemeMode::Light } else { ThemeMode::Dark }, None, cx);
    let k = c();
    let theme = Theme::global_mut(cx);
    let t = &mut theme.colors;
    t.background = k.panel.into();
    t.foreground = k.text.into();
    t.muted_foreground = k.soft.into();
    t.border = k.line.into();
    t.input = k.line.into();
    t.ring = k.accent.into();
    t.caret = k.accent.into();
    t.primary = k.accent.into();
    t.selection = Hsla::from(k.accent).opacity(0.35);
    t.scrollbar = transparent_black();
    t.scrollbar_thumb = Hsla::from(k.soft).opacity(0.45);
    t.scrollbar_thumb_hover = Hsla::from(k.soft).opacity(0.8);
    Theme::sync_base(cx);
    cx.refresh_windows();
}

pub fn tag_colour(name: &str) -> Rgba {
    rgb(match name {
        "red" => 0xe5484d,
        "orange" => 0xf0752a,
        "yellow" => 0xe2b203,
        "green" => 0x46a758,
        "blue" => 0x3e8ef7,
        _ => 0x9a5cd0,
    })
}

macro_rules! icons {
    ($($n:literal)*) => { &[$((concat!("icons/", $n, ".svg"), include_bytes!(concat!("../res/icons/", $n, ".svg")))),*] };
}
#[rustfmt::skip]
static ICONS: &[(&str, &[u8])] = icons!("folder" "file" "file-text" "file-code" "file-spreadsheet" "image" "film" "music" "archive" "presentation" "app-window" "monitor" "download" "hard-drive" "usb" "network" "disc" "cloud" "smartphone" "arrow-left" "arrow-right" "arrow-up" "arrow-down" "rotate-cw" "folder-plus" "eye" "eye-off" "layout-grid" "list" "columns-2" "columns-3" "rows-3" "info" "search" "x" "plus" "settings" "trash" "house" "pin" "sparkles" "chart-pie" "copy" "circle-plus" "monitor-smartphone" "git-compare-arrows" "folder-open" "check" "undo-2");

/// The icons above, and those the ready-made pieces bring.
pub struct Pictures;
impl AssetSource for Pictures {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match ICONS.iter().find(|i| i.0 == path) {
            Some(i) => Ok(Some(Cow::Borrowed(i.1))),
            None => gpui_kit::assets::Assets.load(path),
        }
    }
    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}

pub fn icon(name: &str, size: f32, colour: Rgba) -> Svg {
    svg().path(SharedString::from(format!("icons/{name}.svg"))).size(px(size)).flex_none().text_color(colour)
}

/// Which icon a file has, and its colour in the dark and in the light.
fn kind(name: &str) -> (&'static str, u32, u32) {
    match ext(name).as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "heic" | "avif" | "ico" | "tif" | "tiff" | "raw" | "cr2" | "nef" | "psd" => ("image", 0x4cc38a, 0x18794e),
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "m4v" => ("film", 0xb197fc, 0x6a3fc4),
        "mp3" | "wav" | "flac" | "m4a" | "ogg" | "opus" | "aac" | "wma" => ("music", 0xf783ac, 0xb8336a),
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "bz2" | "zst" | "iso" | "cab" => ("archive", 0xe2b203, 0x8a6500),
        "xls" | "xlsx" | "csv" | "ods" | "tsv" => ("file-spreadsheet", 0x4cc38a, 0x18794e),
        "ppt" | "pptx" | "odp" | "key" => ("presentation", 0xff9a4d, 0xb04600),
        "txt" | "md" | "pdf" | "doc" | "docx" | "rtf" | "odt" | "log" | "epub" => ("file-text", 0x74b0ff, 0x1f5fb8),
        "js" | "ts" | "tsx" | "jsx" | "rs" | "py" | "java" | "c" | "cpp" | "h" | "cs" | "go" | "rb" | "php" | "html" | "css" | "json" | "xml" | "yml" | "yaml" | "toml" | "sh" | "ps1" | "bat" | "cmd" | "sql" => ("file-code", 0x5bc8d6, 0x0f6d7a),
        "exe" | "msi" | "appx" | "msix" | "lnk" => ("app-window", 0xa89c92, 0x6f635a),
        _ => ("file", 0xa89c92, 0x6f635a),
    }
}
pub fn file_icon(name: &str, dir: bool, size: f32) -> Svg {
    if dir {
        return icon("folder", size, c().accent);
    }
    let (i, dark, light) = kind(name);
    icon(i, size, rgb(if LIGHT.load(Ordering::Relaxed) { light } else { dark }))
}
pub fn place_icon(kind: &str) -> &'static str {
    match kind {
        "desktop" => "monitor",
        "documents" => "file-text",
        "downloads" => "download",
        "pictures" => "image",
        "music" => "music",
        "videos" => "film",
        "disk" => "hard-drive",
        "usb" => "usb",
        "network" => "network",
        "cd" => "disc",
        "cloud" => "cloud",
        "phone" => "smartphone",
        _ => "folder",
    }
}

pub const DISPLAY: &str = "Outfit VynK";

/// Text whose letters arrive one after another. Scripts that join their letters arrive word by word.
pub fn letters(text: &str, size: f32) -> Div {
    let whole = !text.chars().all(|x| (x as u32) < 0x590);
    let parts: Vec<String> = if whole { text.split_inclusive(' ').map(str::to_string).collect() } else { text.chars().map(String::from).collect() };
    div().flex().font_family(DISPLAY).text_size(px(size)).children(parts.into_iter().enumerate().map(|(i, p)| {
        // a space on its own would have no width
        let p = if p == " " { "\u{a0}".into() } else { p };
        let id = SharedString::from(format!("{text}/{i}"));
        let (wait, all) = (i as f32 * 18.0, 260.0 + i as f32 * 18.0);
        div().child(p).with_animation(id, Animation::new(Duration::from_millis(all as u64)), move |d, at| {
            let now = ((at * all - wait) / 260.0).clamp(0.0, 1.0);
            let out = 1.0 - (1.0 - now).powi(3);
            d.opacity(out).mt(px((1.0 - out) * 5.0))
        })
    }))
}

/// A hint for the pointer.
pub struct Hint(SharedString);
impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let k = c();
        div().pl(px(12.)).pt(px(16.)).child(div().max_w(px(460.)).px_2().py_1().rounded(px(6.)).bg(k.bg).border_1().border_color(k.line).text_color(k.text).text_size(px(12.)).child(self.0.clone()))
    }
}
pub fn hint(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Hint(text.clone())).into()
}
