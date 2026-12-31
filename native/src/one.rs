//! The program runs once: a second start only hands its folder to the first.
use std::io::Write;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAGS_AND_ATTRIBUTES, PIPE_ACCESS_INBOUND, ReadFile};
use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::HSTRING;

use crate::engine::{News, engine};

pub struct First(HANDLE);
unsafe impl Send for First {}

fn name() -> String {
    // each user has their own, and so has each practice home
    let who = match vynk_core::places::practice() {
        Some(p) => p.to_string_lossy().into_owned(),
        None => format!("{}-{}", std::env::var("USERDOMAIN").unwrap_or_default(), std::env::var("USERNAME").unwrap_or_default()),
    };
    let who: String = who.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    format!(r"\\.\pipe\vynk-files-{who}")
}

/// Whether this is the first. If not, the first has been told what to open, and this one can end.
pub fn first(open: &str) -> Option<First> {
    let name = name();
    let how = PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE;
    let pipe = unsafe { CreateNamedPipeW(&HSTRING::from(&name), FILE_FLAGS_AND_ATTRIBUTES(how.0), PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 0, 65536, 0, None) };
    if !pipe.is_invalid() {
        return Some(First(pipe));
    }
    // so that the first may come to the front
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    for _ in 0..40 {
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open(&name) {
            let _ = f.write_all(open.as_bytes());
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // it doesn't answer: better a second one than none
    Some(First(HANDLE::default()))
}

impl First {
    /// Waits for others, for as long as the program runs.
    pub fn listen(self) {
        if self.0.is_invalid() {
            return;
        }
        std::thread::spawn(move || {
            let me = self;
            loop {
                // an error can also mean that someone was quicker than this call; reading tells
                let _ = unsafe { ConnectNamedPipe(me.0, None) };
                let (mut all, mut part, mut n) = (Vec::new(), [0; 4096], 0);
                while all.len() < 65536 && unsafe { ReadFile(me.0, Some(&mut part), Some(&mut n), None) }.is_ok() && n > 0 {
                    all.extend_from_slice(&part[..n as usize]);
                }
                engine().tell(News::Open(String::from_utf8_lossy(&all).into_owned()));
                if unsafe { DisconnectNamedPipe(me.0) }.is_err() {
                    let _ = unsafe { CloseHandle(me.0) };
                    return;
                }
            }
        });
    }
}
