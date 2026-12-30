//! Servers (SFTP, FTP) and cloud accounts, through rclone (MIT licence). It is fetched when the first connection is made, checked
//! against its known checksum, and runs only while it is needed. `\\vynk.remote\Name\folder` is a folder in the connection "Name".
//! The settings, with the passwords, are encrypted; the key to them is protected by Windows for this user.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use base64::Engine;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Digest;
use windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom, CRYPT_INTEGER_BLOB, CryptProtectData, CryptUnprotectData};
use windows::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject};

use crate::archive::Progress;
use crate::entry::{DIRECTORY, Entry};
use crate::ops::OpError;
use crate::places;

pub const ROOT: &str = r"\\vynk.remote";
const VERSION: &str = "1.76.1";
const SHA256: &str = "dd427474e0cdb8bf1461c742340c893f153ec7bede92e5c1c80659248ec1dfa8";
const HIDDEN_WINDOW: u32 = 0x0800_0000;

type Res<T> = Result<T, OpError>;

fn no(why: impl Into<String>) -> OpError {
    OpError::Refused(why.into())
}

/// A path under `root`: the name right below it, and the rest with `/`.
pub(crate) fn below(root: &str, path: &Path) -> Option<(String, String)> {
    let s = path.to_string_lossy();
    let rest = s.get(root.len()..)?.strip_prefix('\\')?;
    if !s[..root.len()].eq_ignore_ascii_case(root) {
        return None;
    }
    let (name, inside) = rest.trim_end_matches('\\').split_once('\\').unwrap_or((rest.trim_end_matches('\\'), ""));
    (!name.is_empty()).then(|| (name.into(), inside.replace('\\', "/")))
}

pub fn split(path: &Path) -> Option<(String, String)> {
    below(ROOT, path)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Connection {
    pub name: String,
    pub kind: String,
    /// What rclone knows it by. Never the user's own name for it: a single letter would mean a drive there.
    id: String,
}

/// What the user fills in.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Wish {
    pub name: String,
    /// sftp, ftp, drive, onedrive or dropbox.
    pub kind: String,
    pub host: String,
    pub port: String,
    pub user: String,
    pub password: String,
    /// A private key file in place of a password.
    pub key: String,
    /// FTP: encrypt.
    pub tls: bool,
    /// SFTP: the server's keys, as `probe` returned them.
    pub keys: String,
    /// Google: the user's own app, as rclone's shared one is being retired.
    pub client: String,
    pub secret: String,
}

struct Daemon {
    child: Child,
    url: String,
    login: String,
    /// Ends it together with this program, whatever happens to us.
    _job: isize,
}
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(HANDLE(self._job as *mut _)) };
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Seen {
    pub dir: bool,
    pub size: u64,
    pub modified: i64,
}

static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
static DAEMON: Mutex<Option<Daemon>> = Mutex::new(None);
/// What the folders held when they were read last, by path in rclone's form.
static SEEN: Mutex<Option<HashMap<String, Seen>>> = Mutex::new(None);

/// Where the settings are kept.
pub fn start(dir: PathBuf) {
    *DIR.lock() = Some(dir);
}

fn dir() -> Res<PathBuf> {
    DIR.lock().clone().ok_or_else(|| no("Connections can't be kept on this PC."))
}

fn exe() -> Res<PathBuf> {
    // the tests bring their own
    if let Some(p) = std::env::var_os("VYNK_RCLONE").filter(|_| places::practice().is_some() || cfg!(test)) {
        return Ok(p.into());
    }
    Ok(dir()?.join(format!("rclone-{VERSION}.exe")))
}

pub fn ready() -> bool {
    exe().is_ok_and(|p| p.is_file())
}

/// Fetches rclone. Nothing is run that isn't exactly the file that was checked when this was written.
pub fn install(progress: Progress) -> Res<()> {
    let to = exe()?;
    if to.is_file() {
        return Ok(());
    }
    std::fs::create_dir_all(dir()?)?;
    fetch_helper(&to, progress)
}

