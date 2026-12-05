//! Recording directories: the header, the writer thread and the reader.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use codebrix_hmd_core::{HeadsetCalibration, HeadsetIdentity, HmdError, HmdResult};
use codebrix_hmd_profile::{HeadsetCalibrationSource, HeadsetProfile, locate::HOW_TO_SUPPLY};
use codebrix_hmd_wmr::config::WmrConfig;
use serde_json::{Value, json};

use crate::event::{Loss, LossKind, SensorEvent};
use crate::format::{
    self, Digest, FILE_HEADER_SIZE, ImageEncoding, ImageMode, RECORD_HEADER_SIZE, kind,
};

/// Name of the header file in a recording directory.
pub const HEADER_FILE: &str = "header.json";
/// Name of the calibration file.
pub const CALIBRATION_FILE: &str = "calibration.json";
/// Name of the headset profile file: the profile the recording was made with, exactly
/// as it was given (recordings made before recordings carried their profile have none:
/// they are opened with a profile supplied by the caller).
pub const PROFILE_FILE: &str = "profile.json";
/// Name of the binary stream.
pub const STREAM_FILE: &str = "stream.bin";
/// Name of the summary written when a recording ends.
pub const SUMMARY_FILE: &str = "summary.json";

/// One head-tracking camera of a source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraEntry {
    /// Index in [`HeadsetCalibration::cameras`].
    pub index: usize,
    /// Location name (`HT0`, ...).
    pub location: String,
    /// The camera id the device uses in exposure commands (its location
    /// number: `HT0` 0, `HT1` 1; see `codebrix_hmd_wmr::camera::CameraRegion`).
    pub camera_id: u16,
    /// First column in the combined frame.
    pub x: u32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

/// What a sensor source is: its headset profile, device and capture settings.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceInfo {
    /// The headset profile the source is driven by (a recording: the one it was made
    /// with). Everything model-specific a consumer needs (tracking defaults, the camera
    /// facts, the controllers) comes from here, for a live headset, a recording and a
    /// synthetic headset alike.
    pub profile: Arc<HeadsetProfile>,
    /// Headset model name.
    pub model: String,
    /// Identification strings stored in the headset.
    pub identity: HeadsetIdentity,
    /// Camera frames per second (30 or 90).
    pub frame_rate: u32,
    /// Whether controller-tracking frames are delivered (at 90 frames per
    /// second only).
    pub controller_frames: bool,
    /// Width of the device's combined frame.
    pub combined_width: u32,
    /// Height of the combined frame, metadata row included.
    pub combined_height: u32,
    /// The head-tracking cameras, left to right in the combined frame.
    pub cameras: Vec<CameraEntry>,
    /// How exposure was controlled (free-form description).
    pub exposure: Value,
    /// How frame times were put on the motion sensor's clock (free-form
    /// description).
    pub clock: Value,
}

impl SourceInfo {
    fn to_json(&self) -> Value {
        let id = &self.identity;
        json!({
            "profile": { "file": PROFILE_FILE, "id": self.profile.id, "name": self.profile.name },
            "model": self.model,
            "identity": {
                "manufacturer": id.manufacturer,
                "device": id.device,
                "serial": id.serial,
                "uid": id.uid,
                "name": id.name,
                "revision": id.revision,
                "revision_date": id.revision_date,
            },
            "frame_rate": self.frame_rate,
            "controller_frames": self.controller_frames,
            "combined_width": self.combined_width,
            "combined_height": self.combined_height,
            "cameras": self.cameras.iter().map(|c| json!({
                "index": c.index,
                "location": c.location,
                "camera_id": c.camera_id,
                "x": c.x,
                "width": c.width,
                "height": c.height,
            })).collect::<Vec<_>>(),
            "exposure": self.exposure,
            "clock": self.clock,
        })
    }

    fn from_json(v: &Value, profile: Arc<HeadsetProfile>) -> HmdResult<Self> {
        let s = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        let n = |v: &Value, key: &str| -> HmdResult<u64> {
            v.get(key)
                .and_then(Value::as_u64)
                .ok_or_else(|| bad_header(&format!("missing {key}")))
        };
        let id = v.get("identity").cloned().unwrap_or(Value::Null);
        let cameras = v
            .get("cameras")
            .and_then(Value::as_array)
            .ok_or_else(|| bad_header("missing cameras"))?
            .iter()
            .map(|c| {
                Ok(CameraEntry {
                    index: n(c, "index")? as usize,
                    location: s(c, "location"),
                    camera_id: n(c, "camera_id")? as u16,
                    x: n(c, "x")? as u32,
                    width: n(c, "width")? as u32,
                    height: n(c, "height")? as u32,
                })
            })
            .collect::<HmdResult<Vec<_>>>()?;
        Ok(Self {
            profile,
            model: s(v, "model"),
            identity: HeadsetIdentity {
                manufacturer: s(&id, "manufacturer"),
                device: s(&id, "device"),
                serial: s(&id, "serial"),
                uid: s(&id, "uid"),
                name: s(&id, "name"),
                revision: s(&id, "revision"),
                revision_date: s(&id, "revision_date"),
            },
            frame_rate: n(v, "frame_rate")? as u32,
            controller_frames: v
                .get("controller_frames")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            combined_width: n(v, "combined_width")? as u32,
            combined_height: n(v, "combined_height")? as u32,
            cameras,
            exposure: v.get("exposure").cloned().unwrap_or(Value::Null),
            clock: v.get("clock").cloned().unwrap_or(Value::Null),
        })
    }
}

