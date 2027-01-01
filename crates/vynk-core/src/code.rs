//! Finds the parts of a program text, a settings file or a page that get a colour in the preview.
//! It knows words, texts, numbers and comments, not the language itself: good for reading, and quick.
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Part {
    Comment,
    Text,
    Number,
    Word,
    Name,
}
use Part::*;
pub type Line = Vec<(Range<usize>, Part)>;

/// Longer lines stay without colours: such files are made for machines.
const LONGEST: usize = 4000;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Code,
    /// `name: value` and `name = value`
    Keys,
    Css,
    Page,
    Marks,
}
#[derive(Clone, Copy)]
struct Lang {
    kind: Kind,
    line: &'static [&'static str],
    block: &'static [(&'static str, &'static str)],
    /// Opening, closing, whether it may go over several lines, and what takes the meaning from the next letter.
    quotes: &'static [(&'static str, &'static str, bool, char)],
    words: &'static str,
    any_case: bool,
}
const NO: char = '\0';
const PLAIN: &[(&str, &str, bool, char)] = &[("\"", "\"", false, '\\'), ("'", "'", false, '\\')];
const C: Lang = Lang { kind: Kind::Code, line: &["//"], block: &[("/*", "*/")], quotes: PLAIN, words: "", any_case: false };
const HASH: Lang = Lang { line: &["#"], block: &[], ..C };
const JS: Lang = Lang {
    quotes: &[("\"", "\"", false, '\\'), ("'", "'", false, '\\'), ("`", "`", true, '\\')],
    words: "abstract any as async await boolean break case catch class const continue debugger declare default delete do else enum export extends false finally for from function get if implements import in instanceof interface keyof let namespace never new null number of private protected public readonly return set static string super switch this throw true try type typeof undefined unknown var void while yield",
    ..C
};
const CSS: Lang = Lang { kind: Kind::Css, line: &[], words: "", ..C };
const PAGE: Lang = Lang { kind: Kind::Page, line: &[], block: &[("<!--", "-->")], quotes: &[("\"", "\"", true, NO), ("'", "'", true, NO)], ..C };
const KEYS: Lang = Lang { kind: Kind::Keys, words: "true false null yes no on off", ..HASH };
const SHELL: &[(&str, &str, bool, char)] = &[("\"", "\"", true, '\\'), ("'", "'", true, NO)];