fn fetch_helper(to: &Path, progress: Progress) -> Res<()> {
    let cant = |e: &dyn std::fmt::Display| no(format!("The download didn't work: {e}"));
    let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    let agent = ureq::Agent::config_builder().tls_config(tls).timeout_connect(Some(Duration::from_secs(20))).build().new_agent();
    let mut answer = agent.get(format!("https://downloads.rclone.org/v{VERSION}/rclone-v{VERSION}-windows-amd64.zip")).call().map_err(|e| cant(&e))?;
    let total = answer.body().content_length().unwrap_or(0);
    let mut from = answer.body_mut().with_config().limit(200 << 20).reader();
    let (mut zip, mut buf) = (Vec::new(), vec![0; 128 << 10]);
    loop {
        let n = from.read(&mut buf).map_err(|e| cant(&e))?;
        if n == 0 {
            break;
        }
        zip.extend_from_slice(&buf[..n]);
        if !progress(zip.len() as u64, total) {
            return Err(OpError::Cancelled);
        }
    }
    let sum: String = sha2::Sha256::digest(&zip).iter().map(|b| format!("{b:02x}")).collect();
    if sum != SHA256 {
        return Err(no("The download isn't what it should be, so it wasn't used. Try again later."));
    }
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(zip)).map_err(|e| cant(&e))?;
    let mut f = zip.by_name(&format!("rclone-v{VERSION}-windows-amd64/rclone.exe")).map_err(|e| cant(&e))?;
    let part = to.with_extension("part");
    std::io::copy(&mut f, &mut std::fs::File::create(&part)?)?;
    Ok(std::fs::rename(part, to)?)
}

pub(crate) fn random() -> Res<String> {
    let mut b = [0u8; 24];
    unsafe { BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG).ok()? };
    Ok(b.iter().map(|b| format!("{b:02x}")).collect())
}

/// Protected so that only this Windows user can read it, or back.
pub(crate) fn sealed(data: &[u8], open: bool) -> Res<Vec<u8>> {
    let from = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr().cast_mut() };
    let mut to = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if open { CryptUnprotectData(&from, None, None, None, None, 0, &mut to)? } else { CryptProtectData(&from, None, None, None, None, 0, &mut to)? };
        let out = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(to.pbData.cast())));
        Ok(out)
    }
}

/// The key to the settings; made together with them the first time.
fn secret() -> Res<String> {
    let (dir, exe) = (dir()?, exe()?);
    let (key, conf) = (dir.join("connections.key"), dir.join("connections.conf"));
    if conf.is_file()
        && let Ok(k) = std::fs::read(&key)
    {
        return sealed(&k, true).map(|k| String::from_utf8_lossy(&k).into_owned()).map_err(|_| no("The saved connections belong to another Windows user."));
    }
    std::fs::create_dir_all(&dir)?;
    let word = random()?;
    std::fs::write(&key, sealed(word.as_bytes(), false)?)?;
    let new = dir.join("connections.new");
    std::fs::write(&new, "")?;
    // the word goes by the environment, which other users can't see
    let done = Command::new(exe)
        .args(["config", "encryption", "set", "--password-command", "cmd /c echo %RCLONE_CONFIG_PASS%"])
        .env("RCLONE_CONFIG", &new)
        .env("RCLONE_CONFIG_PASS", &word)
        .creation_flags(HIDDEN_WINDOW)
        .stdin(Stdio::null())
        .output()?;
    if !done.status.success() || !std::fs::read_to_string(&new)?.contains("RCLONE_ENCRYPT") {
        return Err(no("The place for passwords couldn't be encrypted, so nothing was saved."));
    }
    std::fs::rename(new, conf)?;
    Ok(word)
}

fn launch() -> Res<Daemon> {
    let (word, user, pass) = (secret()?, random()?, random()?);
    let port = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let mut child = Command::new(exe()?)
        .arg("rcd")
        .env("RCLONE_CONFIG", dir()?.join("connections.conf"))
        .env("RCLONE_CONFIG_PASS", word)
        .env("RCLONE_RC_ADDR", format!("127.0.0.1:{port}"))
        .env("RCLONE_RC_USER", &user)
        .env("RCLONE_RC_PASS", &pass)
        .env("RCLONE_CONTIMEOUT", "15s")
        .env("RCLONE_TIMEOUT", "60s")
        .env("RCLONE_LOW_LEVEL_RETRIES", "2")
        .env("RCLONE_RETRIES", "1")
        .creation_flags(HIDDEN_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let job = unsafe {
        let job = CreateJobObjectW(None, None)?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const info).cast(), size_of_val(&info) as u32)?;
        AssignProcessToJobObject(job, HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&child)))?;
        job.0 as isize
    };
    let began = Instant::now();
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        if began.elapsed() > Duration::from_secs(20) || child.try_wait()?.is_some() {
            let _ = child.kill();
            return Err(no("The helper for connections (rclone) didn't start."));
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    let login = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"));
    Ok(Daemon { child, url: format!("http://127.0.0.1:{port}"), login: format!("Basic {login}"), _job: job })
}