fn bad_header(what: &str) -> HmdError {
    HmdError::Protocol(format!("recording header: {what}"))
}

/// The contents of `header.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordingHeader {
    /// Format version of `stream.bin`.
    pub format_version: u32,
    /// When the recording was made (UTC, ISO 8601).
    pub created: String,
    /// Program that made it.
    pub software: String,
    /// How frame pixels are stored.
    pub image_encoding: ImageEncoding,
    /// Device and capture settings.
    pub source: SourceInfo,
}

impl RecordingHeader {
    /// The header as JSON, with a description of every file.
    pub fn to_json(&self) -> Value {
        json!({
            // The format's name, not the crate's: "hmd-record" since the first recording.
            // It stayed when the crate was renamed codebrix-hmd-record, so that recordings
            // made before the rename still open (a renamed format name made every one of
            // them fail with "not a ... header"; the format itself did not change).
            "format": "hmd-record",
            "format_version": self.format_version,
            "created": self.created,
            "software": self.software,
            "image_encoding": self.image_encoding.name(),
            "source": self.source.to_json(),
            "time_bases": {
                "host": "CLOCK_MONOTONIC of the recording computer, nanoseconds",
                "sensor": "the motion sensor's clock (ImuSample::timestamp_ns), nanoseconds",
            },
            "files": {
                HEADER_FILE: "this header",
                PROFILE_FILE: "the headset profile the recording was made with, exactly as given",
                CALIBRATION_FILE: "the calibration JSON exactly as stored in the headset (for a headset whose profile carries its calibration inline: that calibration)",
                STREAM_FILE: "the records (see the codebrix-hmd-record crate documentation)",
                SUMMARY_FILE: "counters written when the recording ended",
            },
        })
    }

    /// Reads the header from JSON; `profile` is the recording's headset profile (see
    /// [`Recording::open`]).
    pub fn from_json(v: &Value, profile: Arc<HeadsetProfile>) -> HmdResult<Self> {
        if v.get("format").and_then(Value::as_str) != Some("hmd-record") {
            return Err(bad_header("not a recording header (format \"hmd-record\" expected)"));
        }
        let format_version = v
            .get("format_version")
            .and_then(Value::as_u64)
            .ok_or_else(|| bad_header("missing format_version"))? as u32;
        if format_version != format::FORMAT_VERSION {
            return Err(bad_header(&format!(
                "format version {format_version}, this program reads {}",
                format::FORMAT_VERSION
            )));
        }
        Ok(Self {
            format_version,
            created: v.get("created").and_then(Value::as_str).unwrap_or("").to_string(),
            software: v.get("software").and_then(Value::as_str).unwrap_or("").to_string(),
            image_encoding: v
                .get("image_encoding")
                .and_then(Value::as_str)
                .and_then(ImageEncoding::from_name)
                .ok_or_else(|| bad_header("unknown image_encoding"))?,
            source: SourceInfo::from_json(
                v.get("source").ok_or_else(|| bad_header("missing source"))?,
                profile,
            )?,
        })
    }
}

/// The current UTC time as `YYYY-MM-DDTHH:MM:SSZ`.
pub fn utc_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    utc_string(secs)
}

