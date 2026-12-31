//! Texts in the user's language, found by the English text: `app/languages`.
use std::collections::HashMap;
use std::sync::RwLock;

use icu_plurals::{PluralCategory, PluralRules};
use windows::Win32::Globalization::{GetDateFormatEx, GetLocaleInfoEx, GetNumberFormatEx, GetTimeFormatEx, GetUserDefaultUILanguage, LCIDToLocaleName, LOCALE_SDECIMAL, DATE_SHORTDATE, TIME_NOSECONDS};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::core::{HSTRING, PCWSTR};

include!(concat!(env!("OUT_DIR"), "/languages.rs"));

struct Words {
    language: String,
    /// For dates and numbers; empty is Windows' own.
    locale: HSTRING,
    words: HashMap<String, String>,
    rules: Option<PluralRules>,
    forms: Vec<PluralCategory>,
}
static WORDS: RwLock<Option<&'static Words>> = RwLock::new(None);

/// The language that fits what Windows says, such as "es-MX" or "zh-TW".
fn fitting(tag: &str) -> String {
    let mut parts = tag.split('-');
    let base = parts.next().unwrap_or("en");
    let rest: Vec<&str> = parts.collect();
    let last = rest.last().copied().unwrap_or("");
    match base {
        "zh" if !rest.contains(&"Hans") && rest.iter().any(|r| ["Hant", "TW", "HK", "MO"].contains(r)) => "zh-Hant".into(),
        "es" if !["", "ES", "GQ"].contains(&last) => "es-419".into(),
        "pt" if !["", "BR"].contains(&last) => "pt-PT".into(),
        "no" | "nn" => "nb".into(),
        "tl" => "fil".into(),
        _ if FILES.iter().any(|f| f.0 == tag) => tag.into(),
        _ => base.into(),
    }
}

/// Before anything is drawn. An empty choice is the language of Windows.
pub fn start(chosen: &str) {
    let mut buf = [0u16; 85];
    let n = unsafe { LCIDToLocaleName(u32::from(GetUserDefaultUILanguage()), Some(&mut buf), 0) }.max(1) as usize;
    let own = fitting(&String::from_utf16_lossy(&buf[..n - 1]));
    let known = |l: &str| l == "en" || FILES.iter().any(|f| f.0 == l);
    let language = [chosen, &own].into_iter().find(|l| !l.is_empty() && known(l)).unwrap_or("en").to_string();
    let words = FILES.iter().find(|f| f.0 == language).and_then(|f| serde_json::from_str(f.1).ok()).unwrap_or_default();
    let rules = language.parse::<icu_locale_core::Locale>().ok().and_then(|l| PluralRules::try_new(l.into(), Default::default()).ok());
    use PluralCategory::{Few, Many, One, Other, Two, Zero};
    let forms = rules.as_ref().map(|r| { let has: Vec<_> = r.categories().collect(); [Zero, One, Two, Few, Many, Other].into_iter().filter(|c| has.contains(c)).collect() }).unwrap_or_default();
    // Arabic alone means Saudi Arabia to Windows, with its own calendar
    let locale = if language == own { HSTRING::new() } else { HSTRING::from(if language == "ar" { "ar-AE" } else { &language }) };
    set(Words { language, locale, words, rules, forms });
}

/// The one before stays in memory: a language is not changed often.
fn set(w: Words) -> &'static Words {
    let w: &'static Words = Box::leak(Box::new(w));
    *WORDS.write().unwrap_or_else(|e| e.into_inner()) = Some(w);
    w
}
fn all() -> &'static Words {
    let now = *WORDS.read().unwrap_or_else(|e| e.into_inner());
    now.unwrap_or_else(|| set(Words { language: "en".into(), locale: HSTRING::new(), words: HashMap::new(), rules: None, forms: Vec::new() }))
}

