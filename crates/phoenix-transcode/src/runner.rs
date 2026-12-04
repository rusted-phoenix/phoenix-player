//! Runs `ffmpeg` / `ffprobe`: as programs where the platform allows (desktop, Android),
//! else inside the app ([`phoenix_fftools`], iOS) one conversion at a time, the newest
//! run taking over from the current one.

use std::io;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::task::JoinHandle;

use crate::tools::command;

/// How much of a run's log is kept for the "conversion failed" message.
const LOG_TAIL: usize = 16 * 1024;

/// A started run and, when asked for, its output stream.
pub(crate) struct Spawned {
    pub process: Process,
    pub stdout: Option<Box<dyn AsyncRead + Send + Unpin>>,
}

/// A running `ffmpeg`.
pub(crate) enum Process {
    Program {
        child: tokio::process::Child,
        log: Option<JoinHandle<String>>,
    },
    #[cfg(unix)]
    InApp(inapp::Run),
}

impl Process {
    /// Waits for the end: whether it succeeded, and the end of its log.
    pub async fn wait(&mut self) -> (bool, String) {
        match self {
            Self::Program { child, log } => {
                let ok = child.wait().await.is_ok_and(|s| s.success());
                let log = match log.take() {
                    Some(task) => task.await.unwrap_or_default(),
                    None => String::new(),
                };
                (ok, log)
            }
            #[cfg(unix)]
            Self::InApp(run) => run.wait().await,
        }
    }

    /// Stops it.
    pub async fn kill(&mut self) {
        match self {
            Self::Program { child, .. } => {
                let _ = child.kill().await;
            }
            #[cfg(unix)]
            Self::InApp(run) => run.cancel(),
        }
    }
}