/// Formats seconds since 1970 as `YYYY-MM-DDTHH:MM:SSZ`.
pub fn utc_string(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rest = secs % 86_400;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + (month <= 2) as i64;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// Settings of a [`RecordingWriter`].
#[derive(Debug, Clone)]
pub struct WriterOptions {
    /// How to store frame pixels.
    pub encoding: ImageEncoding,
    /// Events the queue to the writer thread holds before new ones are
    /// dropped (and counted).
    pub queue_depth: usize,
    /// Name of the program writing.
    pub software: String,
    /// Keep one room-tracking frame set in this many (1: all; 0: none). Controller
    /// (short-exposure) frame sets, motion sensor reports and notes are always kept. In a
    /// recorded play session (cameras at 90 frames per second, images in the `rice1` codec) the room
    /// frame sets were 58 % of the stream (588 MB a minute, 326 kB each), the controller
    /// frame sets 40 % (417 MB a minute, 113 to 118 kB each), the motion sensor reports
    /// 1.5 %. What is left out is counted ([`WriterStats::frames_left_out`]) and said in a
    /// note at the start.
    pub room_frames_every: u32,
    /// Camera frames are kept only for this long from the start, seconds (`None`: no
    /// limit); afterwards no frame sets at all, while every other event (motion sensor
    /// reports, exposure changes, losses, notes) goes on (a note marks the moment).
    pub max_frame_seconds: Option<f64>,
    /// Run the writer thread (which also encodes the images) at the lowest
    /// priority (nice 19), so that it never takes a CPU from the threads
    /// that render and read the sensors. When the machine is fully busy it
    /// then falls behind first; the queue absorbs that for a while, and what
    /// still does not fit is dropped and counted.
    pub background: bool,
}

/// The start of the note a recording gets when it keeps fewer camera frames than it was
/// given ([`WriterOptions::room_frames_every`], [`WriterOptions::max_frame_seconds`]).
pub const LEAN_NOTE: &str = "lean recording";
/// The start of the note marking where a recording's camera frames end
/// ([`WriterOptions::max_frame_seconds`]).
pub const CAMERA_FRAMES_END_NOTE: &str = "camera frames end here";

/// The default [`WriterOptions::queue_depth`]: about 7 s of a headset's
/// events (motion sensor reports at 250 per second, frame sets at 30), at
/// most about 135 MB of queued images, so that a writer in the background
/// can catch up after the machine was busy for a few seconds.
pub const DEFAULT_QUEUE_DEPTH: usize = 2048;

impl Default for WriterOptions {
    fn default() -> Self {
        Self {
            encoding: ImageEncoding::Rice1,
            queue_depth: DEFAULT_QUEUE_DEPTH,
            software: format!("codebrix-hmd-record {}", env!("CARGO_PKG_VERSION")),
            room_frames_every: 1,
            max_frame_seconds: None,
            background: true,
        }
    }
}

/// Counters of a [`RecordingWriter`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WriterStats {
    /// Events handed to [`RecordingWriter::push`].
    pub events_offered: u64,
    /// Events written (loss records the writer adds included).
    pub events_written: u64,
    /// Frame sets written.
    pub frames_written: u64,
    /// Frame sets dropped because the queue was full.
    pub frames_dropped: u64,
    /// Other events dropped because the queue was full.
    pub events_dropped: u64,
    /// Bytes written to `stream.bin`.
    pub bytes_written: u64,
    /// Bytes of frame pixels before encoding.
    pub image_bytes_raw: u64,
    /// Bytes of frame pixels as stored.
    pub image_bytes_stored: u64,
    /// Most events waiting in the queue at once.
    pub queue_high_water: u64,
    /// Time the writer thread spent encoding, in nanoseconds.
    pub encode_ns: u64,
    /// Time the writer thread spent writing, in nanoseconds.
    pub write_ns: u64,
    /// Digest of the events written (see [`Digest`]).
    pub digest: u64,
    /// Frame sets left out on purpose ([`WriterOptions::room_frames_every`],
    /// [`WriterOptions::max_frame_seconds`]).
    pub frames_left_out: u64,
}

impl WriterStats {
    /// Raw size of the frame pixels divided by their stored size.
    pub fn compression_ratio(&self) -> f64 {
        self.image_bytes_raw as f64 / self.image_bytes_stored.max(1) as f64
    }

    /// As JSON.
    pub fn to_json(&self) -> Value {
        json!({
            "events_offered": self.events_offered,
            "events_written": self.events_written,
            "frames_written": self.frames_written,
            "frames_dropped": self.frames_dropped,
            "frames_left_out": self.frames_left_out,
            "events_dropped": self.events_dropped,
            "bytes_written": self.bytes_written,
            "image_bytes_raw": self.image_bytes_raw,
            "image_bytes_stored": self.image_bytes_stored,
            "compression_ratio": self.compression_ratio(),
            "queue_high_water": self.queue_high_water,
            "encode_seconds": self.encode_ns as f64 / 1e9,
            "write_seconds": self.write_ns as f64 / 1e9,
            "digest": format!("{:016x}", self.digest),
        })
    }
}

#[derive(Debug, Default)]
struct Shared {
    events_written: AtomicU64,
    frames_written: AtomicU64,
    bytes_written: AtomicU64,
    image_bytes_raw: AtomicU64,
    image_bytes_stored: AtomicU64,
    queued: AtomicU64,
    queue_high_water: AtomicU64,
    encode_ns: AtomicU64,
    write_ns: AtomicU64,
    digest: AtomicU64,
}

struct Message {
    event: SensorEvent,
    frames_dropped_before: u64,
    events_dropped_before: u64,
}