fn lang(file: &str) -> Option<Lang> {
    let name = file.to_lowercase();
    let end = name.rsplit_once('.').map_or(name.as_str(), |(_, e)| e);
    Some(match end {
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "mts" | "cts" => JS,
        "json" | "jsonc" | "json5" | "webmanifest" => Lang { kind: Kind::Keys, words: "true false null", ..C },
        "css" => CSS,
        "scss" | "sass" | "less" => Lang { line: &["//"], ..CSS },
        "html" | "htm" | "xhtml" | "xml" | "xaml" | "svg" | "vue" | "svelte" | "csproj" | "vcxproj" | "props" | "targets" | "plist" | "xsd" | "xsl" | "xslt" | "rss" | "resx" => PAGE,
        "md" | "markdown" | "mdx" => Lang { kind: Kind::Marks, line: &[], block: &[("<!--", "-->")], quotes: &[("```", "```", true, NO), ("`", "`", false, NO)], ..C },
        "yml" | "yaml" => Lang { quotes: &[("\"", "\"", true, '\\'), ("'", "'", true, NO)], ..KEYS },
        "toml" => Lang { quotes: &[("\"\"\"", "\"\"\"", true, '\\'), ("'''", "'''", true, NO), ("\"", "\"", false, '\\'), ("'", "'", false, NO)], ..KEYS },
        "ini" | "cfg" | "conf" | "inf" | "reg" | "properties" | "env" | "editorconfig" | "gitconfig" | "desktop" => Lang { line: &["#", ";"], quotes: &[("\"", "\"", false, NO)], ..KEYS },
        "rs" => Lang {
            block: &[("/*", "*/")],
            quotes: &[("\"", "\"", true, '\\'), ("'", "'", false, '\\')],
            words: "as async await bool break char const continue crate dyn else enum extern f32 f64 false fn for i8 i16 i32 i64 i128 if impl in isize let loop match mod move mut pub ref return self Self static str struct super trait true type u8 u16 u32 u64 u128 unsafe use usize where while",
            ..C
        },
        "py" | "pyw" | "pyi" => Lang {
            quotes: &[("\"\"\"", "\"\"\"", true, '\\'), ("'''", "'''", true, '\\'), ("\"", "\"", false, '\\'), ("'", "'", false, '\\')],
            words: "and as assert async await break case class continue def del elif else except False finally for from global if import in is lambda match None nonlocal not or pass raise return self True try while with yield",
            ..HASH
        },
        "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" | "ino" | "m" | "mm" => Lang {
            words: "alignas alignof auto bool break case catch char class const constexpr continue decltype default delete do double else enum explicit export extern false final float for friend goto if inline int long mutable namespace new noexcept nullptr NULL operator override private protected public register return short signed sizeof static static_cast struct switch template this throw true try typedef typename union unsigned using virtual void volatile while",
            ..C
        },
        "cs" => Lang {
            words: "abstract as async await base bool break byte case catch char checked class const continue decimal default delegate do double else enum event explicit extern false finally fixed float for foreach get if implicit in init int interface internal is lock long namespace new null object operator out override params partial private protected public readonly record ref return sbyte sealed set short sizeof static string struct switch this throw true try typeof uint ulong unchecked unsafe ushort using var virtual void volatile when where while yield",
            ..C
        },
        "java" | "kt" | "kts" | "scala" | "groovy" | "gradle" | "dart" | "swift" => Lang {
            quotes: &[("\"\"\"", "\"\"\"", true, '\\'), ("\"", "\"", false, '\\'), ("'", "'", false, '\\')],
            words: "abstract as assert async await boolean break byte case catch char class companion const continue data def default defer do double else enum extends extension false final finally float for fun func guard if implements import in init inout instanceof int interface internal is late lateinit lazy let long mixin native new nil null object open operator override package private protected protocol public record required return sealed self short static struct super suspend switch synchronized this throw throws trait transient true try typealias val var void volatile when where while with yield",
            ..C
        },
        "go" => Lang {
            quotes: &[("\"", "\"", false, '\\'), ("'", "'", false, '\\'), ("`", "`", true, NO)],
            words: "any bool break byte case chan const continue default defer else error fallthrough false float32 float64 for func go goto if import int int32 int64 interface iota map nil package range return rune select string struct switch true type uint uint32 uint64 var",
            ..C
        },
        "php" => Lang {
            line: &["//", "#"],
            words: "abstract and array as break case catch class clone const continue declare default do echo else elseif empty enum extends false final finally fn for foreach function global if implements include include_once instanceof interface isset list match namespace new null or print private protected public readonly require require_once return static switch throw trait true try unset use var while yield",
            any_case: true,
            ..C
        },
        "rb" | "gemspec" | "gemfile" | "rakefile" => Lang { words: "alias and begin break case class def defined do else elsif end ensure false for if in module next nil not or redo require rescue retry return self super then true undef unless until when while yield", ..HASH },
        "sh" | "bash" | "zsh" | "fish" | "bashrc" | "profile" => Lang { quotes: SHELL, words: "case do done elif else esac exit export fi for function if in local readonly return select set source then until while", ..HASH },
        "ps1" | "psm1" | "psd1" => Lang {
            block: &[("<#", "#>")],
            quotes: &[("\"", "\"", true, '`'), ("'", "'", true, NO)],
            words: "begin break catch class continue do else elseif end enum exit filter finally for foreach function if in param process return switch throw trap try until using while",
            any_case: true,
            ..HASH
        },
        "bat" | "cmd" => Lang { line: &["rem ", "::", "@rem "], block: &[], quotes: &[("\"", "\"", false, NO)], words: "call cd copy defined del do echo else endlocal errorlevel exist exit for goto if in md move not off on pause rd set setlocal shift start", any_case: true, ..C },
        "sql" => Lang {
            line: &["--"],
            quotes: &[("'", "'", true, NO), ("\"", "\"", false, NO)],
            words: "add all alter and as asc begin between bigint boolean by case char check column commit constraint create cross date default delete desc distinct drop else end exists false foreign from full group having if in index inner insert int integer into is join key left like limit not null numeric offset on or order outer primary references replace returning right rollback select set table text then timestamp true union unique update using values varchar view when where with",
            any_case: true,
            ..C
        },
        "lua" => Lang { line: &["--"], block: &[("--[[", "]]")], quotes: &[("[[", "]]", true, NO), ("\"", "\"", false, '\\'), ("'", "'", false, '\\')], words: "and break do else elseif end false for function goto if in local nil not or repeat return then true until while", ..C },
        "r" => Lang { words: "break else FALSE for function if in Inf NA NaN next NULL repeat return TRUE while", ..HASH },
        "pl" | "pm" => Lang { words: "die else elsif for foreach if last local my next our package print return sub undef unless until use while", ..HASH },
        "vb" | "vbs" | "bas" => Lang { line: &["'"], block: &[], quotes: &[("\"", "\"", false, NO)], words: "and as boolean byref byval call case class const dim do each else elseif end exit false for function get if in integer is loop module new next not nothing on option or private property public return select set string sub then true until wend while with", any_case: true, ..C },
        "dockerfile" => Lang { words: "ADD ARG AS CMD COPY ENTRYPOINT ENV EXPOSE FROM HEALTHCHECK LABEL RUN SHELL STOPSIGNAL USER VOLUME WORKDIR", ..HASH },
        "makefile" | "mk" | "cmake" => Lang { words: "define else endef endif endfunction endforeach export foreach function if ifdef ifeq ifndef ifneq include set", ..HASH },
        "gitignore" | "gitattributes" | "dockerignore" | "npmignore" => Lang { quotes: &[], ..HASH },
        _ => return None,
    })
}

