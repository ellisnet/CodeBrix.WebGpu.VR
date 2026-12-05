//! Recording and replay of a headset's head-tracking cameras and motion
//! sensor, for developing and testing tracking offline.
//!
//! * [`SensorSource`] is the one interface a tracker reads from. A
//!   [`LiveHeadset`] (a Windows Mixed Reality headset's motion sensor and
//!   cameras, as its headset profile describes them, with automatic exposure)
//!   and a [`Replay`] of a recording both implement it and deliver identical
//!   [`SensorEvent`]s; [`TimeOrdered`] re-orders
//!   either by time on the motion sensor's clock.
//! * [`RecordingWriter`] writes a recording; [`Recording`] and
//!   [`EventReader`] read one back.
//! * [`time_offset`] estimates the offset between the cameras' frame times
//!   and the motion sensor's clock from a recording with rotation in it;
//!   [`synthetic`] makes recordings with a known offset to test it.
//! * [`codec`] is the lossless image codec of the stored frames, [`format`](mod@format)
//!   the byte layout below, [`rotation`] and [`flow`] the image-rotation
//!   measurement [`time_offset`] relies on.
//!
//! The device side (report layouts, the camera stream, the clock estimate)
//! lives in `codebrix_hmd_wmr`; the trackers that consume a [`SensorSource`] are in
//! `codebrix_hmd_vio` (head position) and `codebrix_hmd_tracking`.
//!
//! # Recording format (version 1)
//!
//! A recording is a directory with five files:
//!
//! * `header.json`: format name (`"hmd-record"`, the format's name whatever the
//!   crate is called: recordings carrying it must keep opening) and version, creation time
//!   (UTC), the program that wrote it, the image encoding, and the source:
//!   headset model and identity strings (serial number and so on), frame
//!   rate, whether controller-tracking frames are included, the size of the
//!   device's combined frame, each head-tracking camera (calibration index,
//!   location, device camera number, column, size), how exposure was
//!   controlled (the automatic exposure settings or the fixed values) and
//!   how frame times were put on the motion sensor's clock.
//! * `profile.json`: the headset profile the recording was made with, exactly as
//!   given; a recording is always played back as that headset (recordings made before
//!   recordings carried their profile need one supplied).
//! * `calibration.json`: the calibration JSON exactly as stored in the
//!   headset.
//! * `stream.bin`: every event, in the order the live process received
//!   them.
//! * `summary.json`: written when recording ends: counters of what was
//!   written, dropped and lost, the stream digest, throughput, the final
//!   exposure, durations. A recording without it was cut short.
//!
//! `stream.bin` is little-endian throughout. It starts with a 16-byte file
//! header (`"HMDREC\r\n"`, `u32` version 1, `u32` flags 0) followed by
//! records. Each record has a 24-byte header: `"HREC"`, `u8` kind, `u8` and
//! `u16` reserved (0), `u32` payload length, `u64` host time (nanoseconds,
//! `CLOCK_MONOTONIC`: when the event was delivered; the stream is ordered
//! by it), `u32` CRC-32 of the payload; then the payload. Kinds and
//! payloads:
//!
//! * **1, motion sensor report** (about 250 per second, so 1000 samples per
//!   second; observed in a recording of the headset kept still: 6202 reports with
//!   24808 samples over about 25 s): `u16` length and the report's
//!   bytes exactly as read from the device (report number
//!   first; the host time is when it was read, so this record is also one
//!   clock observation: sensor time of the last sample versus host time);
//!   `u8` sample count (4), then per sample: `u64` sensor timestamp (ns),
//!   calibrated acceleration (3 x `f32`, m/s^2) and angular velocity (3 x
//!   `f32`, rad/s) in the headset frame, as the driver delivers them; then
//!   the sample as decoded: `u64` gyroscope, accelerometer and video
//!   timestamps (device ticks of 100 ns), `u16` temperature, 3 x 8 `i16`
//!   gyroscope sub-samples, 3 x `i32` accelerometer values.
//! * **2, camera frames** (one record per captured moment, all cameras):
//!   `u64` frame counter, `u32` width and `u32` height of the combined frame
//!   (metadata row included), `u8` camera count, `u8` reserved, `u16`
//!   number of rows stored verbatim (the metadata row), `u32` CRC-32 of the
//!   whole uncompressed combined frame; per camera: `u32` calibration
//!   index, `u32` byte offset of its top-left pixel in the combined frame,
//!   `u32` width, `u32` height, `u8` kind (0 room, 1 controller), `u8` and
//!   `u16` reserved, `u32` gain and `f32` exposure in microseconds (both
//!   from the frame's metadata: the values the frame was taken with), `u64`
//!   frame counter, `u64` host arrival time of the frame's first USB
//!   payload, `u64` estimated middle of the exposure on the host clock,
//!   `u64` the same on the motion sensor's clock (`u64::MAX`: unknown); then
//!   `u8` image encoding (0 raw, 1 `rice1`), `u32` length and the stored
//!   combined frame. The combined frame is the device's frame as delivered:
//!   its first row holds each camera's metadata row bytes, the cameras'
//!   images lie side by side below it. `rice1` is the lossless codec in
//!   [`codec`] (metadata row verbatim).
//! * **3, exposure change** (room-tracking frames only): `u16` exposure
//!   (us), `u8` gain, `u8` state of the automatic exposure (0 starting,
//!   1 settled, 2 adjusting, 3 at maximum, 4 at minimum), `f64` brightness
//!   that led to it.
//! * **4, loss**: `u8` what (see [`LossKind`]), `u64` how many since the
//!   last loss record of that kind. Camera frames the device produced but
//!   that never arrived, frames dropped by the capture thread, motion sensor
//!   reports discarded or undecodable, and anything the writer could not
//!   keep up with are all recorded this way, where they happened.
//! * **5, note**: UTF-8 text (other headset events: proximity, buttons,
//!   firmware messages).
//! * **15, end**: `u64` number of records written before it, `u64` digest
//!   of those events (see [`format::Digest`]). Its absence means the
//!   recording was cut short.
//!
//! The reader checks every record's CRC, decodes every image and compares
//! it with the CRC taken before it was stored, and recomputes the digest
//! from the events it delivers; [`ReadStats::intact`] says whether the
//! stream read back exactly as it was written.

#![warn(missing_docs)]

pub mod codec;
pub mod crc32;
pub mod event;
pub mod flow;
pub mod format;
pub mod live;
pub mod recording;
pub mod rotation;
pub mod source;
pub mod synthetic;
pub mod time_offset;

pub use event::{
    ExposureChange, FrameSet, ImuPacket, ImuRecord, Loss, LossKind, Note, RawImuSample, SensorEvent,
};
pub use format::ImageEncoding;
pub use live::{ExposureControl, LiveConfig, LiveHeadset, LiveStats};
pub use recording::{
    CAMERA_FRAMES_END_NOTE, CameraEntry, EventReader, LEAN_NOTE, PROFILE_FILE, ReadStats, Recording, RecordingHeader, RecordingWriter,
    SourceInfo, WriterOptions, WriterStats,
};
pub use source::{Poll, Replay, ReplayPace, SensorSource, TimeOrdered};

pub use codebrix_hmd_wmr::camera::{FrameRate, FrameSettings};
/// Reads the host's `CLOCK_MONOTONIC` in nanoseconds (the host time base of
/// recordings).
pub use codebrix_hmd_wmr::monotonic_ns;
