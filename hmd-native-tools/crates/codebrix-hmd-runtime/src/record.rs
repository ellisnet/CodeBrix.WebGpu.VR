//! Recording a headset session for offline replay (`--record NAME`, off by default): the
//! same files `hmd-tool led-check` writes, so that `hmd-tool led-eval captures/NAME` and
//! `led-sync-trace` work on a play session. `captures/` here and below is the captures
//! folder, decided at run time ([`codebrix_hmd_core::captures_dir`]):
//!
//! * `captures/NAME/`: the headset's cameras and motion sensor (the head tracker's
//!   recorder, `codebrix_hmd_tracking::RecordTarget`), with notes for the menu taps
//!   (accepted, with the heading turn, or refused, with the reason and what was measured)
//!   and for the controllers parked again by a REALIGN (written by `crate::live`);
//! * `captures/NAME-controllers.txt`: every report read from and written to each
//!   controller (timesyncs included), as `codebrix_hmd_wmr::controller::raw_report_line` writes them;
//! * `captures/NAME-left-calibration.json`, `-right-`: each controller's calibration as read;
//! * `captures/NAME-sync.txt`: the LED sync loops' history (`codebrix_hmd_tracking::sync_timeline`).
//!
//! Cost (MEASURED on the recording of a guided LED session made through the same writer
//! with every frame set kept, on the development laptop): the writer compressed 4232 frame
//! sets of 47 s in 17.5 s of CPU (about 37 % of one core, on a thread at the lowest
//! priority) and wrote 919 MB (about 20 MB/s, 1.2 GB a minute). A play session records
//! less by default (see `crate::RuntimeArgs::record_room_every`). The writer never blocks
//! the sensor or render threads (a full queue drops and counts).
//!
//! Threads: the head tracker's recorder writes the camera and motion-sensor stream on a
//! writer thread of its own; the controllers' report lines go through [`RawReportFile`]'s
//! thread (`hmd-ctrl-record`); `RecordedController` runs on the controller manager's
//! thread and only queues lines.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use codebrix_hmd_core::{Controller, ControllerEvent, Hand, HmdError, HmdResult};
use codebrix_hmd_wmr::controller::WmrController;

/// Writes raw controller report lines on a thread of its own.
pub struct RawReportFile {
    sender: Mutex<Option<std::sync::mpsc::Sender<String>>>,
    thread: Mutex<Option<std::thread::JoinHandle<std::io::Result<u64>>>>,
    path: PathBuf,
}

impl RawReportFile {
    /// Creates `path` (it must not exist).
    pub fn create(path: &Path) -> HmdResult<Self> {
        let file = fs::OpenOptions::new().write(true).create_new(true).open(path)?;
        let (sender, receiver) = std::sync::mpsc::channel::<String>();
        let thread = std::thread::Builder::new()
            .name("hmd-ctrl-record".into())
            .spawn(move || {
                let mut out = std::io::BufWriter::new(file);
                writeln!(out, "{}", codebrix_hmd_wmr::controller::RAW_REPORTS_HEADER)?;
                let mut lines = 0u64;
                for line in receiver {
                    writeln!(out, "{line}")?;
                    lines += 1;
                }
                out.flush()?;
                Ok(lines)
            })
            .map_err(HmdError::Io)?;
        Ok(Self { sender: Mutex::new(Some(sender)), thread: Mutex::new(Some(thread)), path: path.to_path_buf() })
    }

    /// Queues one line.
    pub fn write(&self, line: String) {
        if let Some(s) = self.sender.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = s.send(line);
        }
    }

    /// Closes the file; the number of lines written.
    pub fn finish(&self) -> Option<std::io::Result<u64>> {
        self.sender.lock().unwrap_or_else(|e| e.into_inner()).take();
        let thread = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take()?;
        thread.join().ok()
    }

    /// The file.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Where a session's files go (see the module documentation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordPaths {
    /// The recording directory.
    pub dir: PathBuf,
    /// The controllers' report file.
    pub controllers: PathBuf,
    /// Left and right calibration files.
    pub calibration: [PathBuf; 2],
    /// The LED sync history.
    pub sync: PathBuf,
}

