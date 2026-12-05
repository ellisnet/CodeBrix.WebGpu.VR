//! The LED sync timeline file, `NAME-sync.txt` beside a recording (as
//! `NAME-controllers.txt` is): every change each controller's LED sync loop
//! ([`crate::led_sync::HandLoop`]) made, with the measurement that caused it, and once a
//! second the status lines a live command prints. Written on a thread of its own by
//! [`SyncTimelineWriter`], which drains [`LedSync::take_events`] every 100 ms.
//!
//! Why it exists: in one guided LED session with an earlier form of the loops they ended
//! far from where they had started (the right controller ended 3.5 ms after its lit
//! plateau, in the pulse's dim tail, at intensity 375), and neither the recording nor
//! the controllers' report file held the loops' history: the offsets had to be
//! reconstructed from the timesync packets sent (`hmd-tool led-sync-trace`). With this
//! file the history is kept as it happened. It is the first thing to read when a
//! controller's LEDs are found unlit or dim in a session.
//!
//! Format (text, one entry per line, `#` lines are comments):
//!
//! ```text
//! HOST_NS HAND WHAT state=S locked=0|1 offset_us=O intensity=I good_us=G sweeps=N centrings=N [| frame_ns=F seen=0|1 leds=N peak=P energy=E] [ref=R] [| WHY]
//! HOST_NS status TEXT
//! ```
//!
//! `HOST_NS` is the host's `CLOCK_MONOTONIC` in nanoseconds (the clock of the recording
//! and of `NAME-controllers.txt`); `HAND` is `Left` or `Right`; `WHAT` lists what changed
//! (`offset`, `intensity`, `state`, `lock`, `unlock`, `sweep`, `centred`, `boost`,
//! `restart`, `note`); the fields after it are the loop's state after the change; after
//! the first `|` the controller frame set that caused it (its exposure midpoint, whether
//! a pose was found among the controller's LEDs, LEDs matched, their mean peak and summed
//! energy) and the reference energy of the sag test; after the second `|` the reason in
//! words. `status` lines are the once-a-second status lines (the LED tracking and LED sync
//! lines a live command prints, without the indent).

use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use codebrix_hmd_core::{HmdError, HmdResult};

use crate::led_sync::LedSync;

/// The first line of every `NAME-sync.txt`.
pub const SYNC_TIMELINE_HEADER: &str = "# hmd LED sync timeline: host CLOCK_MONOTONIC ns, hand, what changed, the loop's state after it, | the controller frame set that caused it, | why; and once a second the status lines";

/// A function giving the status lines to write once a second.
pub type StatusLines = Box<dyn Fn() -> Vec<String> + Send>;

/// Writes the LED sync timeline of a live session (see the module documentation).
pub struct SyncTimelineWriter {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<std::io::Result<u64>>>,
}

impl std::fmt::Debug for SyncTimelineWriter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncTimelineWriter").finish_non_exhaustive()
    }
}

/// Host `CLOCK_MONOTONIC` now, nanoseconds (the clock of the recordings).
pub fn host_now_ns() -> u64 {
    codebrix_hmd_v4l2::monotonic_ns()
}

impl SyncTimelineWriter {
    /// Creates `path` (it must not exist), switches `sync`'s timelines on and starts the
    /// writing thread; `status` (if any) gives the status lines written once a second.
    pub fn start(path: &Path, sync: Arc<LedSync>, status: Option<StatusLines>) -> HmdResult<Self> {
        let file = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
        sync.set_timeline(true);
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("hmd-sync-log".into())
            .spawn(move || {
                let mut out = std::io::BufWriter::new(file);
                writeln!(out, "{SYNC_TIMELINE_HEADER}")?;
                let mut lines = 0u64;
                let mut next_status = Instant::now();
                loop {
                    let stopping = thread_stop.load(Ordering::Relaxed);
                    let (events, dropped) = sync.take_events();
                    if dropped > 0 {
                        writeln!(out, "# {dropped} events dropped (not taken in time)")?;
                    }
                    for e in &events {
                        writeln!(out, "{}", e.line())?;
                        lines += 1;
                    }
                    if Instant::now() >= next_status || stopping {
                        next_status += Duration::from_secs(1);
                        if let Some(f) = &status {
                            let now = host_now_ns();
                            for l in f() {
                                writeln!(out, "{now} status {}", l.trim())?;
                                lines += 1;
                            }
                        }
                    }
                    if stopping {
                        break;
                    }
                    out.flush()?;
                    std::thread::sleep(Duration::from_millis(100));
                }
                sync.set_timeline(false);
                out.flush()?;
                Ok(lines)
            })
            .map_err(HmdError::Io)?;
        Ok(Self { stop, thread: Some(thread) })
    }

    /// Writes what is left and closes the file; returns the number of lines written.
    pub fn finish(mut self) -> Option<std::io::Result<u64>> {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.take()?.join().ok()
    }
}

impl Drop for SyncTimelineWriter {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The timeline file's path for the recording `dir` (`captures/NAME` gives
/// `captures/NAME-sync.txt`).
pub fn sync_timeline_path(dir: &Path) -> std::path::PathBuf {
    let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    dir.with_file_name(format!("{name}-sync.txt"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::led_sync::{LedObservation, LedSyncSettings};
    use codebrix_hmd_core::Hand;

    #[test]
    fn the_timeline_file_holds_every_change_and_the_status_lines() {
        let dir = std::env::temp_dir().join(format!("hmd-sync-timeline-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("t-sync.txt");
        let _ = std::fs::remove_file(&path);
        let sync = LedSync::new(LedSyncSettings { enabled: true, offset_us: -3_500, intensity: 120, ..Default::default() });
        let writer = SyncTimelineWriter::start(&path, Arc::clone(&sync), Some(Box::new(|| vec!["  LED sync: test".to_string()]))).unwrap();
        sync.controller_started(Hand::Left, 1_000);
        // A bright controller: the brightness loop lowers the intensity.
        for k in 0..10u64 {
            let t = 2_000_000_000 + k * 16_666_667;
            sync.observe(Hand::Left, &LedObservation { host_ns: t, seen: true, matched: 12, mean_peak: 200.0, energy: 50_000.0, distance_m: 0.4 }, t + 5_000_000);
        }
        sync.note(3_000_000_000, "scripted step");
        let lines = writer.finish().unwrap().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(text.starts_with(SYNC_TIMELINE_HEADER), "{text}");
        assert!(text.contains(" Left restart "), "{text}");
        assert!(text.contains("intensity"), "{text}");
        assert!(text.contains("status LED sync: test"), "{text}");
        assert!(text.contains("note") && text.contains("scripted step"), "{text}");
        assert!(lines >= 4, "{lines}");
    }
}
