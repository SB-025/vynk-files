//! Sending files to the user's other PCs on the same network, straight from one to the other.
//!
//! Off until it is turned on. Two PCs are paired once, by comparing a code of six digits on both. From then on they know each
//! other by their keys, everything between them is encrypted (Noise XX: X25519, ChaCha20-Poly1305), and every delivery is
//! still asked about on the receiving side. What arrives is put into a folder of its own first and gets its place only when all
//! of it is there; nothing that exists is ever replaced.
//!
//! The code can't be forced by somebody in between: the answering side commits to a random number before it learns the
//! other's, so there is one try in a million, and both users see it fail.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::archive::{Progress, gather, named};
use crate::ops::OpError;
use crate::paths::{bad_name, verbatim};
use crate::remote::{random, sealed};

/// Where PCs listen and call. When it is taken, listening goes elsewhere and the call says where.
const PORT: u16 = 47_820;
const PATTERN: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";
const PROLOGUE: &[u8] = b"VynK Files nearby 1";
const CALL: &[u8] = b"VYNK1";
/// The most that fits in one encrypted message.
const PIECE: usize = 65_535 - 16 - 1;
/// How long a user has to answer.
const ANSWER: Duration = Duration::from_secs(120);
const QUICK: Duration = Duration::from_secs(10);
const MOST_FILES: usize = 200_000;