impl RecordPaths {
    /// The files of recording `name` in `captures`; an error if any exists already.
    pub fn new(captures: &Path, name: &str) -> HmdResult<Self> {
        let dir = captures.join(name);
        let paths = Self {
            controllers: captures.join(format!("{name}-controllers.txt")),
            calibration: [captures.join(format!("{name}-left-calibration.json")), captures.join(format!("{name}-right-calibration.json"))],
            sync: captures.join(format!("{name}-sync.txt")),
            dir,
        };
        for p in [&paths.dir, &paths.controllers, &paths.calibration[0], &paths.calibration[1], &paths.sync] {
            if p.exists() {
                return Err(HmdError::InvalidState(format!("{} exists already; choose another recording name", p.display())));
            }
        }
        Ok(paths)
    }
}

/// A recording name is a plain file name (letters, digits, '-', '_', '.', not first).
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// A controller whose every report is written to a [`RawReportFile`] and whose first
/// calibration read is saved.
pub(crate) struct RecordedController {
    pub inner: WmrController,
    pub label: &'static str,
    pub raw: Arc<RawReportFile>,
    pub calibration: PathBuf,
    /// The once-a-second link line (see [`LinkWindow`]).
    pub link: LinkWindow,
}

/// Counts of one second of a controller's link, written to the report file as a comment
/// line once a second: reports read, reports written, failed writes (with the last
/// errno) and how long ago the last report was read. OBSERVED: a controller's Bluetooth
/// link failed twice during recorded play sessions; in the one examined, its reports
/// arrived at a steady rate (191-204 a second) up to the last one and then stopped
/// abruptly, and the controller answered nothing for about 22 s. The cause was not
/// established. These lines exist so that the seconds before a further failure show at a
/// glance what went each way.
#[derive(Debug, Default)]
pub(crate) struct LinkWindow {
    started_ns: u64,
    read: u64,
    written: u64,
    errors: u64,
    last_errno: Option<u8>,
    last_read_ns: Option<u64>,
}

impl LinkWindow {
    /// Counts `r`; returns the line to write when a second has passed.
    fn add(&mut self, r: &codebrix_hmd_wmr::controller::RawControllerReport, label: &str) -> Option<String> {
        use codebrix_hmd_wmr::controller::RawDirection;
        if self.started_ns == 0 {
            self.started_ns = r.host_ns;
        }
        match r.direction {
            RawDirection::FromDevice => {
                self.read += 1;
                self.last_read_ns = Some(r.host_ns);
            }
            RawDirection::ToDevice => self.written += 1,
            RawDirection::WriteError => {
                self.errors += 1;
                self.last_errno = r.bytes.first().copied();
            }
        }
        self.tick(r.host_ns, label)
    }

    /// Returns the line for the second ending at `now_ns` once a second has passed (also
    /// when nothing was read: the seconds of a silent link are the ones that matter).
    fn tick(&mut self, now_ns: u64, label: &str) -> Option<String> {
        if self.started_ns == 0 {
            self.started_ns = now_ns;
            return None;
        }
        (now_ns.saturating_sub(self.started_ns) >= 1_000_000_000).then(|| {
            let line = format!(
                "# {now_ns} link {label}: {} read, {} written, {} write errors{} in the last second; last read {} ms ago",
                self.read,
                self.written,
                self.errors,
                self.last_errno.map_or(String::new(), |e| format!(" (errno {e})")),
                self.last_read_ns.map_or("never".to_string(), |t| format!("{:.0}", now_ns.saturating_sub(t) as f64 * 1e-6))
            );
            *self = Self { started_ns: now_ns, last_read_ns: self.last_read_ns, ..Self::default() };
            line
        })
    }
}

impl RecordedController {
    fn flush(&mut self) {
        let (reports, discarded) = self.inner.take_raw_reports();
        if discarded > 0 {
            self.raw.write(format!("# {}: {discarded} reports discarded (buffer full)", self.label));
        }
        for r in reports {
            self.raw.write(codebrix_hmd_wmr::controller::raw_report_line(&r, self.label));
            if let Some(line) = self.link.add(&r, self.label) {
                self.raw.write(line);
            }
        }
    }