/// Writes a recording directory: `header.json`, `profile.json` (the source's headset
/// profile, exactly as given) and `calibration.json` at once, `stream.bin` from a writer thread fed through a bounded queue, and
/// `summary.json` at the end.
///
/// [`push`](Self::push) never blocks: if the queue is full (the disk cannot
/// keep up), the event is dropped and counted, and the next event that gets
/// through is preceded in the stream by a [`Loss`] record saying how many
/// were dropped.
pub struct RecordingWriter {
    dir: PathBuf,
    header: RecordingHeader,
    sender: Option<SyncSender<Message>>,
    thread: Option<JoinHandle<HmdResult<()>>>,
    shared: Arc<Shared>,
    offered: u64,
    frames_dropped: u64,
    events_dropped: u64,
    pending_frames_dropped: u64,
    pending_events_dropped: u64,
    started: Instant,
    room_frames_every: u32,
    max_frame_seconds: Option<f64>,
    room_frames_seen: u64,
    frames_left_out: u64,
    frames_ended: bool,
}

impl std::fmt::Debug for RecordingWriter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecordingWriter")
            .field("dir", &self.dir)
            .field("stats", &self.stats())
            .finish_non_exhaustive()
    }
}

impl RecordingWriter {
    /// Creates the directory `dir` (which must not exist yet), writes the
    /// header and calibration, and starts the writer thread.
    pub fn create(
        dir: &Path,
        source: &SourceInfo,
        calibration_json: &[u8],
        options: &WriterOptions,
    ) -> HmdResult<Self> {
        if dir.exists() {
            return Err(HmdError::InvalidState(format!(
                "{} exists already",
                dir.display()
            )));
        }
        fs::create_dir_all(dir)?;
        let header = RecordingHeader {
            format_version: format::FORMAT_VERSION,
            created: utc_now(),
            software: options.software.clone(),
            image_encoding: options.encoding,
            source: source.clone(),
        };
        let text = serde_json::to_string_pretty(&header.to_json())
            .map_err(|e| HmdError::InvalidState(e.to_string()))?;
        fs::write(dir.join(HEADER_FILE), text + "\n")?;
        fs::write(dir.join(PROFILE_FILE), source.profile.text())?;
        fs::write(dir.join(CALIBRATION_FILE), calibration_json)?;
        let file = File::create(dir.join(STREAM_FILE))?;
        let (sender, receiver) = mpsc::sync_channel(options.queue_depth.max(1));
        let shared = Arc::new(Shared::default());
        let thread_shared = shared.clone();
        let encoding = options.encoding;
        let background = options.background;
        // Thread names stay within Linux's 15 bytes (the kernel keeps no more; tools find threads
        // by name in /proc/self/task/*/comm).
        let thread = thread::Builder::new()
            .name("hmd-rec-writer".to_string())
            .spawn(move || {
                if background {
                    // Best effort: lowering one's own priority needs no
                    // privileges; if it fails the writer still works. A
                    // short time slice inherited from the creating thread
                    // (a latency-critical one) is given back as well.
                    let _ = codebrix_hmd_v4l2::sched::set_current_thread_default_slice();
                    let _ = codebrix_hmd_v4l2::sched::set_current_thread_nice(19);
                }
                write_stream(file, receiver, &thread_shared, encoding)
            })
            .map_err(HmdError::Io)?;
        Ok(Self {
            dir: dir.to_path_buf(),
            header,
            sender: Some(sender),
            thread: Some(thread),
            shared,
            offered: 0,
            frames_dropped: 0,
            events_dropped: 0,
            pending_frames_dropped: 0,
            pending_events_dropped: 0,
            started: Instant::now(),
            room_frames_every: options.room_frames_every,
            max_frame_seconds: options.max_frame_seconds,
            room_frames_seen: 0,
            frames_left_out: 0,
            frames_ended: false,
        })
        .map(|mut w| {
            if options.room_frames_every != 1 || options.max_frame_seconds.is_some() {
                let text = format!(
                    "{}: room frame sets kept {}{}",
                    LEAN_NOTE,
                    match options.room_frames_every {
                        0 => "none".to_string(),
                        n => format!("1 in {n}"),
                    },
                    options.max_frame_seconds.map_or(String::new(), |s| format!("; camera frames for the first {s:.0} s only"))
                );
                let _ = w.push(SensorEvent::Note(crate::event::Note { host_ns: crate::monotonic_ns(), text }));
            }
            w
        })
    }

    /// The recording directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The header written.
    pub fn header(&self) -> &RecordingHeader {
        &self.header
    }

