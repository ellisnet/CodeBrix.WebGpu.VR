//! A copy of everything a headset session prints, kept as a text file in the captures
//! folder (decided at run time, [`codebrix_hmd_core::captures_dir`]; `captures/` below):
//! `captures/PROGRAM-YYYYMMDD-HHMMSS.txt` (local time of the start).
//!
//! [`start`] puts a pipe in place of the process's standard output and standard error;
//! a thread per stream copies every byte to the original stream (the terminal sees
//! everything as before) and to the file. [`finish`] puts the original streams back,
//! waits for the copies and closes the file. [`crate::run_headset`] starts one when
//! `RuntimeArgs::session_log` is on (if the application started it earlier, to keep its
//! own banner too, that one is used) and finishes it on return, printing the file's path
//! at both ends. A library embedding the runtime (the session layer) switches the log off
//! and takes the runtime's lines through [`set_line_sink`] instead: replacing the process's
//! standard output and error is a program's decision, not a library's.
//!
//! Why: the per-second status lines and the exit summary of a play session are the only
//! record of it when nothing is recorded, and a terminal's scroll-back is easily lost
//! (OBSERVED: the record of one early play session survived only because its terminal
//! output was copied by hand).

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{FromRawFd, RawFd};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// Where the runtime's own lines (start-up, status, summary) go besides standard output:
/// a sink an embedding library installs ([`set_line_sink`]), for example to hand them to
/// its application as log events.
type LineSink = Arc<dyn Fn(&str) + Send + Sync>;

/// The installed line sink and whether lines are still printed as well.
static SINK: Mutex<Option<(LineSink, bool)>> = Mutex::new(None);

/// Installs (or, with `None`, removes) a sink for the runtime's lines ([`say`]); `print`:
/// whether they are still printed to standard output too. Process-wide (one VR session
/// per process); the sink is called on the thread that says the line (the render thread),
/// so it must be quick and must not block.
pub fn set_line_sink(sink: Option<LineSink>, print: bool) {
    *SINK.lock().unwrap_or_else(|e| e.into_inner()) = sink.map(|s| (s, print));
}

/// One of the runtime's lines: printed to standard output (and so into the session log
/// when one is kept) and handed to the line sink, if one is installed, one call per line.
pub fn say(text: &str) {
    let sink = SINK.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match sink {
        None => println!("{text}"),
        Some((sink, print)) => {
            if print {
                println!("{text}");
            }
            for line in text.lines() {
                sink(line);
            }
        }
    }
}

/// A line that must reach both places whatever the sink's `print` flag says: printed to
/// standard output AND handed to the line sink, if one is installed. Used for the
/// controllers' LED release lines (`codebrix_hmd_wmr::controller::release`), which come
/// while a session closes: printed, they reach the terminal (and a Rust program's session
/// log); as sink lines, they become an embedding library's log events.
pub fn say_everywhere(text: &str) {
    let sink = SINK.lock().unwrap_or_else(|e| e.into_inner()).clone();
    // Never panics on a closed standard output (these lines come while closing down).
    let _ = writeln!(std::io::stdout(), "{text}");
    if let Some((sink, _)) = sink {
        for line in text.lines() {
            sink(line);
        }
    }
}

/// `say!(...)`: [`say`] with `format!` arguments.
#[macro_export]
macro_rules! say {
    ($($arg:tt)*) => {
        $crate::session_log::say(&format!($($arg)*))
    };
}

struct Stream {
    /// The stream's file descriptor (1 or 2) and a duplicate of what it was before.
    fd: RawFd,
    saved: RawFd,
    thread: Option<JoinHandle<()>>,
}

/// An active session log (see the module documentation).
pub struct SessionLog {
    path: PathBuf,
    streams: Vec<Stream>,
}

static ACTIVE: Mutex<Option<SessionLog>> = Mutex::new(None);

fn lock() -> std::sync::MutexGuard<'static, Option<SessionLog>> {
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The local time now as `YYYYMMDD-HHMMSS`.
fn local_stamp() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) as libc::time_t;
    // SAFETY: `tm` is a plain C struct that `localtime_r` fills; both pointers are valid
    // for the call.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&now, &mut tm).is_null() };
    if !ok {
        return format!("{now}");
    }
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