type Res<T> = Result<T, OpError>;
fn no(s: impl Into<String>) -> OpError {
    OpError::Refused(s.into())
}
fn lost(_: std::io::Error) -> OpError {
    no("The connection to the other PC was lost.")
}
fn broken<E>(_: E) -> OpError {
    no("The other PC's answer couldn't be understood. Both need the same version of VynK Files.")
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Question {
    /// Whether the other PC shows the same code.
    Pair { name: String, code: String },
    /// Whether to take these files.
    Take { name: String, files: usize, bytes: u64, first: Vec<String> },
}

/// The app around it: asks the user and shows what goes on.
pub trait Host: Send + Sync {
    /// Waits for the user's answer, for a while; no answer is a no.
    fn ask(&self, q: Question) -> bool;
    /// Files are arriving. The answer reports how far it is and says whether to go on; it is dropped at the end.
    fn receiving(&self, from: &str) -> Box<dyn FnMut(u64, u64) -> bool>;
    /// What came of it: the items that are new.
    fn received(&self, from: &str, result: Res<Vec<PathBuf>>);
}

#[derive(Clone, Serialize, Deserialize)]
struct Peer {
    key: Vec<u8>,
    name: String,
    last: Option<SocketAddr>,
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    on: bool,
    name: String,
    folder: PathBuf,
    /// Our own key, which only this Windows user can read.
    secret: Vec<u8>,
    public: Vec<u8>,
    peers: Vec<Peer>,
}

#[derive(Clone, Serialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub paired: bool,
    /// Where it is now, when it is there.
    pub address: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct State {
    pub on: bool,
    pub name: String,
    pub folder: PathBuf,
    pub address: Option<String>,
    pub devices: Vec<Device>,
}

/// What a PC calls into the network. It proves nothing: who it really is shows when they talk.
#[derive(Serialize, Deserialize)]
struct Call {
    id: String,
    name: String,
    port: u16,
}

struct Heard {
    name: String,
    at: SocketAddr,
    when: Instant,
}

#[derive(Default)]
struct Running {
    stop: Arc<AtomicBool>,
    address: Option<SocketAddr>,
}

pub struct Nearby {
    file: PathBuf,
    host: Arc<dyn Host>,
    /// When trying things out: only this PC itself, and no calls into the network.
    alone: bool,
    kept: Mutex<Kept>,
    heard: Mutex<HashMap<String, Heard>>,
    running: Mutex<Option<Running>>,
    pairing: AtomicBool,
    guests: AtomicUsize,
    /// Who was turned down, so that nobody can ask again and again.
    refused: Mutex<HashMap<IpAddr, Instant>>,
}

fn id_of(key: &[u8]) -> String {
    Sha256::digest(key)[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// A name as it may be shown: other PCs can send anything.
fn clean(name: &str) -> String {
    let s: String = name.chars().filter(|c| !c.is_control() && !('\u{200b}'..='\u{202e}').contains(c) && !('\u{2066}'..='\u{2069}').contains(c)).take(40).collect();
    if s.trim().is_empty() { "A PC".into() } else { s.trim().into() }
}

// ---------------------------------------------------------------- the line between two PCs

/// An encrypted line. Reading gives up when it is told to stop or time is up, also in the middle of a message.
struct Line<'a> {
    tcp: TcpStream,
    noise: snow::TransportState,
    go_on: &'a mut dyn FnMut() -> bool,
    buf: Vec<u8>,
    out: Vec<u8>,
}

fn read_all(tcp: &mut TcpStream, buf: &mut [u8], go_on: &mut dyn FnMut() -> bool, limit: Duration) -> Res<()> {
    let (mut at, mut last) = (0, Instant::now());
    while at < buf.len() {
        match tcp.read(&mut buf[at..]) {
            Ok(0) => return Err(no("The other PC ended the connection.")),
            Ok(n) => (at, last) = (at + n, Instant::now()),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {
                if !go_on() {
                    return Err(OpError::Cancelled);
                }
                if last.elapsed() > limit {
                    return Err(no("The other PC doesn't answer any more."));
                }
            }
            Err(e) => return Err(lost(e)),
        }
    }
    Ok(())
}

fn read_piece(tcp: &mut TcpStream, buf: &mut Vec<u8>, go_on: &mut dyn FnMut() -> bool, limit: Duration) -> Res<()> {
    let mut len = [0; 2];
    read_all(tcp, &mut len, go_on, limit)?;
    buf.resize(usize::from(u16::from_be_bytes(len)), 0);
    read_all(tcp, buf, go_on, limit)
}

fn write_piece(tcp: &mut TcpStream, data: &[u8]) -> Res<()> {
    let len = u16::try_from(data.len()).map_err(broken)?;
    let mut all = Vec::with_capacity(data.len() + 2);
    all.extend_from_slice(&len.to_be_bytes());
    all.extend_from_slice(data);
    tcp.write_all(&all).map_err(lost)
}

const TEXT: u8 = 1;
const DATA: u8 = 2;

impl<'a> Line<'a> {
    /// Shakes hands. Returns the line, the other's key, and what both have in common.
    fn new(mut tcp: TcpStream, secret: &[u8], calling: bool, go_on: &'a mut dyn FnMut() -> bool) -> Res<(Self, Vec<u8>, Vec<u8>)> {
        tcp.set_nodelay(true).and_then(|()| tcp.set_read_timeout(Some(Duration::from_millis(250)))).and_then(|()| tcp.set_write_timeout(Some(Duration::from_secs(30)))).map_err(lost)?;
        let make = || {
            let b = snow::Builder::new(PATTERN.parse()?).local_private_key(secret)?.prologue(PROLOGUE)?;
            if calling { b.build_initiator() } else { b.build_responder() }
        };
        let mut hand = make().map_err(broken)?;
        let (mut buf, mut out) = (Vec::new(), vec![0; 65_535]);
        while !hand.is_handshake_finished() {
            if hand.is_my_turn() {
                let n = hand.write_message(&[], &mut out).map_err(broken)?;
                write_piece(&mut tcp, &out[..n])?;
            } else {
                read_piece(&mut tcp, &mut buf, go_on, QUICK)?;
                hand.read_message(&buf, &mut out).map_err(broken)?;
            }
        }
        let common = hand.get_handshake_hash().to_vec();
        let other = hand.get_remote_static().ok_or_else(|| broken(()))?.to_vec();
        let noise = hand.into_transport_mode().map_err(broken)?;
        Ok((Self { tcp, noise, go_on, buf, out }, other, common))
    }

    fn send(&mut self, kind: u8, data: &[u8]) -> Res<()> {
        let mut plain = Vec::with_capacity(data.len() + 1);
        plain.push(kind);
        plain.extend_from_slice(data);
        let n = self.noise.write_message(&plain, &mut self.out).map_err(broken)?;
        write_piece(&mut self.tcp, &self.out[..n])
    }

    /// The next message: its kind and what is in it.
    fn next(&mut self, limit: Duration) -> Res<(u8, &[u8])> {
        read_piece(&mut self.tcp, &mut self.buf, self.go_on, limit)?;
        let n = self.noise.read_message(&self.buf, &mut self.out).map_err(broken)?;
        if n == 0 { Err(broken(())) } else { Ok((self.out[0], &self.out[1..n])) }
    }

    /// Whether the other says something while we are the one to talk.
    fn interrupted(&self) -> bool {
        let r = self.tcp.set_nonblocking(true).and_then(|()| self.tcp.peek(&mut [0]));
        let _ = self.tcp.set_nonblocking(false);
        r.is_ok()
    }

    /// Lets what is still on its way arrive, or our last words would be lost with it.
    fn hang_up(&mut self) {
        let _ = self.tcp.shutdown(std::net::Shutdown::Write);
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            match self.tcp.read(&mut self.out) {
                Ok(1..) => {}
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                _ => return,
            }
        }
    }

    /// Something of any length: how long it is, then all of it.
    fn say<T: Serialize>(&mut self, what: &T) -> Res<()> {
        let all = serde_json::to_vec(what).map_err(broken)?;
        self.send(TEXT, &(all.len() as u32).to_be_bytes())?;
        all.chunks(PIECE).try_for_each(|c| self.send(TEXT, c))
    }

    fn hear<T: for<'d> Deserialize<'d>>(&mut self, limit: Duration, most: usize) -> Res<T> {
        let (kind, len) = self.next(limit)?;
        let len = <[u8; 4]>::try_from(len).map(|l| u32::from_be_bytes(l) as usize).map_err(broken)?;
        if kind != TEXT || len > most {
            return Err(broken(()));
        }
        let mut all = Vec::new();
        while all.len() < len {
            let (kind, part) = self.next(QUICK)?;
            if kind != TEXT || part.is_empty() {
                return Err(broken(()));
            }
            all.extend_from_slice(part);
        }
        serde_json::from_slice(&all).map_err(broken)
    }
}

#[derive(Serialize, Deserialize)]
enum Wish {
    Pair { name: String },
    Send { name: String, files: Vec<File>, first: Vec<String> },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct File {
    /// With `/` between folders.
    path: String,
    /// None for a folder.
    size: Option<u64>,
    modified: i64,
    /// It came from the internet, and Windows is to know that there too.
    marked: bool,
}

#[derive(Serialize, Deserialize)]
enum Answer {
    Yes,
    No(String),
}

fn mark(p: &Path) -> PathBuf {
    let mut s = verbatim(p).into_os_string();
    s.push(":Zone.Identifier");
    s.into()
}

fn six(common: &[u8], a: &[u8], b: &[u8]) -> String {
    let h = Sha256::new().chain_update(b"code").chain_update(common).chain_update(a).chain_update(b).finalize();
    let n = u64::from_be_bytes(h[..8].try_into().unwrap_or_default()) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}
fn commitment(common: &[u8], b: &[u8]) -> Vec<u8> {
    Sha256::new().chain_update(b"commit").chain_update(common).chain_update(b).finalize().to_vec()
}

/// The path of a file that is offered, if it is one that stays in its folder.
fn inside(path: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in path.split('/') {
        if bad_name(part).is_some() || !Path::new(part).components().all(|c| matches!(c, Component::Normal(_))) {
            return None;
        }
        out.push(part);
    }
    Some(out)
}

/// Gives an item its place under the first free name.
fn place(from: &Path, dir: &Path, name: &str) -> Res<PathBuf> {
    let (stem, dot) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !from.is_dir() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    for n in 1..1000 {
        let to = dir.join(if n == 1 { name.to_string() } else { format!("{stem} ({n}){dot}") });
        if std::fs::symlink_metadata(verbatim(&to)).is_ok() {
            continue;
        }
        match crate::undo::put_back(&to, from, crate::ops::Ui::Silent) {
            Ok(()) => return Ok(to),
            Err(_) if std::fs::symlink_metadata(verbatim(&to)).is_ok() => {}
            Err(e) => return Err(e),
        }
    }
    Err(no("There are too many files of that name already."))
}

/// A folder of ours that goes when we are done with it.
struct Room(PathBuf);
impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(verbatim(&self.0));
    }
}