    /// Queues an event for writing. Returns `Ok(false)` if it was dropped
    /// because the queue is full, an error if the writer thread has stopped
    /// (call [`finish`](Self::finish) to learn why).
    pub fn push(&mut self, event: SensorEvent) -> HmdResult<bool> {
        // Frames left out on purpose (not drops: nothing is wrong).
        if let SensorEvent::Frames(set) = &event {
            if !self.frames_ended && self.max_frame_seconds.is_some_and(|m| self.started.elapsed().as_secs_f64() > m) {
                self.frames_ended = true;
                let text = format!("{CAMERA_FRAMES_END_NOTE} (the limit of {:.0} s); motion sensor reports and notes go on", self.max_frame_seconds.unwrap_or(0.0));
                let _ = self.push(SensorEvent::Note(crate::event::Note { host_ns: crate::monotonic_ns(), text }));
            }
            let room = set.kind() != Some(codebrix_hmd_core::CameraFrameKind::ControllerTracking);
            let keep_room = || {
                let k = self.room_frames_seen;
                match self.room_frames_every {
                    0 => false,
                    n => k % u64::from(n) == 0,
                }
            };
            let keep = !self.frames_ended && (!room || keep_room());
            if room {
                self.room_frames_seen += 1;
            }
            if !keep {
                self.frames_left_out += 1;
                return Ok(true);
            }
        }
        let sender = self
            .sender
            .as_ref()
            .ok_or_else(|| HmdError::InvalidState("the writer is finished".to_string()))?;
        self.offered += 1;
        let is_frame = matches!(event, SensorEvent::Frames(_));
        let message = Message {
            event,
            frames_dropped_before: self.pending_frames_dropped,
            events_dropped_before: self.pending_events_dropped,
        };
        // Count it as queued before it can be taken off the queue.
        let queued = self.shared.queued.fetch_add(1, Ordering::Relaxed) + 1;
        match sender.try_send(message) {
            Ok(()) => {
                self.shared
                    .queue_high_water
                    .fetch_max(queued, Ordering::Relaxed);
                self.pending_frames_dropped = 0;
                self.pending_events_dropped = 0;
                Ok(true)
            }
            Err(TrySendError::Full(_)) => {
                self.shared.queued.fetch_sub(1, Ordering::Relaxed);
                if is_frame {
                    self.frames_dropped += 1;
                    self.pending_frames_dropped += 1;
                } else {
                    self.events_dropped += 1;
                    self.pending_events_dropped += 1;
                }
                Ok(false)
            }
            Err(TrySendError::Disconnected(_)) => {
                self.shared.queued.fetch_sub(1, Ordering::Relaxed);
                Err(HmdError::InvalidState(
                    "the recording writer stopped".to_string(),
                ))
            }
        }
    }

    /// The counters so far.
    pub fn stats(&self) -> WriterStats {
        let s = &self.shared;
        let get = |a: &AtomicU64| a.load(Ordering::Relaxed);
        WriterStats {
            events_offered: self.offered,
            events_written: get(&s.events_written),
            frames_written: get(&s.frames_written),
            frames_dropped: self.frames_dropped,
            events_dropped: self.events_dropped,
            bytes_written: get(&s.bytes_written),
            image_bytes_raw: get(&s.image_bytes_raw),
            image_bytes_stored: get(&s.image_bytes_stored),
            queue_high_water: get(&s.queue_high_water),
            encode_ns: get(&s.encode_ns),
            write_ns: get(&s.write_ns),
            digest: get(&s.digest),
            frames_left_out: self.frames_left_out,
        }
    }

    /// Events waiting in the queue.
    pub fn queued(&self) -> u64 {
        self.shared.queued.load(Ordering::Relaxed)
    }

    /// Ends the recording: lets the writer thread write what is queued and
    /// the end record, then writes `summary.json` with the writer's counters
    /// and `extra` (anything the caller wants to keep). Returns the final
    /// counters, or the error that stopped the writer.
    pub fn finish(mut self, extra: Value) -> HmdResult<WriterStats> {
        let result = self.stop_thread();
        // Drops not yet reported in the stream (none could follow them).
        let stats = self.stats();
        let summary = json!({
            "complete": result.is_ok(),
            "error": result.as_ref().err().map(|e| e.to_string()),
            "writer": stats.to_json(),
            "writer_wall_seconds": self.started.elapsed().as_secs_f64(),
            "unreported_drops_at_end": {
                "frames": self.pending_frames_dropped,
                "events": self.pending_events_dropped,
            },
            "extra": extra,
        });
        let text = serde_json::to_string_pretty(&summary)
            .map_err(|e| HmdError::InvalidState(e.to_string()))?;
        fs::write(self.dir.join(SUMMARY_FILE), text + "\n")?;
        result.map(|()| stats)
    }

    fn stop_thread(&mut self) -> HmdResult<()> {
        self.sender = None;
        match self.thread.take() {
            Some(thread) => thread
                .join()
                .unwrap_or_else(|_| Err(HmdError::InvalidState("writer thread panicked".into()))),
            None => Ok(()),
        }
    }
}

impl Drop for RecordingWriter {
    fn drop(&mut self) {
        let _ = self.stop_thread();
    }
}