/// In words that help.
fn explain(e: &str) -> OpError {
    let l = e.to_lowercase();
    let has = |all: &[&str]| all.iter().any(|w| l.contains(w));
    no(if has(&["key mismatch", "key is unknown"]) {
        "This server isn't the one you connected to before: its identity has changed. Nothing was sent. If you know why, remove the connection and make it again.".into()
    } else if has(&["unable to authenticate", "530", "login incorrect", "not logged in"]) {
        "The server didn't accept the name or the password.".into()
    } else if has(&["invalid_grant", "token expired", "empty token", "couldn't fetch token"]) {
        "The sign-in is no longer valid. Remove this connection and make it again.".into()
    } else if has(&["refused", "no such host", "timeout", "timed out", "unreachable", "no route", "network is"]) {
        "The server can't be reached. Check the address and your internet connection.".into()
    } else if has(&["permission denied", "550", "access denied", "forbidden"]) {
        "The server doesn't allow this.".into()
    } else if has(&["directory not found", "object not found", "not exist"]) {
        "This isn't on the server any more, or was moved.".into()
    } else {
        format!("The connection reports: {e}")
    })
}

fn call(command: &str, what: &Value) -> Res<Value> {
    let (url, login) = {
        let mut d = DAEMON.lock();
        if !d.as_mut().is_some_and(|d| matches!(d.child.try_wait(), Ok(None))) {
            *d = None;
            *d = Some(launch()?);
        }
        let d = d.as_ref().ok_or(OpError::Cancelled)?;
        (d.url.clone(), d.login.clone())
    };
    let agent = ureq::Agent::config_builder().proxy(None).http_status_as_error(false).build().new_agent();
    let gone = |e: &dyn std::fmt::Display| no(format!("The helper for connections stopped: {e}"));
    let mut r = agent.post(format!("{url}/{command}")).header("Authorization", login).content_type("application/json").send(what.to_string().as_bytes()).map_err(|e| gone(&e))?;
    let v: Value = serde_json::from_str(&r.body_mut().with_config().limit(1 << 30).read_to_string().map_err(|e| gone(&e))?).map_err(|e| gone(&e))?;
    if r.status().is_success() { Ok(v) } else { Err(explain(v["error"].as_str().unwrap_or("unknown error"))) }
}

/// A call that can take long, with its progress in bytes.
fn long(command: &str, mut what: Value, progress: Progress) -> Res<()> {
    what["_async"] = true.into();
    let id = call(command, &what)?["jobid"].clone();
    let mut wait = 15;
    loop {
        std::thread::sleep(Duration::from_millis(wait));
        wait = (wait * 2).min(200);
        let s = call("job/status", &json!({ "jobid": id }))?;
        if s["finished"] == true {
            return if s["success"] == true { Ok(()) } else { Err(explain(s["error"].as_str().unwrap_or(""))) };
        }
        let stats = call("core/stats", &json!({ "group": format!("job/{id}") }))?;
        if !progress(stats["bytes"].as_u64().unwrap_or(0), stats["totalBytes"].as_u64().unwrap_or(0)) {
            call("job/stop", &json!({ "jobid": id }))?;
            return Err(OpError::Cancelled);
        }
    }
}