#[derive(Clone, Copy)]
enum In {
    Nothing,
    /// Until this; the letter takes the meaning from the next one.
    Until(&'static str, char, Part),
    /// Between `<` and `>`. What is in it then, for `<script>` and `<style>`.
    Tag(Option<(Lang, &'static str)>),
}

fn letter(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}
fn starts(s: &str, with: &str) -> bool {
    s.as_bytes().get(..with.len()).is_some_and(|b| b.eq_ignore_ascii_case(with.as_bytes()))
}

/// The parts with a colour in each line, by their place in the line. None for a file that isn't a known kind.
pub fn colour<'a>(file: &str, lines: impl Iterator<Item = &'a str>) -> Option<Vec<Line>> {
    let whole = lang(file)?;
    let (mut now, mut state, mut deep) = (whole, In::Nothing, 0usize);
    // what ends the program inside a page
    let mut back: Option<&str> = None;
    Some(lines.map(|l| {
        let mut out = Line::new();
        one(l, whole, &mut now, &mut state, &mut deep, &mut back, &mut out);
        if l.len() > LONGEST {
            out.clear();
        }
        out
    }).collect())
}

fn one(l: &str, whole: Lang, now: &mut Lang, state: &mut In, deep: &mut usize, back: &mut Option<&'static str>, out: &mut Line) {
    let mut i = 0;
    let mut put = |r: Range<usize>, p: Part| {
        if r.start < r.end {
            out.push((r, p));
        }
    };
    if let (Kind::Marks, In::Nothing) = (now.kind, *state) {
        let s = l.trim_start();
        let at = l.len() - s.len();
        if s.starts_with('#') && s.trim_start_matches('#').starts_with(' ') {
            return put(at..l.len(), Word);
        }
        if s.starts_with("> ") {
            return put(at..l.len(), Comment);
        }
        let digits = s.bytes().take_while(u8::is_ascii_digit).count();
        if ["- ", "* ", "+ "].iter().any(|m| s.starts_with(m)) {
            put(at..at + 1, Word);
            i = at + 2;
        } else if digits > 0 && s[digits..].starts_with(". ") {
            put(at..at + digits + 1, Word);
            i = at + digits + 2;
        }
    }
    // whether a name of a setting can still come in this line
    let mut first = true;
    while i < l.len() {
        let s = &l[i..];
        let c = s.chars().next().unwrap_or(' ');
        let before = l[..i].chars().next_back();
        if let In::Until(end, skip, part) = *state {
            let mut n = 0;
            let mut done = false;
            while n < s.len() {
                let c = s[n..].chars().next().unwrap_or(' ');
                if s[n..].starts_with(end) {
                    n += end.len();
                    done = true;
                    break;
                }
                n += c.len_utf8();
                if skip != NO && c == skip {
                    n += s[n..].chars().next().map_or(0, char::len_utf8);
                }
            }
            put(i..i + n, part);
            i += n;
            if done {
                *state = In::Nothing;
            }
            continue;
        }
        if c.is_whitespace() {
            i += c.len_utf8();
            continue;
        }
        if let In::Tag(then) = *state {
            if let Some(q) = now.quotes.iter().find(|q| s.starts_with(q.0)) {
                // within one line; a longer one goes on as plain names, which is rare
                let n = s[1..].find(q.1).map_or(s.len(), |n| n + 2);
                put(i..i + n, Text);
                i += n;
            } else if c == '>' {
                *state = In::Nothing;
                if let Some((lang, end)) = then.filter(|_| before != Some('/')) {
                    (*now, *back, *deep) = (lang, Some(end), 0);
                }
                i += 1;
            } else {
                let n = s.find(|c: char| !letter(c) && !"-:.@".contains(c)).unwrap_or(s.len());
                put(i..i + n, Name);
                i += n.max(c.len_utf8());
            }
            continue;
        }
        if let Some(end) = *back
            && starts(s, end)
        {
            (*now, *back) = (whole, None);
        }
        // comments
        if let Some(b) = now.block.iter().find(|b| s.starts_with(b.0)) {
            put(i..i + b.0.len(), Comment);
            i += b.0.len();
            *state = In::Until(b.1, NO, Comment);
            continue;
        }
        let free = before.is_none_or(char::is_whitespace);
        if now.line.iter().any(|m| starts(s, m) && match *m {
            "#" => free && !(now.any_case && s.starts_with("#[")),
            ";" | "rem " | "@rem " | "::" => l[..i].trim().is_empty(),
            _ => true,
        }) {
            return put(i..l.len(), Comment);
        }
        if now.kind == Kind::Page {
            if c == '<' {
                let n = 1 + s[1..].find(|c: char| !letter(c) && !"/!?-:.".contains(c)).unwrap_or(s.len() - 1);
                // a lonely "smaller than"
                if n > 1 {
                    put(i..i + n, Word);
                    let name = &s[1..n];
                    *state = In::Tag(if name.eq_ignore_ascii_case("script") { Some((JS, "</script")) } else if name.eq_ignore_ascii_case("style") { Some((CSS, "</style")) } else { None });
                }
                i += n;
            } else if c == '&' && let Some(n) = s.find(';').filter(|n| *n < 10 && s[1..*n].chars().all(|c| letter(c) || c == '#')) {
                put(i..i + n + 1, Number);
                i += n + 1;
            } else {
                i += s[c.len_utf8()..].find(['<', '&']).map_or(s.len(), |n| n + c.len_utf8());
            }
            continue;
        }
        // Rust's raw texts
        if whole.words.contains(" impl ") && c == 'r' && !before.is_some_and(letter) {
            const RAW: [(&str, &str); 4] = [("r\"", "\""), ("r#\"", "\"#"), ("r##\"", "\"##"), ("r###\"", "\"###")];
            if let Some(r) = RAW.iter().find(|r| s.starts_with(r.0)) {
                put(i..i + r.0.len(), Text);
                i += r.0.len();
                *state = In::Until(r.1, NO, Text);
                continue;
            }
        }
        if let Some(q) = now.quotes.iter().find(|q| s.starts_with(q.0)) {
            // in Rust it may be the name of a lifetime; in a number or a word it parts digits or is an apostrophe
            let mut rest = s[1..].chars();
            let letter_only = c == '\'' && whole.words.contains(" impl ") && !(rest.next() == Some('\\') || rest.next() == Some('\''));
            if letter_only || (c == '\'' && before.is_some_and(char::is_alphanumeric) && now.kind != Kind::Marks && !matches!(before, Some('b' | 'f' | 'r' | 'u' | 'L'))) {
                i += 1;
                continue;
            }
            let mut n = q.0.len();
            let mut done = false;
            while n < s.len() {
                if s[n..].starts_with(q.1) {
                    n += q.1.len();
                    done = true;
                    break;
                }
                let c = s[n..].chars().next().unwrap_or(' ');
                n += c.len_utf8();
                if q.3 != NO && c == q.3 {
                    n += s[n..].chars().next().map_or(0, char::len_utf8);
                }
            }
            let key = now.kind == Kind::Keys && done && s[n..].trim_start().starts_with([':', '=']);
            put(i..i + n, if key { Name } else { Text });
            if !done && q.2 {
                *state = In::Until(q.1, q.3, Text);
            }
            first = false;
            i += n;
            continue;
        }
        // a pattern of JavaScript: a quote in it opens nothing
        if c == '/' && now.words == JS.words && l[..i].trim_end().chars().next_back().is_none_or(|b| "(,=:[!&|?{};>".contains(b) || l[..i].trim_end().ends_with("return")) {
            let (mut set, mut esc, mut end) = (false, false, None);
            for (n, c) in s.char_indices().skip(1) {
                match c {
                    _ if esc => esc = false,
                    '\\' => esc = true,
                    '[' => set = true,
                    ']' => set = false,
                    '/' if !set => {
                        end = Some(n + 1);
                        break;
                    }
                    _ => {}
                }
            }
            if let Some(n) = end {
                put(i..i + n, Text);
                i += n;
                continue;
            }
        }
        if now.kind == Kind::Marks {
            // on to the next thing that could mean something
            i += s[c.len_utf8()..].find(['`', '<']).map_or(s.len(), |n| n + c.len_utf8());
            continue;
        }
        if now.kind == Kind::Css && c == '#' && *deep > 0 {
            let n = 1 + s[1..].find(|c: char| !letter(c)).unwrap_or(s.len() - 1);
            if matches!(n, 4 | 5 | 7 | 9) && s[1..n].bytes().all(|b| b.is_ascii_hexdigit()) {
                put(i..i + n, Number);
            }
            i += n;
            continue;
        }
        if c.is_ascii_digit() {
            let n = s.char_indices().find(|(n, c)| !(letter(*c) || *c == '.' && !s[n + 1..].starts_with('.') && s[n + 1..].starts_with(|d: char| d.is_ascii_digit()))).map_or(s.len(), |(n, _)| n);
            put(i..i + n, Number);
            first = false;
            i += n;
            continue;
        }
        if letter(c) || (c == '@' && now.kind == Kind::Css) || (c == '-' && now.kind == Kind::Css) {
            let more = match now.kind {
                Kind::Css => "-",
                Kind::Keys => "-.",
                _ => "",
            };
            let n = c.len_utf8() + s[c.len_utf8()..].find(|c: char| !letter(c) && !more.contains(c)).unwrap_or(s.len() - c.len_utf8());
            let w = &s[..n];
            let rest = &s[n..];
            let known = || now.words.split(' ').any(|k| if now.any_case { k.eq_ignore_ascii_case(w) } else { k == w });
            let part = match now.kind {
                Kind::Css if c == '@' => Some(Word),
                Kind::Css if *deep > 0 && rest.trim_start().starts_with(':') => Some(Name),
                Kind::Keys if first && rest.trim_start().starts_with([':', '=']) => Some(Name),
                Kind::Css => None,
                _ if known() => Some(Word),
                Kind::Keys => None,
                _ if rest.starts_with('(') || rest.starts_with("!(") => Some(Name),
                _ if c.is_uppercase() && w.chars().any(char::is_lowercase) && now.words.len() > 60 && !now.any_case => Some(Name),
                _ => None,
            };
            if let Some(p) = part {
                put(i..i + n, p);
            }
            first = false;
            i += n;
            continue;
        }
        match c {
            '{' => *deep += 1,
            '}' => *deep = deep.saturating_sub(1),
            _ => {}
        }
        // a new name may follow these
        first = match c {
            '{' | ',' | '-' => true,
            '[' if now.kind == Kind::Keys => first,
            _ => first && c != ':' && c != '=',
        };
        i += c.len_utf8();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What has a colour, as `text:part`, the lines parted by `/`.
    fn see(file: &str, text: &str) -> String {
        let all = colour(file, text.lines()).unwrap();
        text.lines().zip(all).map(|(l, p)| p.into_iter().map(|(r, p)| format!("{}:{p:?}", &l[r])).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join(" / ")
    }

    #[test]
    fn programs() {
        assert_eq!(see("a.rs", "fn go<'a>(c: char) { c == '\"' } // x"), "fn:Word char:Word '\"':Text // x:Comment");
        assert_eq!(see("a.rs", "let a = r#\"x\n\" y\"#; 0..10"), "let:Word r#\":Text x:Text / \" y\"#:Text 0:Number 10:Number");
        assert_eq!(see("a.py", "x = \"\"\"a # b\nc\"\"\" # d\nprint(None, 1.5)"), "\"\"\"a # b:Text / c\"\"\":Text # d:Comment / print:Name None:Word 1.5:Number");
        assert_eq!(see("a.js", "a = /[\"/`]/; b / 2 /* x\ny */ `p\nq` 'it\\'s'"), "/[\"/`]/:Text 2:Number /*:Comment  x:Comment / y */:Comment `p:Text / q`:Text 'it\\'s':Text");
        assert_eq!(see("a.sh", "echo ${#x} # y"), "# y:Comment");
        assert_eq!(see("a.sql", "SELECT 'a' -- b"), "SELECT:Word 'a':Text -- b:Comment");
        assert_eq!(see("a.bat", "REM x\nset a=1"), "REM x:Comment / set:Word 1:Number");
    }

    #[test]
    fn settings_and_pages() {
        assert_eq!(see("a.json", r#"{"a": "b", "c": [true, -1.5]}"#), r#""a":Name "b":Text "c":Name true:Word 1.5:Number"#);
        assert_eq!(see("a.yml", "my-key: value # x\n- url: http://a"), "my-key:Name # x:Comment / url:Name");
        assert_eq!(see("a.ini", "; x\n[part]\npath = a;b"), "; x:Comment /  / path:Name");
        assert_eq!(see("a.css", "#fab a:hover { color: #fab; width: 2px }"), "color:Name #fab:Number width:Name 2px:Number");
        assert_eq!(see("a.html", "<p class=\"x\">if &amp; 1</p><script>if (1)\n</script><b>"), "<p:Word class:Name \"x\":Text &amp;:Number </p:Word <script:Word if:Word 1:Number / </script:Word <b:Word");
        assert_eq!(see("a.md", "# Title\n- a `b` don't\n```\n# c\n```\nd"), "# Title:Word / -:Word `b`:Text / ```:Text / # c:Text / ```:Text / ");
        assert!(colour("a.txt", "if".lines()).is_none());
    }

    /// Every cut is between letters and in order, whatever the text.
    #[test]
    fn survives_anything() {
        let bits = ["\"", "'", "`", "/*", "*/", "<", ">", "é", "日", "\\", "#", "r#\"", "<script>", "</script>", "1.", "..", "{", "}", "--[[", "]]", "a", " ", "\n", ":", "=", "/", "&", ";", "```", "@", "- "];
        let files = ["a.rs", "a.js", "a.html", "a.css", "a.md", "a.yml", "a.toml", "a.py", "a.lua", "a.bat", "a.ps1", "a.json", "a.php", "a.vb"];
        let mut seed = 7u64;
        for round in 0..4000 {
            let text: String = (0..40).map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                bits[(seed >> 33) as usize % bits.len()]
            }).collect();
            let all = colour(files[round % files.len()], text.lines()).unwrap();
            for (l, parts) in text.lines().zip(all) {
                let mut at = 0;
                for (r, _) in parts {
                    assert!(r.start >= at && r.end <= l.len() && l.is_char_boundary(r.start) && l.is_char_boundary(r.end), "{l}");
                    at = r.end;
                }
            }
        }
    }
}
