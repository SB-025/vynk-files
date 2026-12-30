//! Reading documents and turning text into numbers that stand for its meaning, in a helper process.
//! The helper is this same program started with `--helper`. When it crashes or hangs on a file, only the helper is lost.

use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use fastembed::{EmbeddingModel, TextEmbedding, TextInitOptions};
use serde::{Deserialize, Serialize};

use crate::extract;

pub trait Brain: Send {
    /// The words in a file, if it has any that can be read.
    fn read(&mut self, path: &Path) -> Option<String>;
    /// One list of numbers of length 1 for each text. Close meanings point the same way.
    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, String>;
}

#[derive(Serialize, Deserialize)]
enum Job {
    Read(PathBuf),
    Embed(Vec<String>),
}

#[derive(Serialize, Deserialize)]
enum Answer {
    Text(Option<String>),
    Numbers(Vec<Vec<f32>>),
    Failed(String),
}

/// Marks our lines: libraries print things of their own.
const MARK: &str = "\u{1}vynk ";

/// The helper's side. Ends when the app goes away.
pub fn serve(model_dir: &Path) {
    let mut model: Option<TextEmbedding> = None;
    for line in std::io::stdin().lock().lines() {
        let Some(job) = line.ok().and_then(|l| serde_json::from_str(&l).ok()) else { break };
        let answer = match job {
            Job::Read(p) => Answer::Text(std::panic::catch_unwind(|| extract::text(&p)).unwrap_or(None)),
            Job::Embed(texts) => embed(&mut model, model_dir, texts).map_or_else(|e| Answer::Failed(e.to_string()), Answer::Numbers),
        };
        let mut out = std::io::stdout().lock();
        let sent = serde_json::to_string(&answer).map(|a| writeln!(out, "\n{MARK}{a}").and_then(|()| out.flush()));
        if !matches!(sent, Ok(Ok(()))) {
            break;
        }
    }
}

fn embed(model: &mut Option<TextEmbedding>, dir: &Path, texts: Vec<String>) -> Result<Vec<Vec<f32>>, fastembed::Error> {
    if model.is_none() {
        // 23 MB, fetched once
        let options = TextInitOptions::new(EmbeddingModel::AllMiniLML6V2Q).with_cache_dir(dir.into()).with_show_download_progress(false).with_intra_threads(2);
        *model = Some(TextEmbedding::try_new(options)?);
    }
    let Some(m) = model else { return Ok(Vec::new()) };
    m.embed(texts, None)
}

/// The app's side.
pub struct Helper {
    dir: PathBuf,
    background: bool,
    running: Option<(Child, Receiver<String>)>,
}

impl Helper {
    pub fn new(model_dir: PathBuf, background: bool) -> Self {
        Self { dir: model_dir, background, running: None }
    }

    fn start(&self) -> std::io::Result<(Child, Receiver<String>)> {
        const NO_WINDOW: u32 = 0x0800_0000;
        const BELOW_NORMAL: u32 = 0x4000;
        let mut child = Command::new(std::env::current_exe()?)
            .arg("--helper")
            .arg(&self.dir)
            .creation_flags(if self.background { NO_WINDOW | BELOW_NORMAL } else { NO_WINDOW })
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let (tx, rx) = channel();
        if let Some(out) = child.stdout.take() {
            std::thread::spawn(move || {
                let mut out = BufReader::new(out);
                let mut line = Vec::new();
                while out.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                    if let Some(l) = String::from_utf8_lossy(&line).strip_prefix(MARK)
                        && tx.send(l.to_string()).is_err()
                    {
                        break;
                    }
                    line.clear();
                }
            });
        }
        Ok((child, rx))
    }

    fn ask(&mut self, job: &Job, wait: Duration) -> Result<Answer, String> {
        if self.running.is_none() {
            self.running = Some(self.start().map_err(|e| e.to_string())?);
        }
        let Some((child, rx)) = &mut self.running else { return Err("not started".into()) };
        let sent = serde_json::to_string(job).map_err(|e| e.to_string()).and_then(|j| {
            let stdin = child.stdin.as_mut().ok_or("no input")?;
            writeln!(stdin, "{j}").and_then(|()| stdin.flush()).map_err(|e| e.to_string())
        });
        let answer = sent.and_then(|()| rx.recv_timeout(wait).map_err(|e| e.to_string())).and_then(|a| serde_json::from_str(&a).map_err(|e| e.to_string()));
        if answer.is_err() {
            self.stop(); // crashed or hanging: the next job gets a new one
        }
        answer
    }

    fn stop(&mut self) {
        if let Some((mut child, _)) = self.running.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Brain for Helper {
    fn read(&mut self, path: &Path) -> Option<String> {
        match self.ask(&Job::Read(path.into()), Duration::from_secs(40)) {
            Ok(Answer::Text(t)) => t,
            _ => None,
        }
    }

    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        // the first time includes the download
        match self.ask(&Job::Embed(texts.to_vec()), Duration::from_secs(600))? {
            Answer::Numbers(n) if n.len() == texts.len() => Ok(n),
            Answer::Failed(e) => Err(e),
            _ => Err("unexpected answer".into()),
        }
    }
}