#[rustfmt::skip]
const NAMES: &[(&str, &str)] = &[
    ("en", "English"), ("en-US", "English (United States)"), ("af", "Afrikaans"), ("ar", "العربية"), ("be", "Беларуская"), ("bg", "Български"), ("ca", "Català"), ("cs", "Čeština"), ("da", "Dansk"), ("de", "Deutsch"), ("el", "Ελληνικά"),
    ("es", "Español"), ("es-419", "Español (Latinoamérica)"), ("fa", "فارسی"), ("fi", "Suomi"), ("fil", "Filipino"), ("fr", "Français"), ("he", "עברית"), ("hi", "हिन्दी"), ("hr", "Hrvatski"), ("hu", "Magyar"), ("hy", "Հայերեն"), ("id", "Bahasa Indonesia"),
    ("it", "Italiano"), ("ja", "日本語"), ("ka", "ქართული"), ("km", "ខ្មែរ"), ("ko", "한국어"), ("lt", "Lietuvių"), ("lv", "Latviešu"), ("ms", "Bahasa Melayu"), ("nb", "Norsk bokmål"), ("nl", "Nederlands"), ("pl", "Polski"), ("pt", "Português (Brasil)"), ("pt-PT", "Português (Portugal)"),
    ("ro", "Română"), ("ru", "Русский"), ("sk", "Slovenčina"), ("sq", "Shqip"), ("sr", "Српски"), ("sv", "Svenska"), ("ta", "தமிழ்"), ("th", "ไทย"), ("tr", "Türkçe"), ("uk", "Українська"), ("vi", "Tiếng Việt"), ("zh", "简体中文"), ("zh-Hant", "繁體中文"),
];
/// Those that are translated, each with its own name.
pub fn languages() -> impl Iterator<Item = (&'static str, &'static str)> {
    NAMES.iter().copied().filter(|(l, _)| *l == "en" || FILES.iter().any(|f| f.0 == *l))
}

pub fn rtl() -> bool {
    ["ar", "fa", "he"].contains(&all().language.as_str())
}

pub fn t(text: &str) -> String {
    let w = all();
    w.words.get(text).cloned().unwrap_or_else(|| {
        if cfg!(feature = "driver") && !w.language.starts_with("en") {
            eprintln!("error: not in {}: {text}", w.language); // the tests look for it
        }
        text.to_string()
    })
}

fn fill(text: &str, parts: &[&str]) -> String {
    parts.iter().enumerate().fold(text.to_string(), |s, (i, p)| s.replace(&format!("{{{i}}}"), p))
}

/// The same with {0}, {1}… filled in.
pub fn tf(text: &str, parts: &[&str]) -> String {
    fill(&t(text), parts)
}

/// For a number of things. A translation has all forms its language needs, with | between them.
pub fn tn(n: usize, one: &str, many: &str) -> String {
    let w = all();
    let text = match w.words.get(many) {
        Some(all) => {
            let forms: Vec<&str> = all.split('|').collect();
            let at = w.rules.as_ref().and_then(|r| { let c = r.category_for(n); w.forms.iter().position(|f| *f == c) });
            at.and_then(|i| forms.get(i)).or(forms.last()).copied().unwrap_or(many)
        }
        None if n == 1 => one,
        None => many,
    };
    fill(text, &[&count(n)])
}

/// Matches a text against one with gaps, such as "Moved {0} back.", and returns what is in them.
fn gaps<'a>(shape: &str, text: &'a str) -> Option<Vec<&'a str>> {
    let mut parts = Vec::new();
    let mut pieces = shape.split('{');
    let mut rest = text.strip_prefix(pieces.next()?)?;
    let pieces: Vec<&str> = pieces.collect();
    for (i, p) in pieces.iter().enumerate() {
        let (n, after) = p.split_once('}')?;
        let n: usize = n.parse().ok()?;
        let end = if i + 1 == pieces.len() { rest.len().checked_sub(after.len()).filter(|&e| rest.is_char_boundary(e) && rest[e..] == *after)? } else { rest.find(after).filter(|_| !after.is_empty())? };
        if end == 0 {
            return None;
        }
        if parts.len() <= n {
            parts.resize(n + 1, "");
        }
        parts[n] = &rest[..end];
        rest = &rest[end + after.len()..];
    }
    (!parts.is_empty()).then_some(parts)
}

