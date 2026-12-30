//! Understands what is typed in the search box: plain words, and things like "pdfs from last month" or "videos over 1 gb".

use chrono::{Datelike, Duration, Local, NaiveDate, TimeZone};

use crate::entry::Entry;

pub const IMAGES: &[&str] = &["png", "jpg", "jpeg", "jfif", "gif", "webp", "bmp", "tif", "tiff", "heic", "heif", "avif", "svg"];
const VIDEOS: &[&str] = &["mp4", "mkv", "mov", "avi", "wmv", "webm", "m4v"];
const MUSIC: &[&str] = &["mp3", "wav", "flac", "m4a", "ogg", "opus", "aac", "wma"];
const DOCS: &[&str] = &["pdf", "doc", "docx", "odt", "rtf", "txt", "md", "xls", "xlsx", "ods", "csv", "ppt", "pptx", "odp"];
const SHEETS: &[&str] = &["xls", "xlsx", "ods", "csv"];
const SLIDES: &[&str] = &["ppt", "pptx", "odp"];
const WORD: &[&str] = &["doc", "docx", "odt", "rtf"];
const ZIPS: &[&str] = &["zip", "rar", "7z", "gz", "tar"];
const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
/// Words that say nothing about the file once the rest has been understood.
const FILLER: &[&str] = &["a", "an", "the", "my", "of", "from", "in", "on", "for", "with", "about", "all", "and", "to", "me", "find", "show", "files", "file", "that", "were", "was", "is"];