/// Copies `fd` (1 or 2) into `file` as well as to where it went before.
fn tee(fd: RawFd, file: Arc<Mutex<File>>) -> std::io::Result<Stream> {
    let mut pipe = [0 as RawFd; 2];
    // SAFETY: plain POSIX calls on descriptors this function owns or that the process
    // has open (1 and 2); every result is checked before use.
    unsafe {
        if libc::pipe(pipe.as_mut_ptr()) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let saved = libc::dup(fd);
        let out = libc::dup(fd);
        if saved < 0 || out < 0 || libc::dup2(pipe[1], fd) < 0 {
            let e = std::io::Error::last_os_error();
            for f in [pipe[0], pipe[1], saved, out] {
                if f >= 0 {
                    libc::close(f);
                }
            }
            return Err(e);
        }
        libc::close(pipe[1]);
        let mut reader = File::from_raw_fd(pipe[0]);
        let mut original = File::from_raw_fd(out);
        let thread = std::thread::Builder::new().name("hmd-session-log".into()).spawn(move || {
            let mut buffer = [0u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(n) => {
                        let _ = original.write_all(&buffer[..n]);
                        let _ = file.lock().unwrap_or_else(|e| e.into_inner()).write_all(&buffer[..n]);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            let _ = original.flush();
            let _ = file.lock().unwrap_or_else(|e| e.into_inner()).flush();
        })?;
        Ok(Stream { fd, saved, thread: Some(thread) })
    }
}

/// Starts copying everything printed into `dir/PROGRAM-YYYYMMDD-HHMMSS.txt` (a second call
/// while one is active does nothing and returns its path). Returns the file's path.
pub fn start_in(dir: &Path, program: &str) -> std::io::Result<PathBuf> {
    let mut active = lock();
    if let Some(log) = active.as_ref() {
        return Ok(log.path.clone());
    }
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{program}-{}.txt", local_stamp()));
    let file = Arc::new(Mutex::new(std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?));
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    let mut streams = Vec::new();
    for fd in [1, 2] {
        match tee(fd, Arc::clone(&file)) {
            Ok(s) => streams.push(s),
            Err(e) => {
                let log = SessionLog { path: path.clone(), streams };
                restore(log);
                return Err(e);
            }
        }
    }
    *active = Some(SessionLog { path: path.clone(), streams });
    Ok(path)
}

/// [`start_in`] the captures folder ([`codebrix_hmd_core::captures_dir`]), named after the
/// running program.
pub fn start() -> std::io::Result<PathBuf> {
    let program = std::env::current_exe().ok().and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_string())).unwrap_or_else(|| "session".into());
    start_in(&crate::offscreen::captures_dir(), &program)
}

/// The active log's path, if any.
pub fn path() -> Option<PathBuf> {
    lock().as_ref().map(|l| l.path.clone())
}

fn restore(mut log: SessionLog) {
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    for s in &mut log.streams {
        // SAFETY: `saved` is this module's duplicate of the stream's original descriptor;
        // putting it back closes the pipe's write end, which ends the copying thread.
        unsafe {
            libc::dup2(s.saved, s.fd);
            libc::close(s.saved);
        }
    }
    for s in &mut log.streams {
        if let Some(t) = s.thread.take() {
            let _ = t.join();
        }
    }
}

/// Stops copying and closes the file; returns its path (`None` if none was active).
pub fn finish() -> Option<PathBuf> {
    let log = lock().take()?;
    let path = log.path.clone();
    restore(log);
    Some(path)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    /// Both streams are copied into the file and still reach the originals; a second
    /// start while one is active returns the same file; finish closes it.
    #[test]
    fn what_is_printed_goes_to_the_file_too() {
        let dir = std::env::temp_dir().join(format!("hmd-session-log-{}", std::process::id()));
        let path = super::start_in(&dir, "test").unwrap();
        assert_eq!(super::start_in(&dir, "other").unwrap(), path);
        std::io::stdout().write_all(b"session log check: standard output\n").unwrap();
        std::io::stderr().write_all(b"session log check: standard error\n").unwrap();
        assert_eq!(super::finish(), Some(path.clone()));
        assert_eq!(super::finish(), None);
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(text.contains("session log check: standard output"), "{text}");
        assert!(text.contains("session log check: standard error"), "{text}");
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.starts_with("test-") && name.ends_with(".txt"), "{name}");
    }

    #[test]
    fn the_stamp_has_the_expected_shape() {
        let s = super::local_stamp();
        assert_eq!(s.len(), 15, "{s}");
        assert_eq!(&s[8..9], "-");
        assert!(s.chars().filter(|c| *c != '-').all(|c| c.is_ascii_digit()), "{s}");
    }
}