pub fn connections() -> Vec<Connection> {
    dir().ok().and_then(|d| std::fs::read(d.join("connections.json")).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(all: &[Connection]) -> Res<()> {
    let to = dir()?.join("connections.json");
    let new = to.with_extension("tmp");
    std::fs::write(&new, serde_json::to_vec(all).unwrap_or_default())?;
    Ok(std::fs::rename(new, to)?)
}

/// rclone's own name for a connection, with the colon.
fn fs_of(name: &str) -> Res<String> {
    connections().iter().find(|c| c.name.eq_ignore_ascii_case(name)).map(|c| format!("{}:", c.id)).ok_or_else(|| no(format!("There is no connection called \"{name}\" any more.")))
}

fn ssh_tool(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join("System32").join("OpenSSH").join(name)
}

fn valid(host: &str, port: &str) -> Res<()> {
    let fine = !host.is_empty() && !host.starts_with('-') && host.chars().all(|c| c.is_ascii_alphanumeric() || ".-_:".contains(c));
    if !fine {
        return Err(no("Type the server's address, such as files.example.com."));
    }
    if port.parse::<u16>().is_ok_and(|p| p > 0) { Ok(()) } else { Err(no("The port is a number from 1 to 65535.")) }
}

/// The keys by which an SFTP server can be told from another, and a short form to compare by eye.
pub fn probe(host: &str, port: &str) -> Res<(String, String)> {
    valid(host, port)?;
    let scan = Command::new(ssh_tool("ssh-keyscan.exe")).args(["-T", "10", "-p", port, host]).creation_flags(HIDDEN_WINDOW).stdin(Stdio::null()).output().map_err(|_| no("Windows' OpenSSH client is missing. Turn it on in Windows Settings, Optional features."))?;
    let keys: String = String::from_utf8_lossy(&scan.stdout).lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).map(|l| format!("{l}\n")).collect();
    if keys.is_empty() {
        return Err(no("No SFTP server answers at this address."));
    }
    let mut child = Command::new(ssh_tool("ssh-keygen.exe")).args(["-l", "-f", "-"]).creation_flags(HIDDEN_WINDOW).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    if let Some(mut i) = child.stdin.take() {
        i.write_all(keys.as_bytes())?;
    }
    let out = child.wait_with_output()?;
    let short: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| Some(format!("{} {}", l.rsplit(['(', ')']).nth(1)?, l.split(' ').nth(1)?))).collect();
    Ok((keys, short.join("\n")))
}

/// Makes a connection and tries it. For a cloud account the browser opens to sign in.
pub fn add(wish: &Wish, progress: Progress) -> Res<String> {
    let name = wish.name.trim().to_string();
    if let Some(why) = crate::paths::bad_name(&name) {
        return Err(no(why));
    }
    let mut all = connections();
    if all.iter().any(|c| c.name.eq_ignore_ascii_case(&name)) {
        return Err(no(format!("There is already a connection called \"{name}\".")));
    }
    let id = format!("vynk{}", &random()?[..12]);
    let mut p = json!({});
    match wish.kind.as_str() {
        "sftp" | "ftp" => {
            valid(&wish.host, &wish.port)?;
            p = json!({ "host": wish.host, "port": wish.port, "user": wish.user, "pass": wish.password });
            if wish.kind == "sftp" {
                if wish.keys.trim().is_empty() {
                    return Err(no("The server's identity wasn't checked."));
                }
                let known = dir()?.join(format!("{id}.known"));
                std::fs::create_dir_all(dir()?)?;
                std::fs::write(&known, &wish.keys)?;
                p["known_hosts_file"] = known.to_string_lossy().into();
                if !wish.key.is_empty() {
                    p["key_file"] = wish.key.trim().trim_matches('"').into();
                    p["key_file_pass"] = p["pass"].take();
                }
            } else if wish.tls {
                p["explicit_tls"] = "true".into();
            }
            // an empty password must not be sent on as an encrypted empty one
            if let Some(o) = p.as_object_mut() {
                o.retain(|_, v| v.as_str().is_some_and(|s| !s.is_empty()));
            }
        }
        "drive" => {
            p["scope"] = "drive".into();
            if !wish.client.trim().is_empty() {
                p["client_id"] = wish.client.trim().into();
                p["client_secret"] = wish.secret.trim().into();
            }
        }
        "onedrive" | "dropbox" => {}
        _ => return Err(no("VynK Files doesn't know this kind of connection.")),
    }
    let cloud = !matches!(wish.kind.as_str(), "sftp" | "ftp");
    let made = long("config/create", json!({ "name": id, "type": wish.kind, "parameters": p, "opt": { "obscure": true, "nonInteractive": !cloud } }), progress);
    if cloud && matches!(made, Err(OpError::Cancelled)) {
        *DAEMON.lock() = None; // it would go on waiting for the browser
    }
    let tried = made.and_then(|()| long("operations/list", json!({ "fs": format!("{id}:"), "remote": "" }), progress));
    if let Err(e) = tried {
        let _ = call("config/delete", &json!({ "name": id }));
        let _ = std::fs::remove_file(dir()?.join(format!("{id}.known")));
        return Err(e);
    }
    all.push(Connection { name: name.clone(), kind: wish.kind.clone(), id });
    save(&all)?;
    Ok(name)
}