/// One at a time.
struct Turn<'a>(&'a AtomicBool);
impl<'a> Turn<'a> {
    fn take(of: &'a AtomicBool) -> Res<Self> {
        if of.swap(true, Ordering::SeqCst) { Err(no("Another pairing is still going on.")) } else { Ok(Self(of)) }
    }
}
impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl Nearby {
    pub fn start(file: PathBuf, folder: PathBuf, host: Arc<dyn Host>) -> Arc<Self> {
        let mut kept: Kept = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if kept.name.is_empty() {
            kept.name = clean(&std::env::var("COMPUTERNAME").unwrap_or_default());
        }
        if !kept.folder.is_absolute() {
            kept.folder = folder;
        }
        let on = kept.on;
        let me = Arc::new(Self {
            file,
            host,
            alone: crate::places::practice().is_some() || cfg!(test),
            kept: Mutex::new(kept),
            heard: Mutex::default(),
            running: Mutex::default(),
            pairing: AtomicBool::new(false),
            guests: AtomicUsize::new(0),
            refused: Mutex::default(),
        });
        if on {
            let _ = me.listen();
        }
        me
    }

    fn save(&self, k: &Kept) -> Res<()> {
        if let Some(d) = self.file.parent() {
            std::fs::create_dir_all(d)?;
        }
        let new = self.file.with_extension("new");
        std::fs::write(&new, serde_json::to_vec(k).map_err(broken)?)?;
        Ok(std::fs::rename(new, &self.file)?)
    }

    pub fn state(&self) -> State {
        let k = self.kept.lock();
        let mut heard = self.heard.lock();
        heard.retain(|_, h| h.when.elapsed() < Duration::from_secs(20));
        let mut devices: Vec<Device> = k.peers.iter().map(|p| (id_of(&p.key), p)).map(|(id, p)| Device { address: heard.get(&id).map(|h| h.at.to_string()), name: heard.get(&id).map_or(&p.name, |h| &h.name).clone(), id, paired: true }).collect();
        let known: HashSet<String> = devices.iter().map(|d| d.id.clone()).collect();
        let mut others: Vec<Device> = heard.iter().filter(|(id, _)| !known.contains(*id)).map(|(id, h)| Device { id: id.clone(), name: h.name.clone(), paired: false, address: Some(h.at.to_string()) }).collect();
        others.sort_by(|a, b| a.name.cmp(&b.name));
        devices.extend(others);
        State { on: k.on, name: k.name.clone(), folder: k.folder.clone(), address: self.running.lock().as_ref().and_then(|r| r.address).map(|a| a.to_string()), devices }
    }

    pub fn set(self: &Arc<Self>, on: bool, name: &str, folder: &Path) -> Res<()> {
        if !folder.is_dir() || crate::away::is_place(folder) {
            return Err(no("Choose a folder on this PC for what arrives."));
        }
        {
            let mut k = self.kept.lock();
            if on && k.secret.is_empty() {
                let pair = snow::Builder::new(PATTERN.parse().map_err(broken)?).generate_keypair().map_err(broken)?;
                k.secret = sealed(&pair.private, false)?;
                k.public = pair.public;
            }
            (k.on, k.name, k.folder) = (on, clean(name), folder.into());
            self.save(&k)?;
        }
        let runs = self.running.lock().is_some();
        if on && !runs {
            return self.listen();
        }
        if !on && let Some(r) = self.running.lock().take() {
            r.stop.store(true, Ordering::Relaxed);
            self.heard.lock().clear();
        }
        Ok(())
    }

    /// Forgets a PC. It has to be paired again before it can send anything.
    pub fn forget(&self, id: &str) -> Res<()> {
        let mut k = self.kept.lock();
        k.peers.retain(|p| id_of(&p.key) != id);
        self.save(&k)
    }

    fn secret(&self) -> Res<Vec<u8>> {
        let k = self.kept.lock();
        if !k.on { Err(no("Turn on sending between PCs first.")) } else { sealed(&k.secret, true) }
    }

    // ---------------------------------------------------------------- listening and calling

    fn listen(self: &Arc<Self>) -> Res<()> {
        let any: IpAddr = if self.alone { [127, 0, 0, 1].into() } else { [0, 0, 0, 0].into() };
        let door = TcpListener::bind((any, if self.alone { 0 } else { PORT })).or_else(|_| TcpListener::bind((any, 0)))?;
        door.set_nonblocking(true)?;
        let port = door.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let here = if self.alone { Some(any) } else { own_address() };
        *self.running.lock() = Some(Running { stop: stop.clone(), address: here.map(|ip| SocketAddr::new(ip, port)) });
        let (me, halt) = (Arc::downgrade(self), stop.clone());
        std::thread::spawn(move || {
            while !halt.load(Ordering::Relaxed) {
                match door.accept() {
                    Ok((tcp, from)) => {
                        let Some(me) = me.upgrade() else { return };
                        if me.guests.fetch_add(1, Ordering::SeqCst) >= 8 || tcp.set_nonblocking(false).is_err() {
                            me.guests.fetch_sub(1, Ordering::SeqCst);
                            continue;
                        }
                        std::thread::spawn(move || {
                            let _ = me.guest(tcp, from);
                            me.guests.fetch_sub(1, Ordering::SeqCst);
                        });
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(150)),
                }
                if me.strong_count() == 0 {
                    return;
                }
            }
        });
        if self.alone {
            return Ok(());
        }
        let me = Arc::downgrade(self);
        // without this PCs don't find each other by themselves, but an address can still be typed
        let Ok(ear) = UdpSocket::bind((any, PORT)) else { return Ok(()) };
        ear.set_read_timeout(Some(Duration::from_millis(500)))?;
        std::thread::spawn(move || {
            let mut last: Option<Instant> = None;
            let mut buf = [0; 1024];
            while !stop.load(Ordering::Relaxed) {
                let Some(me) = me.upgrade() else { return };
                let mine = me.call(port);
                if last.is_none_or(|l| l.elapsed() > Duration::from_secs(4)) {
                    last = Some(Instant::now());
                    // the network may have changed
                    let ip = own_address();
                    if let Some(r) = me.running.lock().as_mut() {
                        r.address = ip.map(|ip| SocketAddr::new(ip, port));
                    }
                    if let Some(ip) = ip
                        && let Ok(mouth) = UdpSocket::bind((ip, 0))
                        && mouth.set_broadcast(true).is_ok()
                    {
                        let _ = mouth.send_to(&mine, (IpAddr::from([255, 255, 255, 255]), PORT));
                    }
                }
                if let Ok((n, from)) = ear.recv_from(&mut buf)
                    && me.heard_call(&buf[..n], from)
                {
                    // the other may not hear calls to all: answer it alone
                    let _ = ear.send_to(&mine, (from.ip(), PORT));
                }
            }
        });
        Ok(())
    }

    fn call(&self, port: u16) -> Vec<u8> {
        let k = self.kept.lock();
        let mut out = CALL.to_vec();
        out.extend(serde_json::to_vec(&Call { id: id_of(&k.public), name: k.name.clone(), port }).unwrap_or_default());
        out
    }

    /// Notes who is there. True when they are new.
    fn heard_call(&self, data: &[u8], from: SocketAddr) -> bool {
        let Some(c) = data.strip_prefix(CALL).and_then(|d| serde_json::from_slice::<Call>(d).ok()) else { return false };
        if c.port == 0 || c.id.len() != 16 || !c.id.bytes().all(|b| b.is_ascii_hexdigit()) || c.id == id_of(&self.kept.lock().public) {
            return false;
        }
        let mut all = self.heard.lock();
        if all.len() > 100 {
            all.retain(|_, h| h.when.elapsed() < Duration::from_secs(20));
            if all.len() > 100 {
                return false;
            }
        }
        all.insert(c.id, Heard { name: clean(&c.name), at: SocketAddr::new(from.ip(), c.port), when: Instant::now() }).is_none()
    }

    fn reach(&self, to: &str) -> Res<(TcpStream, SocketAddr)> {
        let to = to.trim();
        let all: Vec<SocketAddr> = if to.contains(':') { to.to_socket_addrs() } else { (to, PORT).to_socket_addrs() }.map_err(|_| no("There is no PC at this address."))?.collect();
        for a in all {
            if let Ok(tcp) = TcpStream::connect_timeout(&a, Duration::from_secs(4)) {
                return Ok((tcp, a));
            }
        }
        Err(no("The other PC can't be reached. Is VynK Files open there, with sending between PCs turned on, and is it on the same network?"))
    }

    // ---------------------------------------------------------------- pairing

    /// Pairs with the PC at an address. False when it was called off.
    pub fn pair(&self, to: &str, go_on: &mut dyn FnMut() -> bool) -> Res<bool> {
        let _turn = Turn::take(&self.pairing)?;
        let secret = self.secret()?;
        let name = self.kept.lock().name.clone();
        let (tcp, at) = self.reach(to)?;
        let (mut line, key, common) = Line::new(tcp, &secret, true, go_on)?;
        line.say(&Wish::Pair { name })?;
        let theirs = match line.hear::<Result<String, String>>(QUICK, 1000)? {
            Ok(n) => clean(&n),
            Err(why) => return Err(no(why)),
        };
        let promise: Vec<u8> = line.hear(QUICK, 1000)?;
        let a = random()?;
        line.say(&a)?;
        let b: String = line.hear(QUICK, 1000)?;
        if commitment(&common, b.as_bytes()) != promise {
            return Err(broken(()));
        }
        self.agree(&mut line, key, theirs, six(&common, a.as_bytes(), b.as_bytes()), Some(at))
    }

    /// Both users look at the code; only two times yes makes a pair.
    fn agree(&self, line: &mut Line, key: Vec<u8>, name: String, code: String, at: Option<SocketAddr>) -> Res<bool> {
        let mine = self.host.ask(Question::Pair { name: name.clone(), code });
        line.say(&mine)?;
        if !mine {
            return Ok(false);
        }
        if !line.hear::<bool>(ANSWER + QUICK, 100)? {
            return Err(no(format!("{name} said no.")));
        }
        let mut k = self.kept.lock();
        k.peers.retain(|p| p.key != key);
        k.peers.push(Peer { key, name, last: at });
        self.save(&k)?;
        Ok(true)
    }

    /// Somebody has called on us.
    fn guest(&self, tcp: TcpStream, from: SocketAddr) -> Res<()> {
        let secret = self.secret()?;
        let stop = self.running.lock().as_ref().map(|r| r.stop.clone()).unwrap_or_default();
        let mut go_on = || !stop.load(Ordering::Relaxed);
        let (mut line, key, common) = Line::new(tcp, &secret, false, &mut go_on)?;
        let (known, me) = {
            let k = self.kept.lock();
            (k.peers.iter().find(|p| p.key == key).map(|p| p.name.clone()), k.name.clone())
        };
        // the long list of files is only heard from those we know
        match line.hear::<Wish>(QUICK, if known.is_some() { 64 << 20 } else { 1000 })? {
            Wish::Pair { name } => {
                let soon = self.refused.lock().get(&from.ip()).is_some_and(|t| t.elapsed() < Duration::from_secs(30));
                let turn = if soon { Err(no("The other PC said no. Try again in half a minute.")) } else { Turn::take(&self.pairing) };
                let _turn = match turn {
                    Ok(t) => t,
                    Err(e) => return line.say(&Err::<String, String>(e.to_string())),
                };
                line.say(&Ok::<String, String>(me))?;
                let b = random()?;
                line.say(&commitment(&common, b.as_bytes()))?;
                let a: String = line.hear(QUICK, 1000)?;
                line.say(&b)?;
                let r = self.agree(&mut line, key, clean(&name), six(&common, a.as_bytes(), b.as_bytes()), None);
                if !matches!(r, Ok(true)) {
                    self.refused.lock().insert(from.ip(), Instant::now());
                }
                r.map(|_| ())
            }
            Wish::Send { files, first, .. } => {
                let Some(name) = known else {
                    return line.say(&Answer::No("The two PCs aren't paired any more. Pair them again.".into()));
                };
                let r = self.take(&mut line, &name, files, first);
                self.host.received(&name, r);
                Ok(())
            }
        }
    }

    // ---------------------------------------------------------------- files

    /// Sends items to a paired PC. False when it was called off here; what the other says no to is an error.
    pub fn send(&self, id: &str, items: &[PathBuf], progress: Progress) -> Res<bool> {
        let secret = self.secret()?;
        let (me, peer) = {
            let k = self.kept.lock();
            (k.name.clone(), k.peers.iter().find(|p| id_of(&p.key) == id).cloned().ok_or_else(|| no("The two PCs aren't paired any more. Pair them again."))?)
        };
        let list = named(items);
        let first = list.iter().take(5).map(|i| i.1.clone()).collect();
        let all = match gather(&list, progress) {
            Err(crate::archive::ZipError::Cancelled) => return Ok(false),
            r => r.map_err(|e| no(e.to_string()))?,
        };
        if all.len() > MOST_FILES {
            return Err(no("These are too many files at once. Pack them into an archive and send that."));
        }
        let files: Vec<File> = all.iter().map(|i| File { path: i.inside.clone(), size: i.size, modified: i.modified, marked: i.size.is_some() && std::fs::metadata(mark(&i.from)).is_ok() }).collect();
        let total: u64 = files.iter().filter_map(|f| f.size).sum();
        let at = self.heard.lock().get(id).map(|h| h.at).or(peer.last).ok_or_else(|| no("The other PC isn't there. Open VynK Files on it."))?;
        let (tcp, at) = self.reach(&at.to_string())?;
        let done = AtomicU64::new(0);
        let progress = Mutex::new(progress);
        let mut go_on = || (progress.lock())(done.load(Ordering::Relaxed), total);
        let (mut line, key, _) = Line::new(tcp, &secret, true, &mut go_on)?;
        if key != peer.key {
            return Err(no("Another PC answered in its place, so nothing was sent."));
        }
        if peer.last != Some(at) {
            let mut k = self.kept.lock();
            k.peers.iter_mut().filter(|p| p.key == key).for_each(|p| p.last = Some(at));
            let _ = self.save(&k);
        }
        let r = (|| {
            line.say(&Wish::Send { name: me, files, first })?;
            if let Answer::No(why) = line.hear(ANSWER + QUICK, 10_000)? {
                return Err(no(why));
            }
            let mut buf = vec![0; PIECE];
            let mut pieces = 0u32;
            for i in all.iter().filter(|i| i.size.is_some()) {
                let gone = |e: std::io::Error| no(format!("\"{}\" can't be read, so nothing was sent: {e}", i.inside));
                let mut f = std::fs::File::open(verbatim(&i.from)).map_err(gone)?;
                let mut left = i.size.unwrap_or(0);
                while left > 0 {
                    if pieces % 16 == 0 && line.interrupted() {
                        return Err(no("It was stopped on the other PC."));
                    }
                    pieces = pieces.wrapping_add(1);
                    let want = left.min(PIECE as u64) as usize;
                    let n = f.read(&mut buf[..want]).map_err(gone)?;
                    if n == 0 {
                        return Err(no(format!("\"{}\" became shorter meanwhile, so nothing was sent.", i.inside)));
                    }
                    line.send(DATA, &buf[..n])?;
                    left -= n as u64;
                    done.fetch_add(n as u64, Ordering::Relaxed);
                    if !(line.go_on)() {
                        return Err(OpError::Cancelled);
                    }
                }
            }
            match line.hear(ANSWER, 10_000)? {
                Answer::Yes => Ok(true),
                Answer::No(why) => Err(no(why)),
            }
        })();
        match r {
            Err(OpError::Cancelled) => Ok(false),
            // the other side may have said why before it hung up
            Err(e) => match line.hear::<Answer>(Duration::from_secs(1), 10_000) {
                Ok(Answer::No(why)) => Err(no(why)),
                _ => Err(e),
            },
            r => r,
        }
    }

    fn take(&self, line: &mut Line, from: &str, files: Vec<File>, first: Vec<String>) -> Res<Vec<PathBuf>> {
        let refuse = |line: &mut Line, why: &str| {
            let _ = line.say(&Answer::No(why.into()));
            no(why)
        };
        let paths: Option<Vec<PathBuf>> = files.iter().map(|f| inside(&f.path)).collect();
        let total = files.iter().filter_map(|f| f.size).try_fold(0u64, u64::checked_add);
        let (Some(paths), Some(total), false) = (paths, total, files.is_empty() || files.len() > MOST_FILES) else {
            return Err(refuse(line, "One of the names can't be used on the other PC, so nothing was sent."));
        };
        let folder = self.kept.lock().folder.clone();
        if crate::fastcopy::room(&folder).is_none_or(|free| free < total.saturating_add(100 << 20)) {
            return Err(refuse(line, "There isn't enough room on the other PC."));
        }
        let count = files.iter().filter(|f| f.size.is_some()).count();
        if !self.host.ask(Question::Take { name: from.into(), files: count, bytes: total, first: first.iter().take(5).map(|f| clean(f)).collect() }) {
            let _ = line.say(&Answer::No("The other PC said no.".into()));
            return Err(OpError::Cancelled);
        }
        let room = Room(folder.join(format!(".vynk-arriving-{}", &random()?[..10])));
        std::fs::create_dir(verbatim(&room.0))?;
        crate::fastcopy::hide(&room.0);
        line.say(&Answer::Yes)?;
        let mut progress = self.host.receiving(from);
        let mut done = 0;
        let r = (|| {
            for (f, path) in files.iter().zip(&paths) {
                let to = room.0.join(path);
                let Some(size) = f.size else {
                    std::fs::create_dir_all(verbatim(&to))?;
                    continue;
                };
                if let Some(d) = to.parent() {
                    std::fs::create_dir_all(verbatim(d))?;
                }
                // two names that differ only in their case would be one file here
                let mut out = std::io::BufWriter::with_capacity(1 << 20, crate::archive::create_new(&verbatim(&to))?);
                let mut left = size;
                while left > 0 {
                    let (kind, part) = line.next(Duration::from_secs(60))?;
                    if kind != DATA || part.is_empty() || part.len() as u64 > left {
                        return Err(broken(()));
                    }
                    out.write_all(part)?;
                    left -= part.len() as u64;
                    done += part.len() as u64;
                    if !progress(done, total) {
                        return Err(OpError::Cancelled);
                    }
                }
                let out = out.into_inner().map_err(|e| OpError::from(e.into_error()))?;
                if let Some(t) = u64::try_from(f.modified).ok().and_then(|m| std::time::UNIX_EPOCH.checked_add(Duration::from_millis(m))) {
                    let _ = out.set_modified(t);
                }
                drop(out);
                if f.marked {
                    let _ = std::fs::write(mark(&to), "[ZoneTransfer]\r\nZoneId=3\r\n");
                }
            }
            // everything is there: now each item gets its place
            let mut seen = HashSet::new();
            let mut made = Vec::new();
            for p in &paths {
                let Some(Component::Normal(top)) = p.components().next() else { continue };
                if seen.insert(top.to_string_lossy().to_lowercase()) {
                    made.push(place(&room.0.join(top), &folder, &top.to_string_lossy())?);
                }
            }
            Ok(made)
        })();
        match &r {
            Ok(_) => drop(line.say(&Answer::Yes)),
            Err(OpError::Cancelled) => drop(line.say(&Answer::No("It was stopped on the other PC.".into()))),
            Err(e) => drop(line.say(&Answer::No(format!("On the other PC: {e}")))),
        }
        if r.is_err() {
            line.hang_up();
        }
        r
    }
}