#[derive(Debug, Clone, Default)]
pub struct Ask {
    pub text: String,
    whole: String,
    all: Vec<String>,
    /// What is left to look for once kinds, dates and sizes are taken out.
    pub words: Vec<String>,
    kind: Option<(&'static str, &'static [&'static str])>,
    /// Changed between these, in milliseconds since 1970: from the first, up to but without the second.
    pub dates: Option<(i64, i64)>,
    /// A month is also what a document may be about: "bill from march" may have been saved in April.
    pub month: Option<&'static str>,
    size: Option<(bool, u64)>,
    understood: bool,
}

fn ms(d: NaiveDate) -> i64 {
    let midnight = d.and_hms_opt(0, 0, 0).unwrap_or_default();
    Local.from_local_datetime(&midnight).earliest().map_or(midnight.and_utc().timestamp_millis(), |t| t.timestamp_millis())
}

fn month_start(year: i32, month0: i32) -> NaiveDate {
    let (y, m) = (year + month0.div_euclid(12), month0.rem_euclid(12));
    NaiveDate::from_ymd_opt(y, m as u32 + 1, 1).unwrap_or_default()
}

fn kind_of(w: &str) -> Option<(&'static str, &'static [&'static str])> {
    Some(match w {
        "photo" | "photos" | "picture" | "pictures" | "image" | "images" | "screenshot" | "screenshots" => ("Pictures", IMAGES),
        "video" | "videos" | "movie" | "movies" => ("Videos", VIDEOS),
        "song" | "songs" | "music" | "audio" => ("Music", MUSIC),
        "document" | "documents" | "docs" => ("Documents", DOCS),
        "pdf" | "pdfs" => ("PDFs", &["pdf"]),
        "spreadsheet" | "spreadsheets" | "excel" => ("Spreadsheets", SHEETS),
        "presentation" | "presentations" | "powerpoint" | "slides" => ("Presentations", SLIDES),
        "word" => ("Word documents", WORD),
        "zip" | "zips" | "archives" => ("Archives", ZIPS),
        _ => return None,
    })
}

impl Ask {
    pub fn new(text: &str) -> Option<Self> {
        Self::on(text, Local::now().date_naive())
    }

    pub fn on(text: &str, today: NaiveDate) -> Option<Self> {
        let whole = text.trim().to_lowercase();
        let all: Vec<String> = whole.split_whitespace().map(String::from).collect();
        if all.is_empty() {
            return None;
        }
        let mut a = Self { text: text.trim().into(), whole, all, ..Default::default() };
        a.read(today);
        Some(a)
    }

    fn read(&mut self, today: NaiveDate) {
        let w: Vec<&str> = self.all.iter().map(|w| w.trim_matches(|c: char| ",.?!\"".contains(c))).collect();
        let (mut rest, mut kind, mut dates, mut month, mut size) = (Vec::new(), None, None, None, None);
        let days = |from: NaiveDate, to: NaiveDate| Some((ms(from), ms(to)));
        let tomorrow = today + Duration::days(1);
        let (y, m0) = (today.year(), today.month0() as i32);
        let monday = today - Duration::days(today.weekday().num_days_from_monday() as i64);
        let mut i = 0;
        while i < w.len() {
            let next = w.get(i + 1).copied().unwrap_or("");
            let mut used = 1;
            let month_at = MONTHS.iter().position(|m| w[i] == *m || (w[i].len() == 3 && m.starts_with(w[i])));
            let led = i > 0 && ["from", "in", "during", "of", "for"].contains(&w[i - 1]);
            let year = |s: &str| s.parse::<i32>().ok().filter(|y| (1990..=2100).contains(y));
            match (w[i], next) {
                ("today", _) => dates = days(today, tomorrow),
                ("yesterday", _) => dates = days(today - Duration::days(1), today),
                ("this", "week") => (dates, used) = (days(monday, tomorrow), 2),
                ("last", "week") => (dates, used) = (days(monday - Duration::days(7), monday), 2),
                ("this", "month") => (dates, used) = (days(month_start(y, m0), tomorrow), 2),
                ("last", "month") => (dates, used) = (days(month_start(y, m0 - 1), month_start(y, m0)), 2),
                ("this", "year") => (dates, used) = (days(month_start(y, 0), tomorrow), 2),
                ("last", "year") => (dates, used) = (days(month_start(y - 1, 0), month_start(y, 0)), 2),
                _ if month_at.is_some() && (led || year(next).is_some()) => {
                    let at = month_at.unwrap_or(0);
                    // without a year, the latest one that has begun
                    let of = year(next).inspect(|_| used = 2).unwrap_or(if at as i32 > m0 { y - 1 } else { y });
                    dates = days(month_start(of, at as i32), month_start(of, at as i32 + 1));
                    month = Some(MONTHS[at]);
                }
                (n, _) if led && year(n).is_some() => dates = year(n).and_then(|y| days(month_start(y, 0), month_start(y + 1, 0))),
                ("over" | "above" | "bigger" | "larger" | "under" | "below" | "smaller", _) => {
                    let than = usize::from(next == "than");
                    let joined: String = w[i + 1 + than..].iter().take(2).copied().collect();
                    match bytes(&joined).map(|b| (b, 2)).or_else(|| w.get(i + 1 + than).and_then(|s| bytes(s)).map(|b| (b, 1))) {
                        Some((b, n)) => {
                            // "500 mb" is two words, "500mb files" only one
                            let n = if w.get(i + 1 + than).is_some_and(|s| bytes(s).is_some()) { 1 } else { n };
                            size = Some((!["under", "below", "smaller"].contains(&w[i]), b));
                            used = 1 + than + n;
                        }
                        None => rest.push(w[i]),
                    }
                }
                _ => match kind_of(w[i]).filter(|_| kind.is_none()) {
                    Some(k) => kind = Some(k),
                    None => rest.push(w[i]),
                },
            }
            i += used;
        }
        // one word alone is just a name: "photos" means a folder of that name
        self.understood = w.len() > 1 && (kind.is_some() || dates.is_some() || size.is_some());
        if self.understood {
            (self.kind, self.dates, self.month, self.size) = (kind, dates, month, size);
        }
        let from = if self.understood { &rest } else { &w };
        self.words = from.iter().filter(|w| !w.is_empty() && !FILLER.contains(w)).map(|w| w.to_string()).collect();
        if self.words.is_empty() && !self.understood {
            self.words = self.all.clone();
        }
    }

    /// Only a kind, a date or a size: anything on the PC could match, so only the user's own folders are searched.
    pub fn broad(&self) -> bool {
        self.understood && self.words.is_empty()
    }

    /// Whether kind and size fit, leaving the date aside.
    pub fn fits(&self, e: &Entry) -> bool {
        let ext = e.ext().to_ascii_lowercase();
        self.kind.is_none_or(|(_, list)| list.contains(&ext.as_str()))
            && self.size.is_none_or(|(over, b)| if over { e.size >= b } else { e.size <= b })
            && (!self.understood || !e.is_dir())
    }

    pub fn in_dates(&self, modified: i64) -> bool {
        self.dates.is_none_or(|(a, b)| (a..b).contains(&modified))
    }

    /// How well the name matches: 0 is exactly the text, 1 starts with it, 2 holds all its words, 3 fits what was understood.
    pub fn rank(&self, e: &Entry) -> Option<u8> {
        let name = e.name.to_lowercase();
        if self.all.iter().all(|w| name.contains(w.as_str())) {
            let stem = name.rsplit_once('.').map_or(name.as_str(), |(stem, _)| stem);
            return Some(if name == self.whole || stem == self.whole {
                0
            } else if name.starts_with(&self.whole) {
                1
            } else {
                2
            });
        }
        let dated = || self.in_dates(e.modified) || self.month.is_some_and(|m| name.contains(m));
        (self.understood && self.words.iter().all(|w| name.contains(w.as_str())) && self.fits(e) && dated()).then_some(3)
    }

    /// What was understood, to show; empty for plain words.
    pub fn explain(&self) -> String {
        if !self.understood {
            return String::new();
        }
        let mut out = vec![self.kind.map_or("Files", |k| k.0).to_string()];
        if !self.words.is_empty() {
            out.push(format!("about “{}”", self.words.join(" ")));
        }
        if let Some((a, b)) = self.dates {
            let day = |t: i64| Local.timestamp_millis_opt(t).earliest().map(|d| d.format("%-d %b %Y").to_string()).unwrap_or_default();
            let (first, last) = (day(a), day(b - 1));
            out.push(if first == last { format!("changed on {first}") } else { format!("changed {first} to {last}") });
            if let Some(m) = self.month {
                out.push(format!("or mentioning {}{}", m[..1].to_uppercase(), &m[1..]));
            }
        }
        if let Some((over, b)) = self.size {
            let (n, unit) = if b >= 1 << 30 { (b as f64 / (1u64 << 30) as f64, "GB") } else { (b as f64 / (1 << 20) as f64, "MB") };
            out.push(format!("{} {} {unit}", if over { "over" } else { "under" }, (n * 100.0).round() / 100.0));
        }
        out.join(", ")
    }
}

/// "500mb", "1.5gb"
fn bytes(s: &str) -> Option<u64> {
    let at = s.find(|c: char| c.is_ascii_alphabetic())?;
    let unit = match &s[at..] {
        "kb" => 1u64 << 10,
        "mb" => 1 << 20,
        "gb" => 1 << 30,
        _ => return None,
    };
    s[..at].parse::<f64>().ok().filter(|n| *n >= 0.0).map(|n| (n * unit as f64) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, size: u64, y: i32, m: u32, d: u32) -> Entry {
        let modified = ms(NaiveDate::from_ymd_opt(y, m, d).unwrap()) + 3_600_000;
        Entry { id: 0, name: name.into(), raw: None, size, modified, attrs: 0, folder: None, rank: 0, note: None }
    }
    fn ask(t: &str) -> Ask {
        Ask::on(t, NaiveDate::from_ymd_opt(2026, 12, 29).unwrap()).unwrap()
    }

    #[test]
    fn plain_names() {
        let q = ask(" Bleach ");
        let rank = |n: &str| q.rank(&file(n, 0, 2026, 1, 1));
        assert_eq!(["bleach", "BLEACH.mkv", "Bleach S01", "my bleach", "other"].map(rank), [Some(0), Some(0), Some(1), Some(2), None]);
        assert_eq!(ask("bill march").rank(&file("March electricity bill.pdf", 0, 2026, 1, 1)), Some(2));
        assert!(Ask::new("  ").is_none());
        assert!(ask("photos").explain().is_empty(), "one word is a name");
        assert_eq!(ask("the").words, ["the"]);
        assert_eq!(ask("may report").words, ["may", "report"], "a month needs a lead word");
    }

    #[test]
    fn kinds_dates_and_sizes() {
        let q = ask("pdfs from last month");
        assert!(q.broad());
        assert_eq!(q.rank(&file("x.pdf", 1, 2026, 11, 30)), Some(3));
        assert_eq!(q.rank(&file("x.pdf", 1, 2026, 12, 1)), None);
        assert_eq!(q.rank(&file("x.txt", 1, 2026, 11, 30)), None);
        let q = ask("electricity bill from march");
        assert_eq!((q.words.join(" ").as_str(), q.month), ("electricity bill", Some("march")));
        assert!(q.in_dates(file("a", 0, 2026, 3, 31).modified) && !q.in_dates(file("a", 0, 2026, 4, 1).modified));
        let q = ask("videos bigger than 1.5 gb");
        assert_eq!((q.rank(&file("a.mp4", 2 << 30, 2020, 1, 1)), q.rank(&file("a.mp4", 1 << 30, 2020, 1, 1))), (Some(3), None));
        assert_eq!(ask("holiday photos over 5mb").words, ["holiday"]);
        assert_eq!(ask("holiday photos over 5mb beach").words, ["holiday", "beach"]);
        assert_eq!(ask("over the moon").words, ["over", "moon"]);
        assert!(ask("notes from december 2025").in_dates(file("a", 0, 2025, 12, 5).modified));
        assert_eq!(ask("pdfs from last month").explain(), "PDFs, changed 1 Nov 2026 to 30 Nov 2026");
    }
}
