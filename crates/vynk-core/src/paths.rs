use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// A NUL-terminated UTF-16 string for Windows calls.
pub fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// What a person typed or pasted, as a full path. `None` when it is not a full path.
pub fn parse(text: &str) -> Option<PathBuf> {
    let t = text.trim().trim_matches('"').trim();
    let b = t.as_bytes();
    let drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    if drive && b.len() == 2 {
        // "C:" alone means the current folder on C: to Windows, never what is wanted here
        return Some(PathBuf::from(format!("{}\\", t.to_ascii_uppercase())));
    }
    let rooted = drive && matches!(b[2], b'\\' | b'/');
    let share = t.starts_with(r"\\") && !t.starts_with(r"\\?\") && !t.starts_with(r"\\.\");
    if !rooted && !share {
        return None;
    }
    std::path::absolute(t).ok()
}

/// The folder meant by what was typed while `base` is open: a full path as it is, or a folder inside `base`.
/// `None` when it is neither, so only a word to look for.
pub fn resolve(base: &str, text: &str) -> Option<PathBuf> {
    if let Some(full) = parse(text) {
        return Some(full);
    }
    let name = text.trim().trim_matches('"').trim();
    if name.is_empty() || name.contains([':', '*', '?']) {
        return None;
    }
    let path = std::path::absolute(parse(base)?.join(name)).ok()?;
    // asked first: Windows would look for such a server on the network
    (crate::away::is_place(&path) || path.is_dir()).then_some(path)
}

/// The path with the `\\?\` prefix: no 260 character limit, and names are taken exactly as they are.
pub fn verbatim(p: &Path) -> PathBuf {
    let s = p.as_os_str().to_string_lossy();
    if s.starts_with(r"\\?\") {
        return p.to_path_buf();
    }
    let mut out = std::ffi::OsString::new();
    if s.starts_with(r"\\") {
        out.push(r"\\?\UNC\");
        let units: Vec<u16> = p.as_os_str().encode_wide().skip(2).collect();
        out.push(<std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(&units));
    } else {
        out.push(r"\\?\");
        out.push(p);
    }
    out.into()
}

/// The Windows shell drops a dot or space at the end of a name, and would then act on a different file.
pub fn shell_safe(p: &Path) -> bool {
    p.components().all(|c| match c {
        std::path::Component::Normal(n) => !matches!(n.encode_wide().last(), Some(0x20 | 0x2e)),
        _ => true,
    })
}

/// Why `name` cannot be a file name, or `None` when it can.
pub fn bad_name(name: &str) -> Option<&'static str> {
    const DEVICES: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let numbered = (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4 && matches!(stem.as_bytes()[3], b'1'..=b'9');
    if name.trim().is_empty() {
        Some("A name can't be empty.")
    } else if name.chars().any(|c| c < ' ' || r#"\/:*?"<>|"#.contains(c)) {
        Some("A name can't contain \\ / : * ? \" < > |")
    } else if name.ends_with(['.', ' ']) {
        Some("A name can't end with a dot or a space.")
    } else if DEVICES.contains(&stem.as_str()) || numbered {
        Some("Windows reserves this name.")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_paths() {
        assert_eq!(parse("c:"), Some(PathBuf::from(r"C:\")));
        assert_eq!(parse(r#" "C:\a b\..\c" "#), Some(PathBuf::from(r"C:\c")));
        assert_eq!(parse("C:/x/y"), Some(PathBuf::from(r"C:\x\y")));
        assert_eq!(parse(r"\\nas\files"), Some(PathBuf::from(r"\\nas\files")));
        for no in ["", "docs", r"\x", "C:x", r"..\a", r"\\.\pipe\x"] {
            assert_eq!(parse(no), None, "{no}");
        }
    }

    #[test]
    fn typed_names() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join(r"My Trip\day 1")).unwrap();
        std::fs::write(d.path().join("file.txt"), "").unwrap();
        let base = d.path().to_str().unwrap();
        assert_eq!(resolve(base, " my trip "), Some(d.path().join("my trip")));
        assert_eq!(resolve(base, "My Trip/day 1"), Some(d.path().join(r"My Trip\day 1")));
        assert_eq!(resolve(&format!(r"{base}\My Trip"), ".."), Some(d.path().to_path_buf()));
        assert_eq!(resolve(base, r"C:\"), Some(PathBuf::from(r"C:\")));
        for no in ["trip", "file.txt", "", "a:b", "*"] {
            assert_eq!(resolve(base, no), None, "{no}");
        }
        assert_eq!(resolve("", "My Trip"), None, "nothing is open on Home");
    }

    #[test]
    fn verbatim_paths() {
        assert_eq!(verbatim(Path::new(r"C:\a")), PathBuf::from(r"\\?\C:\a"));
        assert_eq!(verbatim(Path::new(r"\\nas\f")), PathBuf::from(r"\\?\UNC\nas\f"));
    }

    #[test]
    fn names() {
        for ok in ["a.txt", ".gitignore", "COMET", "com10", "ünï"] {
            assert_eq!(bad_name(ok), None, "{ok}");
        }
        for no in ["", "  ", "a/b", "a:b", "x.", "x ", "nul", "COM1.txt", "a\nb"] {
            assert!(bad_name(no).is_some(), "{no}");
        }
        assert!(!shell_safe(Path::new(r"C:\a.\b")));
        assert!(shell_safe(Path::new(r"C:\a.b\c")));
    }
}