/// Forgets a connection. Nothing on the server or in the account changes.
pub fn remove(name: &str) -> Res<()> {
    let mut all = connections();
    let Some(i) = all.iter().position(|c| c.name == name) else { return Ok(()) };
    call("config/delete", &json!({ "name": all[i].id }))?;
    let c = all.remove(i);
    let _ = std::fs::remove_file(dir()?.join(format!("{}.known", c.id)));
    save(&all)
}

fn up(inside: &str) -> (&str, &str) {
    inside.rsplit_once('/').unwrap_or(("", inside))
}
fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() { name.into() } else { format!("{dir}/{name}") }
}

pub fn list(name: &str, inside: &str) -> Res<Vec<Entry>> {
    let fs = fs_of(name)?;
    let v = call("operations/list", &json!({ "fs": fs, "remote": inside, "opt": { "noMimeType": true } }))?;
    let mut out = Vec::new();
    let mut seen = SEEN.lock();
    let seen = seen.get_or_insert_default();
    if seen.len() > 200_000 {
        seen.clear();
    }
    let here = format!("{fs}{}", if inside.is_empty() { String::new() } else { format!("{inside}/") });
    seen.retain(|k, _| !k.strip_prefix(&here).is_some_and(|r| !r.contains('/')));
    for i in v["list"].as_array().into_iter().flatten() {
        let Some(n) = i["Name"].as_str().filter(|n| !n.contains('\\')) else { continue };
        let dir = i["IsDir"] == true;
        let modified = i["ModTime"].as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).map_or(i64::MIN / 2, |t| t.timestamp_millis());
        let size = i["Size"].as_u64().unwrap_or(0);
        seen.insert(format!("{here}{n}"), Seen { dir, size, modified });
        out.push(Entry { id: 0, name: n.into(), raw: None, size, modified, attrs: if dir { DIRECTORY } else { 0 }, folder: None, rank: 0, note: None });
    }
    Ok(out)
}

/// What is known of an item; its folder is read when it isn't known yet.
pub(crate) fn seen(name: &str, inside: &str) -> Res<Seen> {
    let key = format!("{}{inside}", fs_of(name)?);
    let look = || SEEN.lock().as_ref().and_then(|s| s.get(&key).copied());
    if let Some(s) = look() {
        return Ok(s);
    }
    list(name, up(inside).0)?;
    look().ok_or_else(|| no("This isn't on the server any more, or was moved."))
}

fn local(p: &Path) -> (String, String) {
    (p.parent().unwrap_or(Path::new("")).to_string_lossy().into_owned(), p.file_name().unwrap_or_default().to_string_lossy().into_owned())
}

/// Copies an item to the disk under exactly this path.
pub(crate) fn download(name: &str, inside: &str, to: &Path, progress: Progress) -> Res<()> {
    let fs = fs_of(name)?;
    if seen(name, inside)?.dir {
        return long("sync/copy", json!({ "srcFs": format!("{fs}{inside}"), "dstFs": to.to_string_lossy(), "createEmptySrcDirs": true }), progress);
    }
    let (dir, file) = local(to);
    long("operations/copyfile", json!({ "srcFs": fs, "srcRemote": inside, "dstFs": dir, "dstRemote": file }), progress)
}

/// Copies files and folders from the disk into a folder. What is there already stays: a new one gets another name.
pub fn upload(items: &[PathBuf], name: &str, dir: &str, progress: Progress) -> Res<()> {
    let fs = fs_of(name)?;
    let mut names = list(name, dir)?.into_iter().map(|e| e.name.to_lowercase()).collect();
    for p in items {
        let (from, file) = local(p);
        let to = join(dir, &crate::repack::free(&mut names, &file));
        if p.is_dir() {
            long("sync/copy", json!({ "srcFs": p.to_string_lossy(), "dstFs": format!("{fs}{to}"), "createEmptySrcDirs": true }), progress)?;
        } else {
            long("operations/copyfile", json!({ "srcFs": from, "srcRemote": file, "dstFs": fs, "dstRemote": to }), progress)?;
        }
    }
    Ok(())
}

/// Puts a file's new content in its place.
pub(crate) fn replace(name: &str, inside: &str, with: &Path, progress: Progress) -> Res<()> {
    let (from, file) = local(with);
    long("operations/copyfile", json!({ "srcFs": from, "srcRemote": file, "dstFs": fs_of(name)?, "dstRemote": inside }), progress)
}