/// The address this PC has in the network it uses. Nothing is sent to find out.
fn own_address() -> Option<IpAddr> {
    let s = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    s.connect(("192.0.2.1", 9)).ok()?;
    s.local_addr().ok().map(|a| a.ip()).filter(|ip| !ip.is_unspecified() && !ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[derive(Default)]
    struct Pc {
        yes: AtomicBool,
        codes: Mutex<Vec<String>>,
        asked: Mutex<Vec<Question>>,
        got: Mutex<Vec<Result<Vec<PathBuf>, String>>>,
        stop_at: AtomicU64,
    }
    impl Host for Pc {
        fn ask(&self, q: Question) -> bool {
            if let Question::Pair { code, .. } = &q {
                self.codes.lock().push(code.clone());
            }
            self.asked.lock().push(q);
            self.yes.load(Ordering::Relaxed)
        }
        fn receiving(&self, _: &str) -> Box<dyn FnMut(u64, u64) -> bool> {
            let stop = self.stop_at.load(Ordering::Relaxed);
            Box::new(move |done, _| stop == 0 || done < stop)
        }
        fn received(&self, _: &str, r: Res<Vec<PathBuf>>) {
            self.got.lock().push(r.map_err(|e| e.to_string()));
        }
    }
    fn pc(dir: &Path, name: &str) -> (Arc<Pc>, Arc<Nearby>) {
        let host = Arc::new(Pc { yes: AtomicBool::new(true), ..Default::default() });
        let folder = dir.join(name);
        fs::create_dir_all(&folder).unwrap();
        let n = Nearby::start(dir.join(format!("{name}.json")), folder.clone(), host.clone());
        n.set(true, name, &folder).unwrap();
        (host, n)
    }
    fn until(f: impl Fn() -> bool) -> bool {
        (0..200).any(|_| f() || { std::thread::sleep(Duration::from_millis(20)); false })
    }

    #[test]
    fn pairs_and_sends() {
        let d = tempfile::tempdir().unwrap();
        let ((ha, a), (hb, b)) = (pc(d.path(), "A"), pc(d.path(), "B"));
        let at_b = b.state().address.unwrap();
        let from = d.path().join("from");
        fs::create_dir_all(from.join("trip/empty")).unwrap();
        let big: Vec<u8> = (0..3_000_000u32).map(|i| (i * 31 % 253) as u8).collect();
        fs::write(from.join("trip/big.bin"), &big).unwrap();
        fs::write(from.join("trip/zero"), "").unwrap();
        fs::write(from.join("ünï.txt"), "hello").unwrap();
        fs::write(from.join("ünï.txt:Zone.Identifier"), "[ZoneTransfer]\r\nZoneId=3").unwrap();
        fs::write(d.path().join("B/ünï.txt"), "was here").unwrap();
        let items = [from.join("trip"), from.join("ünï.txt")];

        assert!(a.pair(&at_b, &mut || true).unwrap());
        assert!(until(|| b.state().devices.len() == 1));
        assert_eq!(*ha.codes.lock(), *hb.codes.lock(), "both see one code");
        assert_eq!(ha.codes.lock()[0].len(), 7);
        let id = a.state().devices[0].id.clone();
        assert_eq!(a.state().devices[0].name, "B");

        let mut last = 0;
        assert!(a.send(&id, &items, &mut |n, _| { last = n; true }).unwrap());
        assert!(until(|| hb.got.lock().len() == 1));
        assert_eq!(hb.got.lock()[0].clone().unwrap(), [d.path().join("B").join("trip"), d.path().join("B").join("ünï (2).txt")]);
        assert_eq!(last, 3_000_005);
        assert!(fs::read(d.path().join("B/trip/big.bin")).unwrap() == big && d.path().join("B/trip/empty").is_dir() && d.path().join("B/trip/zero").exists());
        assert_eq!(fs::read_to_string(d.path().join("B/ünï.txt")).unwrap(), "was here", "nothing is replaced");
        assert!(fs::read_to_string(d.path().join("B/ünï (2).txt:Zone.Identifier")).unwrap().contains("ZoneId=3"));
        assert_eq!(fs::metadata(from.join("trip/big.bin")).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis(), fs::metadata(d.path().join("B/trip/big.bin")).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis());

        // it is asked every time
        hb.yes.store(false, Ordering::Relaxed);
        assert!(a.send(&id, &items, &mut |_, _| true).unwrap_err().to_string().contains("said no"));
        hb.yes.store(true, Ordering::Relaxed);
        // stopped there, and stopped here: nothing half done stays
        hb.stop_at.store(1_000_000, Ordering::Relaxed);
        assert!(a.send(&id, &items, &mut |_, _| true).unwrap_err().to_string().contains("stopped"));
        hb.stop_at.store(0, Ordering::Relaxed);
        assert!(!a.send(&id, &items, &mut |n, _| n < 1_000_000).unwrap());
        assert!(until(|| hb.got.lock().len() == 4));
        assert!(until(|| fs::read_dir(d.path().join("B")).unwrap().count() == 3), "{:?}", fs::read_dir(d.path().join("B")).unwrap().map(|e| e.unwrap().file_name()).collect::<Vec<_>>());

        // who is forgotten can't send any more
        let id_a = b.state().devices[0].id.clone();
        b.forget(&id_a).unwrap();
        let asked = hb.asked.lock().len();
        assert!(a.send(&id, &items, &mut |_, _| true).is_err());
        assert_eq!(hb.asked.lock().len(), asked, "nobody is even asked");
        // and turned off, nobody answers
        b.set(false, "B", &d.path().join("B")).unwrap();
        std::thread::sleep(Duration::from_millis(400));
        assert!(a.send(&id, &items, &mut |_, _| true).is_err());
        // the key is kept, but not readable
        let file = fs::read_to_string(d.path().join("A.json")).unwrap();
        assert!(!file.contains(&serde_json::to_string(&a.secret().unwrap()).unwrap()));
    }

    #[test]
    fn one_no_is_enough() {
        let d = tempfile::tempdir().unwrap();
        let ((ha, a), (hb, b)) = (pc(d.path(), "A"), pc(d.path(), "B"));
        hb.yes.store(false, Ordering::Relaxed);
        let at = b.state().address.unwrap();
        assert!(a.pair(&at, &mut || true).is_err());
        assert!(a.state().devices.is_empty() && b.state().devices.is_empty());
        hb.yes.store(true, Ordering::Relaxed);
        assert!(until(|| !b.pairing.load(Ordering::Relaxed)));
        assert!(a.pair(&at, &mut || true).unwrap_err().to_string().contains("half a minute"), "not again and again");
        b.refused.lock().clear();
        ha.yes.store(false, Ordering::Relaxed);
        assert!(!a.pair(&at, &mut || true).unwrap());
        std::thread::sleep(Duration::from_millis(200));
        assert!(a.state().devices.is_empty() && b.state().devices.is_empty());
    }

    #[test]
    fn strangers_and_tricks() {
        for bad in ["../x", "a/../../x", "C:/x", "a\\b", "con", "", "a//b", "/x", "x:y", "a/."] {
            assert!(inside(bad).is_none(), "{bad}");
        }
        assert_eq!(inside("a/b c.txt").unwrap(), Path::new("a").join("b c.txt"));
        assert_eq!(clean("ab\u{202e}c\n"), "abc");
        let d = tempfile::tempdir().unwrap();
        let (_, a) = pc(d.path(), "A");
        let from: SocketAddr = "10.0.0.5:1000".parse().unwrap();
        assert!(!a.heard_call(b"VYNK1{}", from) && !a.heard_call(b"nonsense", from) && !a.heard_call(&a.call(1), from), "not itself either");
        assert!(a.heard_call(br#"VYNK1{"id":"0123456789abcdef","name":"Den","port":5}"#, from));
        assert!(!a.heard_call(br#"VYNK1{"id":"0123456789abcdef","name":"Den","port":5}"#, from), "known already");
        let s = a.state();
        assert_eq!((s.devices[0].name.as_str(), s.devices[0].address.as_deref(), s.devices[0].paired), ("Den", Some("10.0.0.5:5"), false));
        // somebody who only sends rubbish gets nothing and stops nothing
        let mut t = TcpStream::connect(s.address.unwrap()).unwrap();
        t.write_all(&[0, 3, 1, 2, 3]).unwrap();
        let mut left = Vec::new();
        let _ = t.read_to_end(&mut left);
        assert!(left.is_empty());
    }
}