/// Starts `ffmpeg args…` in `dir` (the app's folder when `None`). With `pipe_stdout` the
/// output named `pipe:1` comes back as a stream.
pub(crate) fn spawn(
    ffmpeg: &Path,
    args: &[String],
    dir: Option<&Path>,
    pipe_stdout: bool,
) -> io::Result<Spawned> {
    #[cfg(unix)]
    if phoenix_fftools::LINKED {
        return inapp::spawn(args, dir, pipe_stdout);
    }
    let mut cmd = command(ffmpeg);
    cmd.args(args)
        .stdout(if pipe_stdout {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(Stdio::piped());
    if let Some(dir) = dir {
        cmd.current_dir(dir);
    }
    let mut child = cmd.spawn()?;
    let stdout = child
        .stdout
        .take()
        .map(|s| Box::new(s) as Box<dyn AsyncRead + Send + Unpin>);
    let log = child
        .stderr
        .take()
        .map(|stderr| tokio::spawn(log_tail(stderr)));
    Ok(Spawned {
        process: Process::Program { child, log },
        stdout,
    })
}

/// Reads a log to its end (so the program never blocks on it), keeping the last part.
async fn log_tail(mut log: impl AsyncRead + Unpin) -> String {
    let mut tail = Vec::new();
    let mut buf = [0u8; 4096];
    while let Ok(n) = log.read(&mut buf).await {
        if n == 0 {
            break;
        }
        tail.extend_from_slice(&buf[..n]);
        if tail.len() > 2 * LOG_TAIL {
            tail.drain(..tail.len() - LOG_TAIL);
        }
    }
    if tail.len() > LOG_TAIL {
        tail.drain(..tail.len() - LOG_TAIL);
    }
    String::from_utf8_lossy(&tail).into_owned()
}

/// Runs `ffmpeg args…` (a short test run) to the end; whether it succeeded. A run that
/// takes longer than `timeout` is stopped and counts as failed.
pub(crate) async fn ffmpeg_succeeds(ffmpeg: &Path, args: &[String], timeout: Duration) -> bool {
    let Ok(mut spawned) = spawn(ffmpeg, args, None, false) else {
        return false;
    };
    match tokio::time::timeout(timeout, spawned.process.wait()).await {
        Ok((ok, _)) => ok,
        Err(_) => {
            spawned.process.kill().await;
            false
        }
    }
}

/// What a finished `ffprobe` gave: success, its report, its log.
pub(crate) struct ProbeOutput {
    pub ok: bool,
    pub report: Vec<u8>,
    pub log: String,
}

/// Runs `ffprobe args…` and collects its report; `None` after `timeout`.
pub(crate) async fn ffprobe(
    ffprobe: &Path,
    args: &[String],
    timeout: Duration,
) -> io::Result<Option<ProbeOutput>> {
    #[cfg(unix)]
    if phoenix_fftools::LINKED {
        return tokio::time::timeout(timeout, inapp::ffprobe(args))
            .await
            .ok()
            .transpose();
    }
    let mut cmd = command(ffprobe);
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    let Ok(out) = tokio::time::timeout(timeout, cmd.output()).await else {
        return Ok(None);
    };
    let out = out?;
    Ok(Some(ProbeOutput {
        ok: out.status.success(),
        report: out.stdout,
        log: String::from_utf8_lossy(&out.stderr).into_owned(),
    }))
}

/// FFmpeg inside the app: each run on its own thread, one at a time.
#[cfg(unix)]
mod inapp {
    use super::{ProbeOutput, Spawned};
    use std::io;
    use std::os::fd::{AsRawFd, OwnedFd};
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, PoisonError};
    use tokio::io::AsyncRead;
    use tokio::net::unix::pipe;
    use tokio::sync::oneshot;

    /// Stack of a run's thread (FFmpeg's own threads have theirs).
    const STACK: usize = 8 * 1024 * 1024;

    /// Run ids; 0 is "none".
    static NEXT: AtomicU64 = AtomicU64::new(1);
    /// The newest run asked for: runs still waiting for their turn give up to it.
    static NEWEST: AtomicU64 = AtomicU64::new(0);
    /// The run inside FFmpeg now (0: none). Cancels go through this lock so that one
    /// meant for a finished run never hits the next.
    static CURRENT: Mutex<u64> = Mutex::new(0);

    /// One in-app `ffmpeg` run.
    pub(crate) struct Run {
        id: u64,
        cancelled: Arc<AtomicBool>,
        done: Option<oneshot::Receiver<i32>>,
    }

    impl Run {
        pub async fn wait(&mut self) -> (bool, String) {
            let code = match self.done.take() {
                Some(done) => done.await.unwrap_or(-1),
                None => -1,
            };
            let log = match code {
                0 => String::new(),
                255 => "stopped for a newer conversion".to_owned(),
                code => format!("ffmpeg ended with code {code} (its log is in the app's log)"),
            };
            (code == 0, log)
        }

        pub fn cancel(&self) {
            self.cancelled.store(true, Ordering::SeqCst);
            let current = CURRENT.lock().unwrap_or_else(PoisonError::into_inner);
            if *current == self.id {
                phoenix_fftools::cancel_ffmpeg();
            }
        }
    }

    impl Drop for Run {
        fn drop(&mut self) {
            // Like kill_on_drop for programs: nobody waits for it any more.
            if self.done.is_some() {
                self.cancel();
            }
        }
    }

    pub(super) fn spawn(
        args: &[String],
        dir: Option<&Path>,
        pipe_stdout: bool,
    ) -> io::Result<Spawned> {
        let mut args = args.to_vec();
        let mut stdout = None;
        let mut writer = None;
        if pipe_stdout {
            let (write_end, reader) = pipe::pipe()?;
            // Non-blocking: a write into a full pipe then retries in FFmpeg's I/O loop,
            // which sees a cancel; a blocking one would wait for the reader forever.
            let write_end = write_end.into_nonblocking_fd()?;
            let Some(out) = args.iter_mut().rev().find(|a| *a == "pipe:1") else {
                return Err(io::Error::other("no pipe:1 output to send back"));
            };
            *out = format!("pipe:{}", write_end.as_raw_fd());
            stdout = Some(Box::new(reader) as Box<dyn AsyncRead + Send + Unpin>);
            writer = Some(write_end);
        }

        let id = NEXT.fetch_add(1, Ordering::SeqCst);
        NEWEST.store(id, Ordering::SeqCst);
        // The newest run takes over: stop the one in FFmpeg now.
        {
            let current = CURRENT.lock().unwrap_or_else(PoisonError::into_inner);
            if *current != 0 {
                phoenix_fftools::cancel_ffmpeg();
            }
        }

        let cancelled = Arc::new(AtomicBool::new(false));
        let (done_tx, done_rx) = oneshot::channel();
        let dir = dir.map(Path::to_path_buf);
        let flag = cancelled.clone();
        std::thread::Builder::new()
            .name("ffmpeg".into())
            .stack_size(STACK)
            .spawn(move || {
                let code = run(id, &flag, &args, dir, writer);
                let _ = done_tx.send(code);
            })?;
        Ok(Spawned {
            process: super::Process::InApp(Run {
                id,
                cancelled,
                done: Some(done_rx),
            }),
            stdout,
        })
    }

    /// The run's thread: waits for the turn, then runs FFmpeg unless a newer run or a
    /// cancel came first.
    fn run(
        id: u64,
        cancelled: &AtomicBool,
        args: &[String],
        dir: Option<PathBuf>,
        writer: Option<OwnedFd>,
    ) -> i32 {
        let session = phoenix_fftools::ffmpeg_session();
        {
            let mut current = CURRENT.lock().unwrap_or_else(PoisonError::into_inner);
            if cancelled.load(Ordering::SeqCst) || NEWEST.load(Ordering::SeqCst) != id {
                return 255;
            }
            *current = id;
        }
        // The process has one working folder; it's ours for the run (HLS writes
        // relative file names).
        if let Some(dir) = &dir
            && let Err(e) = std::env::set_current_dir(dir)
        {
            tracing::warn!(error = %e, dir = %dir.display(), "could not enter the conversion folder");
            *CURRENT.lock().unwrap_or_else(PoisonError::into_inner) = 0;
            return 1;
        }
        let pipe_id = writer.as_ref().and_then(identity);
        let code = session.run(args).unwrap_or(1);
        // FFmpeg closes the pipe it wrote to, unless it failed before opening it.
        if let Some(writer) = writer {
            if pipe_id.is_some() && writer.try_clone().ok().as_ref().and_then(identity) == pipe_id {
                drop(writer);
            } else {
                std::mem::forget(writer);
            }
        }
        *CURRENT.lock().unwrap_or_else(PoisonError::into_inner) = 0;
        code
    }

    /// Device and inode of an open file: which pipe a descriptor number refers to now.
    fn identity(fd: &OwnedFd) -> Option<(u64, u64)> {
        let file = std::fs::File::from(fd.try_clone().ok()?);
        file.metadata().ok().map(|m| (m.dev(), m.ino()))
    }

    static PROBES: AtomicU64 = AtomicU64::new(1);

    /// In-app `ffprobe`, its report written to a temporary file.
    pub(super) async fn ffprobe(args: &[String]) -> io::Result<ProbeOutput> {
        let report = std::env::temp_dir().join(format!(
            "phoenix-ffprobe-{}-{}.json",
            std::process::id(),
            PROBES.fetch_add(1, Ordering::Relaxed)
        ));
        let mut args = args.to_vec();
        args.splice(
            0..0,
            ["-o".to_owned(), report.to_string_lossy().into_owned()],
        );
        let (tx, rx) = oneshot::channel();
        std::thread::Builder::new()
            .name("ffprobe".into())
            .stack_size(STACK)
            .spawn(move || {
                let _ = tx.send(phoenix_fftools::ffprobe(&args).unwrap_or(1));
            })?;
        let code = rx.await.unwrap_or(1);
        let out = tokio::fs::read(&report).await.unwrap_or_default();
        let _ = tokio::fs::remove_file(&report).await;
        Ok(ProbeOutput {
            ok: code == 0,
            report: out,
            log: if code == 0 {
                String::new()
            } else {
                format!("ffprobe ended with code {code}")
            },
        })
    }
}