pub fn new_folder(name: &str, inside: &str) -> Res<()> {
    call("operations/mkdir", &json!({ "fs": fs_of(name)?, "remote": inside })).map(drop)
}

pub fn rename(name: &str, inside: &str, new: &str, progress: Progress) -> Res<()> {
    let (fs, dir) = (fs_of(name)?, up(inside).0);
    let was = seen(name, inside)?;
    if list(name, dir)?.iter().any(|e| e.name == new) {
        return Err(no(format!("\"{new}\" already exists in this folder.")));
    }
    let to = join(dir, new);
    if was.dir {
        long("sync/move", json!({ "srcFs": format!("{fs}{inside}"), "dstFs": format!("{fs}{to}"), "createEmptySrcDirs": true, "deleteEmptySrcDirs": true }), progress)
    } else {
        long("operations/movefile", json!({ "srcFs": fs, "srcRemote": inside, "dstFs": fs, "dstRemote": to }), progress)
    }
}

pub fn delete(name: &str, inside: &str, progress: Progress) -> Res<()> {
    if inside.is_empty() {
        return Err(no("A whole connection can't be deleted."));
    }
    let what = if seen(name, inside)?.dir { "operations/purge" } else { "operations/deletefile" };
    long(what, json!({ "fs": fs_of(name)?, "remote": inside }), progress)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::away::{self, Act};
    use crate::ops::Ui;
    use std::fs;

    /// The real download, 32 MB: `cargo test -p vynk-core -- --ignored`.
    #[test]
    #[ignore = "needs the internet"]
    fn fetches_the_helper() {
        let d = tempfile::tempdir().unwrap();
        let to = d.path().join("rclone.exe");
        let mut most = 0;
        fetch_helper(&to, &mut |done, _| {
            most = done;
            true
        })
        .unwrap();
        assert!(most > 30_000_000 && to.metadata().unwrap().len() > 80_000_000);
        assert!(matches!(fetch_helper(&d.path().join("other.exe"), &mut |_, _| false), Err(OpError::Cancelled)));
    }

    /// Against rclone's own SFTP and FTP servers on this PC. Runs when `VYNK_RCLONE` says where rclone is.
    #[test]
    fn servers() {
        let Some(exe) = std::env::var_os("VYNK_RCLONE") else { return println!("skipped: no rclone") };
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s.replace('/', "\\"));
        fs::create_dir_all(p("srv/docs")).unwrap();
        fs::write(p("srv/docs/ünï a.txt"), "hello").unwrap();
        fs::write(p("plain.conf"), "").unwrap();
        fs::write(p("up.txt"), "up").unwrap();
        fs::create_dir_all(p("folder/in")).unwrap();
        fs::write(p("folder/in/x"), "x").unwrap();
        start(p("data"));
        let port = || std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port().to_string();
        struct Kill(Child);
        impl Drop for Kill {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        for kind in ["sftp", "ftp"] {
            let port = port();
            let serve = || Kill(Command::new(&exe).arg("--config").arg(p("plain.conf")).args(["serve", kind]).arg(p("srv")).args(["--addr", &format!("127.0.0.1:{port}"), "--user", "u", "--pass", "p", "--dir-cache-time", "0s"]).stderr(Stdio::null()).spawn().unwrap());
            let server = serve();
            while std::net::TcpStream::connect(format!("127.0.0.1:{port}")).is_err() {
                std::thread::sleep(Duration::from_millis(50));
            }
            let keys = if kind == "sftp" { probe("127.0.0.1", &port).unwrap() } else { Default::default() };
            assert_eq!(keys.1.contains("SHA256:"), kind == "sftp", "{keys:?}");
            // a name that is a drive letter must not lead to that drive
            let wish = Wish { name: "C".into(), kind: kind.into(), host: "127.0.0.1".into(), port: port.clone(), user: "u".into(), password: "wrong".into(), keys: keys.0.clone(), ..Default::default() };
            let e = add(&wish, &mut |_, _| true).unwrap_err().to_string();
            assert!(e.contains("password"), "{e}");
            assert!(connections().is_empty());
            add(&Wish { password: "p".into(), ..wish.clone() }, &mut |_, _| true).unwrap();
            assert!(add(&Wish { password: "p".into(), ..wish.clone() }, &mut |_, _| true).is_err(), "the name is taken");
            let conf = fs::read_to_string(p("data/connections.conf")).unwrap();
            assert!(conf.contains("RCLONE_ENCRYPT") && !conf.contains("127.0.0.1"));

            let top = PathBuf::from(format!(r"{ROOT}\C"));
            let names = |dir: &str| {
                let mut n: Vec<String> = away::list(&top.join(dir)).unwrap().unwrap_or_else(|e| panic!("{kind} {dir}: {e}")).into_iter().map(|e| e.name).collect();
                n.sort();
                n
            };
            let act = |a: Act| away::act(a, Ui::Silent, &mut |_, _| true).unwrap_or_else(|e| panic!("{kind}: {e}"));
            assert_eq!(names(""), ["docs"]);
            assert_eq!(names("docs"), ["ünï a.txt"]);
            let file = top.join(r"docs\ünï a.txt");
            let copy = away::look(&file, &mut |_, _| true).unwrap();
            assert_eq!(fs::read_to_string(&copy).unwrap(), "hello");
            act(Act::Add(vec![p("up.txt"), p("folder")], top.join("docs")));
            act(Act::Add(vec![p("up.txt")], top.join("docs")));
            assert_eq!(names("docs"), ["folder", "up (2).txt", "up.txt", "ünï a.txt"]);
            assert_eq!(fs::read_to_string(p("srv/docs/folder/in/x")).unwrap(), "x");
            act(Act::Rename(top.join(r"docs\folder"), "renamed".into()));
            act(Act::Rename(top.join(r"docs\up.txt"), "down.txt".into()));
            act(Act::Folder(top.join(r"docs\new")));
            assert!(away::act(Act::Rename(top.join(r"docs\down.txt"), "new".into()), Ui::Silent, &mut |_, _| true).is_err());
            assert_eq!(names("docs"), ["down.txt", "new", "renamed", "up (2).txt", "ünï a.txt"]);
            let got = away::borrow(&[top.join(r"docs\renamed"), top.join(r"docs\down.txt")], &mut |_, _| true).unwrap();
            assert!(got[0].join("in").join("x").is_file() && fs::read_to_string(&got[1]).unwrap() == "up");
            act(Act::Delete(vec![top.join(r"docs\renamed"), top.join(r"docs\new"), top.join(r"docs\down.txt"), top.join(r"docs\up (2).txt")]));
            assert_eq!(names("docs"), ["ünï a.txt"]);

            // opened, saved, and brought back
            away::opened(&copy, &file);
            fs::write(&copy, "hello again").unwrap();
            assert!(away::saved().is_empty());
            let told = away::saved();
            assert_eq!(told.iter().map(|t| t.1.clone()).collect::<Vec<_>>(), [file.clone()]);
            away::bring_back(told[0].0, Ui::Silent, &mut |_, _| true).unwrap();
            assert_eq!(fs::read_to_string(p("srv/docs/ünï a.txt")).unwrap(), "hello again");
            // someone else changes it: ours doesn't go over it
            fs::write(p("srv/docs/ünï a.txt"), "from somebody else").unwrap();
            assert!(away::bring_back(told[0].0, Ui::Silent, &mut |_, _| true).is_err());
            assert_eq!(fs::read_to_string(p("srv/docs/ünï a.txt")).unwrap(), "from somebody else");
            fs::write(p("srv/docs/ünï a.txt"), "hello").unwrap();

            if kind == "sftp" {
                // another server at the same address
                let known = fs::read_dir(p("data")).unwrap().flatten().find(|e| e.file_name().to_string_lossy().ends_with(".known")).unwrap().path();
                let good = fs::read_to_string(&known).unwrap();
                let other = "AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
                fs::write(&known, format!("[127.0.0.1]:{port} ssh-ed25519 {other}\n")).unwrap();
                *DAEMON.lock() = None;
                let e = away::list(&top).unwrap().unwrap_err();
                assert!(e.contains("identity has changed"), "{e}");
                fs::write(&known, good).unwrap();
            }
            drop(server);
            *DAEMON.lock() = None;
            let e = away::list(&top).unwrap().unwrap_err();
            assert!(e.contains("can't be reached"), "{e}");
            remove("C").unwrap();
            assert!(connections().is_empty());
            fs::remove_dir_all(p("srv/docs")).unwrap();
            fs::create_dir_all(p("srv/docs")).unwrap();
            fs::write(p("srv/docs/ünï a.txt"), "hello").unwrap();
        }
        *DAEMON.lock() = None;
    }
}