/// What the engine says, which is always English: found by its shape.
pub fn told(text: &str) -> String {
    let w = all();
    if let Some(x) = w.words.get(text) {
        return x.clone();
    }
    if w.language.starts_with("en") {
        return text.into();
    }
    let number = |t: &str| t.strip_suffix(" items").or(t.strip_suffix(" item")).and_then(|n| n.parse::<usize>().ok());
    if let Some(n) = number(text) {
        return items(n);
    }
    let mut shapes: Vec<(&String, &String)> = w.words.iter().filter(|(k, _)| k.contains("{0}") && k.split(['{', '}']).step_by(2).any(|p| p.trim().len() > 2)).collect();
    shapes.sort_by_key(|(k, _)| std::cmp::Reverse(k.len())); // the longest says the most
    for (k, v) in shapes {
        if let Some(g) = gaps(k, text) {
            let g: Vec<String> = g.into_iter().map(|p| if number(p).is_some() || p.ends_with('.') { told(p) } else { p.into() }).collect();
            return fill(v.split('|').next_back().unwrap_or(v), &g.iter().map(String::as_str).collect::<Vec<_>>());
        }
    }
    text.into()
}

pub fn count(n: usize) -> String {
    let locale = PCWSTR(all().locale.as_ptr());
    let (mut buf, mut sign) = ([0u16; 64], [0u16; 8]);
    let (len, sign_len) = unsafe { (GetNumberFormatEx(locale, 0, &HSTRING::from(n.to_string()), None, Some(&mut buf)), GetLocaleInfoEx(locale, LOCALE_SDECIMAL, Some(&mut sign))) };
    let text = |b: &[u16], len: i32| String::from_utf16_lossy(&b[..(len.max(1) - 1) as usize]);
    let (s, sign) = (text(&buf, len), text(&sign, sign_len));
    if s.is_empty() || sign.is_empty() {
        return n.to_string();
    }
    // Windows adds decimals, after a sign that differs: in Persian it is a stroke
    s.rsplit_once(&sign).map_or(s.clone(), |(whole, _)| whole.into())
}

pub fn items(n: usize) -> String {
    tn(n, "{0} item", "{0} items")
}

pub fn size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let (mut v, mut u) = (bytes as f64 / 1024.0, 0);
    while v >= 999.5 && u < 4 {
        v /= 1024.0;
        u += 1;
    }
    let unit = ["KB", "MB", "GB", "TB", "PB"][u];
    if v < 10.0 { format!("{v:.1} {unit}") } else { format!("{v:.0} {unit}") }
}

/// Some files carry no date at all, which Windows stores as the year 1601.
pub fn when(ms: i64) -> String {
    if ms < -11_000_000_000_000 {
        return String::new();
    }
    let ticks = ((ms + 11_644_473_600_000).max(0) as u64) * 10_000;
    let f = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let locale = PCWSTR(all().locale.as_ptr());
    let (mut d, mut h) = ([0u16; 80], [0u16; 80]);
    unsafe {
        if FileTimeToSystemTime(&f, &mut utc).is_err() || SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err() {
            return String::new();
        }
        let a = GetDateFormatEx(locale, DATE_SHORTDATE, Some(&local), None, Some(&mut d), PCWSTR::null()).max(1) as usize;
        let b = GetTimeFormatEx(locale, TIME_NOSECONDS, Some(&local), None, Some(&mut h)).max(1) as usize;
        format!("{} {}", String::from_utf16_lossy(&d[..a - 1]), String::from_utf16_lossy(&h[..b - 1]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speaks_german() {
        start("de");
        assert_eq!(items(1), "1 Element");
        assert_eq!(items(1234), "1.234 Elemente");
        assert_eq!(told("Restored 2 items."), "Wiederhergestellt: 2 Elemente.");
        assert_eq!(told("There's nothing to undo."), "Es gibt nichts rückgängig zu machen.");
        assert!(told("\"a.txt\" already exists in this folder.").contains("\"a.txt\""));
        assert_eq!(told("Something else entirely"), "Something else entirely");
        assert_eq!(size(1536), "1.5 KB");
        assert_eq!(gaps("{0} of {1} undone. {2}", "1 of 3 undone. Why."), Some(vec!["1", "3", "Why."]));
        assert_eq!([fitting("es-MX"), fitting("zh-TW"), fitting("pt-PT"), fitting("en-IN"), fitting("zh-CN")], ["es-419", "zh-Hant", "pt-PT", "en", "zh"]);
        for (l, f) in FILES {
            assert!(serde_json::from_str::<HashMap<String, String>>(f).is_ok(), "{l}");
        }
    }
}
