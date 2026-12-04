//! FFmpeg's `ffmpeg` and `ffprobe` command-line tools, linked into the app and run as
//! functions: iOS apps can't start programs, so cast conversion runs FFmpeg in-process
//! there (other platforms run the bundled programs).
//!
//! The tools keep their state in globals, so one `ffmpeg` and one `ffprobe` run at a
//! time: [`FfmpegSession`] holds the `ffmpeg` turn, [`ffprobe`] waits for its own.
//! The C side (`tools/ffmpeg-common.sh` patches it in) renames each tool's `main` and adds
//! a reset of `ffmpeg`'s globals between runs and a cancel that stops the current run the
//! way Ctrl+C would.
//!
//! In a build without the in-app FFmpeg ([`LINKED`] false) every run fails with
//! [`Error::NotLinked`].

use std::ffi::{CString, c_char, c_int};
use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Whether this build carries the in-app FFmpeg.
pub const LINKED: bool = cfg!(phoenix_fftools);

#[cfg(phoenix_fftools)]
mod ffi {
    use std::ffi::{c_char, c_int};

    unsafe extern "C" {
        pub fn phoenix_ffmpeg_main(argc: c_int, argv: *mut *mut c_char) -> c_int;
        pub fn phoenix_ffmpeg_reset();
        pub fn phoenix_ffmpeg_cancel();
        pub fn phoenix_ffprobe_main(argc: c_int, argv: *mut *mut c_char) -> c_int;
    }
}

/// Why a tool did not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// This build has no in-app FFmpeg.
    NotLinked,
    /// An argument holds a NUL byte (C can't take it).
    NulInArgument,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotLinked => f.write_str("this build has no in-app FFmpeg"),
            Self::NulInArgument => f.write_str("an FFmpeg argument holds a NUL byte"),
        }
    }
}

impl std::error::Error for Error {}

static FFMPEG: Mutex<()> = Mutex::new(());
static FFPROBE: Mutex<()> = Mutex::new(());

/// The `ffmpeg` turn: while it is held no other `ffmpeg` runs. Taking it resets the
/// tool's globals, so a [`cancel_ffmpeg`] meant for the previous run is forgotten.
pub struct FfmpegSession {
    _turn: MutexGuard<'static, ()>,
}

/// Waits for the `ffmpeg` turn (the running conversion to end).
pub fn ffmpeg_session() -> FfmpegSession {
    let turn = FFMPEG.lock().unwrap_or_else(PoisonError::into_inner);
    #[cfg(phoenix_fftools)]
    // SAFETY: the turn is held, so no `ffmpeg` runs while its globals are reset.
    unsafe {
        ffi::phoenix_ffmpeg_reset();
    }
    FfmpegSession { _turn: turn }
}

impl FfmpegSession {
    /// Runs `ffmpeg args…` to the end on this thread; its exit code (255 when
    /// cancelled). Output goes where the arguments say; log lines to the app's stderr.
    pub fn run(self, args: &[String]) -> Result<i32, Error> {
        let mut argv = Argv::new("ffmpeg", args)?;
        #[cfg(phoenix_fftools)]
        {
            // SAFETY: argv is a NULL-terminated array of NUL-terminated strings that
            // outlives the call, and the turn (self) keeps other runs out.
            Ok(unsafe { ffi::phoenix_ffmpeg_main(argv.argc(), argv.as_mut_ptr()) })
        }
        #[cfg(not(phoenix_fftools))]
        {
            let _ = argv.as_mut_ptr();
            Err(Error::NotLinked)
        }
    }
}

/// Asks the running `ffmpeg` (if any) to stop, as Ctrl+C would: it finishes the current
/// step, closes its output and returns 255. Network reads and full-pipe writes notice it
/// within a few milliseconds.
pub fn cancel_ffmpeg() {
    #[cfg(phoenix_fftools)]
    // SAFETY: only stores to two flags the running ffmpeg polls.
    unsafe {
        ffi::phoenix_ffmpeg_cancel();
    }
}

/// Runs `ffprobe args…` to the end on this thread, after any running `ffprobe`; its
/// exit code. Use `-o <file>` to get its report: stdout is the app's.
pub fn ffprobe(args: &[String]) -> Result<i32, Error> {
    let mut argv = Argv::new("ffprobe", args)?;
    let _turn = FFPROBE.lock().unwrap_or_else(PoisonError::into_inner);
    #[cfg(phoenix_fftools)]
    {
        // SAFETY: as for ffmpeg; ffprobe frees and resets its own state at the end.
        Ok(unsafe { ffi::phoenix_ffprobe_main(argv.argc(), argv.as_mut_ptr()) })
    }
    #[cfg(not(phoenix_fftools))]
    {
        let _ = argv.as_mut_ptr();
        Err(Error::NotLinked)
    }
}

/// A C `argv`: the strings and the NULL-terminated pointer array into them.
struct Argv {
    _strings: Vec<CString>,
    pointers: Vec<*mut c_char>,
}

impl Argv {
    fn new(program: &str, args: &[String]) -> Result<Self, Error> {
        let strings = std::iter::once(program)
            .chain(args.iter().map(String::as_str))
            .map(|s| CString::new(s).map_err(|_| Error::NulInArgument))
            .collect::<Result<Vec<_>, _>>()?;
        let mut pointers: Vec<*mut c_char> =
            strings.iter().map(|s| s.as_ptr().cast_mut()).collect();
        pointers.push(std::ptr::null_mut());
        Ok(Self {
            _strings: strings,
            pointers,
        })
    }

    #[cfg_attr(not(phoenix_fftools), allow(dead_code))]
    fn argc(&self) -> c_int {
        c_int::try_from(self.pointers.len() - 1).unwrap_or(c_int::MAX)
    }

    fn as_mut_ptr(&mut self) -> *mut *mut c_char {
        self.pointers.as_mut_ptr()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_a_c_argv_and_refuses_nul_bytes() {
        let argv = Argv::new("ffmpeg", &["-i".into(), "in.mkv".into()]).unwrap_or_else(|e| {
            panic!("argv: {e}");
        });
        assert_eq!(argv.argc(), 3);
        assert!(argv.pointers.last().is_some_and(|p| p.is_null()));
        assert!(matches!(
            Argv::new("ffmpeg", &["a\0b".into()]),
            Err(Error::NulInArgument)
        ));
    }

    #[test]
    fn without_the_in_app_ffmpeg_nothing_runs() {
        if !LINKED {
            assert_eq!(ffmpeg_session().run(&[]), Err(Error::NotLinked));
            assert_eq!(ffprobe(&[]), Err(Error::NotLinked));
            cancel_ffmpeg();
        }
    }
}