fn write_stream(
    file: File,
    receiver: Receiver<Message>,
    shared: &Shared,
    encoding: ImageEncoding,
) -> HmdResult<()> {
    let mut out = BufWriter::with_capacity(8 << 20, file);
    out.write_all(&format::file_header())?;
    shared
        .bytes_written
        .fetch_add(FILE_HEADER_SIZE as u64, Ordering::Relaxed);
    let mut digest = Digest::default();
    let mut payload = Vec::new();
    let mut record = Vec::new();
    let mut events = 0u64;
    let write = |kind: u8,
                     host_ns: u64,
                     payload: &[u8],
                     out: &mut BufWriter<File>,
                     record: &mut Vec<u8>|
     -> HmdResult<()> {
        record.clear();
        format::encode_record(kind, host_ns, payload, record);
        let started = Instant::now();
        out.write_all(record)?;
        shared
            .write_ns
            .fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
        shared
            .bytes_written
            .fetch_add(record.len() as u64, Ordering::Relaxed);
        Ok(())
    };
    for message in receiver {
        shared.queued.fetch_sub(1, Ordering::Relaxed);
        let host_ns = message.event.host_ns();
        for (kind, count) in [
            (LossKind::WriterFramesDropped, message.frames_dropped_before),
            (LossKind::WriterEventsDropped, message.events_dropped_before),
        ] {
            if count > 0 {
                let loss = SensorEvent::Loss(Loss {
                    host_ns,
                    kind,
                    count,
                });
                payload.clear();
                let prefix = format::encode_payload(&loss, ImageMode::Store(encoding), &mut payload)?;
                digest.update_encoded(kind::LOSS, host_ns, &payload, prefix);
                write(kind::LOSS, host_ns, &payload, &mut out, &mut record)?;
                events += 1;
            }
        }
        let event = &message.event;
        payload.clear();
        let started = Instant::now();
        let prefix = format::encode_payload(event, ImageMode::Store(encoding), &mut payload)?;
        shared
            .encode_ns
            .fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
        let kind = format::event_kind(event);
        digest.update_encoded(kind, host_ns, &payload, prefix);
        write(kind, host_ns, &payload, &mut out, &mut record)?;
        events += 1;
        if let SensorEvent::Frames(set) = event {
            if let Some((buffer, _, _)) = set.combined() {
                shared
                    .image_bytes_raw
                    .fetch_add(buffer.len() as u64, Ordering::Relaxed);
            }
            // The stored pixels follow the prefix, an encoding byte and a
            // length.
            shared
                .image_bytes_stored
                .fetch_add((payload.len() - prefix - 5) as u64, Ordering::Relaxed);
            shared.frames_written.fetch_add(1, Ordering::Relaxed);
        }
        shared.events_written.store(events, Ordering::Relaxed);
        shared.digest.store(digest.value(), Ordering::Relaxed);
    }
    let end = format::end_payload(events, digest.value());
    write(kind::END, crate::monotonic_ns(), &end, &mut out, &mut record)?;
    let file = out
        .into_inner()
        .map_err(|e| HmdError::Io(e.into_error()))?;
    file.sync_all()?;
    Ok(())
}

/// An open recording directory.
#[derive(Debug, Clone)]
pub struct Recording {
    /// The directory.
    pub dir: PathBuf,
    /// The header (its source's profile is the recording's headset profile).
    pub header: RecordingHeader,
    /// Whether the profile came from the recording itself (`profile.json`); false when
    /// the caller supplied it for a recording that carries none.
    pub profile_carried: bool,
    /// The calibration JSON as stored in the headset.
    pub calibration_json: Vec<u8>,
    /// The parsed calibration.
    pub config: WmrConfig,
    /// The calibration in model-independent form.
    pub calibration: HeadsetCalibration,
    /// The summary, if the recording ended cleanly enough to write one.
    pub summary: Option<Value>,
}

