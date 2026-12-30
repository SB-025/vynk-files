//! Opening folders with VynK Files instead of File Explorer, for this user only. What was set before is put back when it is turned off.
//! The installer's own clean-up (`src-tauri/uninstall.nsh`) removes the same keys: without the program folders would not open any more.

use std::path::Path;

use windows_registry::{CURRENT_USER, Key};

const CLASSES: &str = r"Software\Classes";
/// What Windows runs for the Windows key with E.
const WIN_E: &str = r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command";
const VERB: &str = "vynkfiles";
const BEFORE: &str = "before-vynkfiles";

fn command(exe: &Path, path: bool) -> String {
    format!("\"{}\"{}", exe.display(), if path { " \"%1\"" } else { "" })
}

fn text(classes: &Key, key: &str, name: &str) -> Option<String> {
    classes.open(key).ok()?.get_string(name).ok()
}

fn is_on(classes: &Key, exe: &Path) -> bool {
    ["Directory", "Drive"].iter().all(|k| text(classes, &format!(r"{k}\shell"), "").as_deref() == Some(VERB) && text(classes, &format!(r"{k}\shell\{VERB}\command"), "") == Some(command(exe, true)))
}

fn turn(classes: &Key, exe: &Path, on: bool) -> windows_registry::Result<()> {
    for kind in ["Directory", "Drive"] {
        let shell = classes.create(format!(r"{kind}\shell"))?;
        let now = shell.get_string("").ok();
        if on {
            if let Some(old) = now.filter(|n| n != VERB && !n.is_empty()) {
                shell.set_string(BEFORE, old)?;
            }
            let verb = shell.create(VERB)?;
            verb.set_string("", "Open in VynK Files")?;
            verb.create("command")?.set_string("", command(exe, true))?;
            // last, so a folder never opens with something half set up
            shell.set_string("", VERB)?;
        } else {
            if now.as_deref() == Some(VERB) {
                match shell.get_string(BEFORE) {
                    Ok(old) => shell.set_string("", old)?,
                    Err(_) => shell.remove_value("")?,
                }
            }
            let _ = shell.remove_value(BEFORE);
            let _ = shell.remove_tree(VERB);
        }
    }
    if on {
        let e = classes.create(WIN_E)?;
        e.set_string("", command(exe, false))?;
        e.set_string("DelegateExecute", "")?;
    } else if text(classes, WIN_E, "").is_some_and(|c| c == command(exe, false)) {
        let _ = classes.remove_tree(WIN_E.split_once(r"\shell").map_or(WIN_E, |s| s.0));
    }
    Ok(())
}

pub fn on(exe: &Path) -> bool {
    CURRENT_USER.open(CLASSES).is_ok_and(|c| is_on(&c, exe))
}

pub fn set(exe: &Path, on: bool) -> Result<(), String> {
    CURRENT_USER.create(CLASSES).and_then(|c| turn(&c, exe, on)).map_err(|e| format!("Windows didn't allow this change: {}", e.message()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In a key of its own: what really opens folders on this PC is not touched.
    #[test]
    fn on_and_off_again() {
        let name = format!(r"Software\VynKFilesTest{}", std::process::id());
        let k = CURRENT_USER.create(&name).unwrap();
        let exe = Path::new(r"C:\Program Files\VynK Files\vynk-files.exe");
        k.create(r"Drive\shell").unwrap().set_string("", "other").unwrap();
        turn(&k, exe, true).unwrap();
        turn(&k, exe, true).unwrap();
        let on = is_on(&k, exe);
        let line = text(&k, r"Directory\shell\vynkfiles\command", "");
        turn(&k, exe, false).unwrap();
        let after = (is_on(&k, exe), text(&k, r"Drive\shell", ""), text(&k, r"Directory\shell", ""), k.open(WIN_E).is_err());
        CURRENT_USER.remove_tree(&name).unwrap();
        assert!(on);
        assert_eq!(line.as_deref(), Some(r#""C:\Program Files\VynK Files\vynk-files.exe" "%1""#));
        assert_eq!(after, (false, Some("other".into()), None, true));
    }
}