    /// The label of a hand in the report file (as `led-check` writes it).
    pub fn label_of(hand: Hand) -> &'static str {
        if hand == Hand::Left { "Left" } else { "Right" }
    }
}

impl Controller for RecordedController {
    fn model_name(&self) -> &str {
        self.inner.model_name()
    }

    fn hand(&self) -> Option<Hand> {
        self.inner.hand()
    }

    fn read_calibration(&mut self) -> HmdResult<codebrix_hmd_core::ControllerCalibration> {
        let result = self.inner.read_calibration();
        self.flush();
        if let Some(block) = self.inner.config_block()
            && !self.calibration.exists()
        {
            let _ = fs::write(&self.calibration, &block.json);
        }
        result
    }

    fn start(&mut self) -> HmdResult<()> {
        let result = self.inner.start();
        self.flush();
        result
    }

    fn poll_events(&mut self, timeout: Duration, events: &mut Vec<ControllerEvent>) -> HmdResult<usize> {
        let result = self.inner.poll_events(timeout, events);
        self.flush();
        if let Some(line) = self.link.tick(codebrix_hmd_record::monotonic_ns(), self.label) {
            self.raw.write(line);
        }
        result
    }

    fn stop(&mut self) -> HmdResult<()> {
        let result = self.inner.stop();
        self.flush();
        let c = self.inner.led_sync_counters();
        self.raw.write(format!(
            "# {}: LED sync: clock reset {}, {} timesyncs, {} keepalives, {} skipped (link queue full), {} held back, {} clock jumps, {} reports synced, {} reports stopped, {} restarts",
            self.label,
            if c.clock_reset { "answered" } else { "not answered" },
            c.timesyncs,
            c.keepalives,
            c.writes_skipped,
            c.held_back,
            c.clock_jumps,
            c.status_synced,
            c.status_stopped,
            c.restarts
        ));
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The once-a-second link line counts what went each way, the failed writes with
    /// their errno, and keeps coming while nothing is read.
    #[test]
    fn the_link_line_counts_each_second() {
        use codebrix_hmd_wmr::controller::{RawControllerReport, RawDirection};
        let mut w = LinkWindow::default();
        let r = |t: u64, d: RawDirection, b: u8| RawControllerReport { host_ns: t, direction: d, bytes: vec![b] };
        assert!(w.add(&r(1_000_000_000, RawDirection::FromDevice, 1), "Left").is_none());
        for k in 1..200u64 {
            assert!(w.add(&r(1_000_000_000 + k * 4_000_000, RawDirection::FromDevice, 1), "Left").is_none());
        }
        assert!(w.add(&r(1_900_000_000, RawDirection::ToDevice, 3), "Left").is_none());
        assert!(w.add(&r(1_950_000_000, RawDirection::WriteError, 11), "Left").is_none());
        let line = w.tick(2_000_000_000, "Left").unwrap();
        assert!(line.contains("200 read, 1 written, 1 write errors (errno 11)"), "{line}");
        // Silent: the lines go on, the last read growing older.
        let line = w.tick(3_100_000_000, "Left").unwrap();
        assert!(line.contains("0 read, 0 written, 0 write errors") && line.contains("last read 1304 ms ago"), "{line}");
    }

    #[test]
    fn names_and_paths() {
        assert!(valid_name("game-1"));
        assert!(!valid_name("../x") && !valid_name(".x") && !valid_name(""));
        let dir = std::env::temp_dir().join(format!("hmd-record-paths-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let p = RecordPaths::new(&dir, "play").unwrap();
        assert_eq!(p.controllers.file_name().unwrap(), "play-controllers.txt");
        assert_eq!(p.sync.file_name().unwrap(), "play-sync.txt");
        fs::write(&p.controllers, "x").unwrap();
        assert!(RecordPaths::new(&dir, "play").is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