impl Recording {
    /// Opens a recording directory and reads its header, headset profile and
    /// calibration.
    ///
    /// A recording is played back as the headset it was made with: the profile it
    /// carries (`profile.json`) is used, always. `fallback` is used only for a recording
    /// that carries none (made before recordings carried their profile); with neither,
    /// the recording is refused with how to supply one. The calibration is read from the
    /// recording's `calibration.json` by the family's procedure, or, for a profile whose
    /// calibration is inline, taken from the profile.
    pub fn open(dir: &Path, fallback: Option<&Arc<HeadsetProfile>>) -> HmdResult<Self> {
        let text = fs::read_to_string(dir.join(HEADER_FILE))?;
        let value: Value =
            serde_json::from_str(&text).map_err(|e| bad_header(&e.to_string()))?;
        let profile_path = dir.join(PROFILE_FILE);
        let (profile, profile_carried) = match fs::read_to_string(&profile_path) {
            Ok(text) => (
                HeadsetProfile::parse_shared(&text)
                    .map_err(|e| HmdError::InvalidState(format!("{}: {e}", profile_path.display())))?,
                true,
            ),
            Err(e) if e.kind() == ErrorKind::NotFound => match fallback {
                Some(p) => (Arc::clone(p), false),
                None => {
                    return Err(HmdError::InvalidState(format!(
                        "the recording {} carries no headset profile (it was made before recordings carried one); give it the profile of the headset it was made with ({})",
                        dir.display(),
                        HOW_TO_SUPPLY.trim_start_matches("no headset profile: ")
                    )));
                }
            },
            Err(e) => return Err(e.into()),
        };
        codebrix_hmd_wmr::check_family(&profile)?;
        let header = RecordingHeader::from_json(&value, Arc::clone(&profile))?;
        let calibration_json = fs::read(dir.join(CALIBRATION_FILE))?;
        let (config, calibration) = match &profile.calibration {
            HeadsetCalibrationSource::Device(_) => {
                let config = WmrConfig::parse(&calibration_json).map_err(HmdError::Calibration)?;
                let calibration = config.to_core(header.source.identity.clone());
                (config, calibration)
            }
            HeadsetCalibrationSource::Inline(inline) => (WmrConfig::from_core(inline), (**inline).clone()),
        };
        let summary = fs::read_to_string(dir.join(SUMMARY_FILE))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok());
        Ok(Self {
            dir: dir.to_path_buf(),
            header,
            profile_carried,
            calibration_json,
            config,
            calibration,
            summary,
        })
    }

    /// Starts reading the events from the beginning.
    pub fn events(&self) -> HmdResult<EventReader> {
        EventReader::open(&self.dir.join(STREAM_FILE))
    }
}

/// What reading a stream found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReadStats {
    /// Records read (end record included).
    pub records: u64,
    /// Events delivered.
    pub events: u64,
    /// Bytes read.
    pub bytes: u64,
    /// Records skipped because their CRC did not match or they did not
    /// decode.
    pub bad_records: u64,
    /// Frame sets whose decoded pixels did not match the CRC taken when
    /// they were recorded.
    pub image_mismatches: u64,
    /// The stream ended without its end record (the recording was cut
    /// short) or with a damaged record header.
    pub truncated: bool,
    /// The end record's event count and digest, if present.
    pub end: Option<(u64, u64)>,
    /// Digest of the events delivered.
    pub digest: u64,
}

impl ReadStats {
    /// Whether everything read back as written: an end record, no damaged
    /// records or images, and the end record's count and digest equal to
    /// those of the events delivered. `None` until the end was reached.
    pub fn intact(&self) -> Option<bool> {
        let (events, digest) = self.end?;
        Some(
            !self.truncated
                && self.bad_records == 0
                && self.image_mismatches == 0
                && events == self.events
                && digest == self.digest,
        )
    }
}

/// A record read and checked, not yet decoded.
struct RawRecord {
    kind: u8,
    host_ns: u64,
    payload: Vec<u8>,
}

/// A decoded record: the event, whether its pixels matched their CRC, and
/// the bytes the digest covers.
type Decoded = (SensorEvent, bool, Vec<u8>);

fn decode_record(record: &RawRecord) -> Option<Decoded> {
    let (event, image_ok) = format::decode_payload(record.kind, record.host_ns, &record.payload).ok()?;
    let mut covered = Vec::new();
    format::encode_payload(&event, ImageMode::CrcOnly, &mut covered).ok()?;
    Some((event, image_ok, covered))
}

/// Reads the events of a `stream.bin` in order.
///
/// Records are read in batches; the frames of a batch are decoded on
/// several threads (see [`set_threads`](Self::set_threads)), and the events
/// are delivered in stream order.
pub struct EventReader {
    reader: BufReader<File>,
    digest: Digest,
    stats: ReadStats,
    done: bool,
    threads: usize,
    ready: VecDeque<Decoded>,
}

impl std::fmt::Debug for EventReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventReader")
            .field("stats", &self.stats)
            .field("threads", &self.threads)
            .finish_non_exhaustive()
    }
}

impl EventReader {
    /// Opens a stream file.
    pub fn open(path: &Path) -> HmdResult<Self> {
        let mut reader = BufReader::with_capacity(4 << 20, File::open(path)?);
        let mut header = [0u8; FILE_HEADER_SIZE];
        reader.read_exact(&mut header)?;
        if header[..8] != format::FILE_MAGIC {
            return Err(HmdError::Protocol(format!(
                "{} is not a recording stream",
                path.display()
            )));
        }
        let version = u32::from_le_bytes(header[8..12].try_into().expect("4 bytes"));
        if version != format::FORMAT_VERSION {
            return Err(HmdError::Protocol(format!(
                "stream format version {version}, this program reads {}",
                format::FORMAT_VERSION
            )));
        }
        let threads = thread::available_parallelism().map_or(1, |n| n.get()).min(4);
        Ok(Self {
            reader,
            digest: Digest::default(),
            stats: ReadStats {
                bytes: FILE_HEADER_SIZE as u64,
                ..ReadStats::default()
            },
            done: false,
            threads,
            ready: VecDeque::new(),
        })
    }

