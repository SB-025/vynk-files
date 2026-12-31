//! Colours, pictures of things and small pieces that look the same everywhere.
use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::paths::ext;

static LIGHT: AtomicBool = AtomicBool::new(false);
/// Whether headings move when they appear.
pub static MOVES: AtomicBool = AtomicBool::new(true);

/// The colour that a kind of file has in the pictures of what takes up space.
pub fn kind_colour(kind: &str) -> Rgba {
    let (light, dark) = match kind {
        "video" => (0x257de0, 0x338ced),
        "picture" => (0xf47230, 0xe76624),
        "music" => (0x00b894, 0x00a888),
        "document" => (0xf2a600, 0xd28e05),
        "archive" => (0xee7fac, 0xe24d8b),
        "code" => (0x008a17, 0x0aac23),
        "data" => (0x6a4ce2, 0x9887ef),
        "app" => (0xec4647, 0xeb6263),
        _ => (0x8a9696, 0x75838a),
    };
    rgb(if is_light() { light } else { dark })
}
/// What can be read on that colour.
pub fn on_kind(kind: &str) -> Rgba {
    if is_light() && matches!(kind, "data" | "code") { rgb(0xffffff) } else { rgb(0) }
}
pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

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
static ICONS: &[(&str, &[u8])] = icons!("folder" "file" "file-text" "file-code" "file-spreadsheet" "image" "film" "music" "archive" "presentation" "app-window" "monitor" "download" "hard-drive" "usb" "network" "disc" "cloud" "smartphone" "arrow-left" "arrow-right" "arrow-up" "arrow-down" "rotate-cw" "folder-plus" "eye" "eye-off" "layout-grid" "list" "columns-2" "columns-3" "rows-3" "info" "search" "x" "plus" "settings" "trash" "house" "pin" "sparkles" "chart-pie" "copy" "circle-plus" "monitor-smartphone" "git-compare-arrows" "folder-open" "check" "undo-2" "arrow-down-wide-narrow" "send" "chevron-down" "wand-sparkles" "list-filter" "pause" "play" "redo-2" "star" "ellipsis" "chevron-right");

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

/// Whether animation effects are on in Windows.
fn windows_moves() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
    let mut on = windows::core::BOOL(1);
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    on.as_bool()
}
/// The bar at the top of a window belongs to Windows; it gets the same light or dark.
pub fn title_bar(window: isize) {
    use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    let dark = windows::core::BOOL::from(!is_light());
    let _ = unsafe { DwmSetWindowAttribute(windows::Win32::Foundation::HWND(window as *mut _), DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), 4) };
}

/// Text whose letters arrive one after another. Scripts that join their letters arrive word by word.
/// A text as it is drawn. The text engine takes every line for one from left to right, which puts
/// full stops and Latin names on the wrong side of a line from right to left; the marks say so.
pub fn face(text: impl Into<SharedString>) -> SharedString {
    let text = text.into();
    if crate::words::rtl() { format!("\u{202b}{text}\u{202c}").into() } else { text }
}
/// Cuts a text that runs from right to left into its words, keeping runs of Latin ones together and in their order.
fn chunks(text: &str) -> Vec<String> {
    let latin = |w: &str| w.chars().any(|c| c.is_alphabetic() && (c as u32) < 0x590);
    let words: Vec<&str> = text.split(' ').filter(|w| !w.is_empty()).collect();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < words.len() {
        let mut to = i + 1;
        if latin(words[i]) {
            // "Windows + E" is one run
            while let Some(more) = words[to..].iter().take(2).position(|w| latin(w)).filter(|n| words[to..to + n].iter().all(|w| !w.chars().any(char::is_alphanumeric))) {
                to += more + 1;
            }
            out.push(words[i..to].join(" "));
        } else {
            out.push(words[i].to_string());
        }
        i = to;
    }
    out
}
/// A text of several lines. Those from right to left are laid out word by word: a line that is only
/// broken where it is full would begin with the end of the sentence.
pub fn flow(text: &str) -> Div {
    if !crate::words::rtl() {
        return div().child(face(text.to_string()));
    }
    div().flex().flex_col().children(text.split('\n').map(|line| div().flex().flex_row_reverse().flex_wrap().gap_x(px(4.)).children(chunks(line).into_iter().map(|w| div().max_w_full().child(face(w))))))
}
/// For numbers, which stand at the end of a line.
pub fn far(d: Div) -> Div {
    if crate::words::rtl() { d.text_left() } else { d.text_right() }
}

pub fn letters(text: &str, size: f32) -> Div {
    let rtl = crate::words::rtl();
    if !MOVES.load(Ordering::Relaxed) || !windows_moves() {
        return div().font_family(DISPLAY).text_size(px(size)).child(face(text.to_string()));
    }
    let whole = !text.chars().all(|x| (x as u32) < 0x590);
    let parts: Vec<String> = if rtl { chunks(text).into_iter().map(|w| face(format!("\u{a0}{w}")).to_string()).collect() } else if whole { text.split_inclusive(' ').map(str::to_string).collect() } else { text.chars().map(String::from).collect() };
    div().flex().when(rtl, |d| d.flex_row_reverse()).font_family(DISPLAY).text_size(px(size)).children(parts.into_iter().enumerate().map(|(i, p)| {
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
        div().pl(px(12.)).pt(px(16.)).child(div().max_w(px(460.)).px_2().py_1().rounded(px(6.)).bg(k.bg).border_1().border_color(k.line).text_color(k.text).text_size(px(12.)).child(flow(&self.0)))
    }
}
pub fn hint(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Hint(text.clone())).into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn latin_words_stay_together() {
        assert_eq!(super::chunks("ومفتاح Windows + E هنا بدل. افتح VynK Files."), ["ومفتاح", "Windows + E", "هنا", "بدل.", "افتح", "VynK Files."]);
        assert_eq!(super::chunks("أكبر من 500 MB"), ["أكبر", "من", "500", "MB"]);
    }
}