    /// Sets how many threads decode frames (1: all on the caller's thread).
    /// The default is the number of processors, at most 4.
    pub fn set_threads(&mut self, threads: usize) {
        self.threads = threads.max(1);
    }

    /// What was read so far (counts and digest cover the events delivered).
    pub fn stats(&self) -> ReadStats {
        ReadStats {
            digest: self.digest.value(),
            ..self.stats
        }
    }

    /// Reads up to `buf.len()` bytes; returns how many (fewer only at the
    /// end of the file).
    fn fill(&mut self, buf: &mut [u8]) -> HmdResult<usize> {
        let mut got = 0;
        while got < buf.len() {
            match self.reader.read(&mut buf[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(got)
    }

    /// Reads the next record whose CRC matches; `None` at the end.
    fn read_record(&mut self) -> HmdResult<Option<RawRecord>> {
        while !self.done {
            let mut header = [0u8; RECORD_HEADER_SIZE];
            let got = self.fill(&mut header)?;
            let Ok(record) = format::decode_record_header(&header) else {
                // A partial header, or garbage where a record should start.
                self.stats.truncated = true;
                self.done = true;
                break;
            };
            if got < RECORD_HEADER_SIZE {
                self.stats.truncated = true;
                self.done = true;
                break;
            }
            let mut payload = vec![0u8; record.length];
            let got = self.fill(&mut payload)?;
            self.stats.bytes += (RECORD_HEADER_SIZE + got) as u64;
            if got < record.length {
                self.stats.truncated = true;
                self.done = true;
                break;
            }
            self.stats.records += 1;
            if crate::crc32::crc32(&payload) != record.crc {
                self.stats.bad_records += 1;
                continue;
            }
            if record.kind == kind::END {
                self.stats.end = format::decode_end(&payload).ok();
                if self.stats.end.is_none() {
                    self.stats.bad_records += 1;
                }
                self.done = true;
                break;
            }
            return Ok(Some(RawRecord {
                kind: record.kind,
                host_ns: record.host_ns,
                payload,
            }));
        }
        Ok(None)
    }

    /// Reads a batch of records and decodes it.
    fn fill_batch(&mut self) -> HmdResult<()> {
        let mut batch = Vec::new();
        let mut frames = Vec::new();
        while frames.len() < 4 * self.threads && batch.len() < 4096 {
            let Some(record) = self.read_record()? else { break };
            if record.kind == kind::FRAMES {
                frames.push(batch.len());
            }
            batch.push(record);
        }
        let mut decoded: Vec<Option<Decoded>> = (0..batch.len()).map(|_| None).collect();
        let mut done = vec![false; batch.len()];
        if self.threads > 1 && frames.len() > 1 {
            let threads = self.threads.min(frames.len());
            let batch = &batch;
            let results: Vec<Vec<(usize, Option<Decoded>)>> = thread::scope(|scope| {
                let workers: Vec<_> = (0..threads)
                    .map(|t| {
                        let mine: Vec<usize> = frames.iter().copied().skip(t).step_by(threads).collect();
                        scope.spawn(move || {
                            mine.into_iter()
                                .map(|i| (i, decode_record(&batch[i])))
                                .collect::<Vec<_>>()
                        })
                    })
                    .collect();
                workers
                    .into_iter()
                    .map(|w| w.join().unwrap_or_default())
                    .collect()
            });
            for (i, result) in results.into_iter().flatten() {
                decoded[i] = result;
                done[i] = true;
            }
        }
        for (i, record) in batch.iter().enumerate() {
            if !done[i] {
                decoded[i] = decode_record(record);
            }
        }
        for result in decoded {
            match result {
                Some(d) => self.ready.push_back(d),
                None => self.stats.bad_records += 1,
            }
        }
        Ok(())
    }

    /// The next event, or `None` at the end of the stream. Damaged records
    /// are skipped and counted (see [`stats`](Self::stats)).
    pub fn next_event(&mut self) -> HmdResult<Option<SensorEvent>> {
        while self.ready.is_empty() && !self.done {
            self.fill_batch()?;
        }
        let Some((event, image_ok, covered)) = self.ready.pop_front() else {
            return Ok(None);
        };
        if !image_ok {
            self.stats.image_mismatches += 1;
        }
        self.digest
            .update_encoded(format::event_kind(&event), event.host_ns(), &covered, covered.len());
        self.stats.events += 1;
        Ok(Some(event))
    }
}

impl Iterator for EventReader {
    type Item = HmdResult<SensorEvent>;

    fn next(&mut self) -> Option<Self::Item> {
        self.next_event().transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_dates() {
        assert_eq!(utc_string(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_string(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(utc_string(1_796_169_342), "2026-12-01T23:55:42Z");
    }
}
