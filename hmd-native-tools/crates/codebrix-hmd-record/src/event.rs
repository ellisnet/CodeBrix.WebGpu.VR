//! What a sensor source delivers: motion sensor reports, camera frames, and
//! the bookkeeping around them.
//!
//! These are the in-memory forms of the record kinds described in the crate
//! documentation; their byte encoding is in [`crate::format`]. The report
//! layout and its decoding are `codebrix_hmd_wmr::protocol::SensorReport`; the
//! calibration applied to each sample is `codebrix_hmd_wmr::config::WmrConfig`.

use std::sync::Arc;

use codebrix_hmd_core::{CameraFrame, CameraFrameKind, ImuSample};
use codebrix_hmd_wmr::camera::{FrameMetadata, MetadataLayout};
use codebrix_hmd_wmr::camera::auto_exposure::{AutoExposureState, ExposureSettings};
use codebrix_hmd_wmr::config::WmrConfig;
use codebrix_hmd_wmr::protocol::{DecodeError, NS_PER_TICK, SAMPLES_PER_REPORT, SensorReport};

/// One motion sample exactly as decoded from its report, before
/// calibration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawImuSample {
    /// Gyroscope timestamp in device ticks (100 ns).
    pub gyro_ticks: u64,
    /// Accelerometer timestamp in device ticks.
    pub accel_ticks: u64,
    /// The report's `video_timestamp` field for this slot, in device ticks
    /// (0 when absent). Kept for study only: on this headset the values mark
    /// events about every 20.8 ms with no fixed phase to the camera frames
    /// (see `codebrix_hmd_wmr::WmrHeadset::take_video_timestamps`), so frames are not
    /// timed from them.
    pub video_ticks: u64,
    /// Temperature reading for this slot (units unknown).
    pub temperature: u16,
    /// The eight gyroscope sub-samples per axis (sensor axes, raw units).
    pub gyro: [[i16; 8]; 3],
    /// Accelerometer reading per axis (sensor axes, raw units).
    pub accel: [i32; 3],
}

/// One motion sample: calibrated, and as decoded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImuRecord {
    /// The calibrated sample, as the driver delivers it.
    pub sample: ImuSample,
    /// The same sample as decoded from the report.
    pub raw: RawImuSample,
}

/// One motion sensor report: the bytes as received, when they arrived, and
/// the samples they carry.
#[derive(Debug, Clone, PartialEq)]
pub struct ImuPacket {
    /// Host `CLOCK_MONOTONIC` time at which the report was read, in
    /// nanoseconds. Together with [`device_ns`](Self::device_ns) this is one
    /// observation of the relation between the host and sensor clocks.
    pub host_arrival_ns: u64,
    /// The report, report number first.
    pub report: Vec<u8>,
    /// The samples, oldest first.
    pub samples: Vec<ImuRecord>,
}

impl ImuPacket {
    /// Decodes a report and calibrates its samples exactly as
    /// [`codebrix_hmd_wmr::WmrHeadset`] does.
    pub fn decode(host_arrival_ns: u64, report: &[u8], config: &WmrConfig) -> Result<Self, DecodeError> {
        let packet = SensorReport::decode(report)?;
        let samples = (0..SAMPLES_PER_REPORT)
            .map(|i| {
                let mut gyro = [[0i16; 8]; 3];
                for (axis, values) in gyro.iter_mut().enumerate() {
                    values.copy_from_slice(&packet.gyro[axis][8 * i..8 * i + 8]);
                }
                ImuRecord {
                    sample: ImuSample {
                        timestamp_ns: packet.gyro_timestamp_ns(i),
                        accel: config.calibrate_accel(packet.accel_sample(i)),
                        gyro: config.calibrate_gyro(packet.gyro_sample(i)),
                    },
                    raw: RawImuSample {
                        gyro_ticks: packet.gyro_timestamp[i],
                        accel_ticks: packet.accel_timestamp[i],
                        video_ticks: packet.video_timestamp[i],
                        temperature: packet.temperature[i],
                        gyro,
                        accel: [packet.accel[0][i], packet.accel[1][i], packet.accel[2][i]],
                    },
                }
            })
            .collect();
        Ok(Self {
            host_arrival_ns,
            report: report.to_vec(),
            samples,
        })
    }

    /// Sensor-clock time of the report's last sample, in nanoseconds: the
    /// device side of the clock observation (the report leaves the device
    /// after its last sample).
    pub fn device_ns(&self) -> u64 {
        self.samples
            .last()
            .map_or(0, |s| s.raw.gyro_ticks * NS_PER_TICK)
    }
}

/// Camera frames captured at one moment: one [`CameraFrame`] per camera,
/// all views into one buffer that holds the device's whole frame (its
/// metadata row first).
#[derive(Debug, Clone)]
pub struct FrameSet {
    /// The device's frame counter, extended to 64 bits.
    pub sequence: u64,
    /// Host time at which the complete frame was handed to the consumer, in
    /// nanoseconds (its place in the merged stream).
    pub host_delivered_ns: u64,
    /// One frame per camera, in layout order.
    pub frames: Vec<CameraFrame>,
}

impl FrameSet {
    /// The buffer all frames live in, its width (bytes per row) and height
    /// (rows). `None` if there are no frames, or they do not share one
    /// buffer and row length.
    pub fn combined(&self) -> Option<(&Arc<[u8]>, usize, usize)> {
        let first = self.frames.first()?;
        let stride = first.stride();
        let buffer = first.buffer();
        let shared = self
            .frames
            .iter()
            .all(|f| Arc::ptr_eq(f.buffer(), buffer) && f.stride() == stride);
        (shared && stride > 0 && buffer.len() % stride == 0)
            .then(|| (buffer, stride, buffer.len() / stride))
    }

    /// What the frames were exposed for (that of the first camera).
    pub fn kind(&self) -> Option<CameraFrameKind> {
        self.frames.first().map(|f| f.kind)
    }

    /// The part of the metadata row (the buffer's first row) above frame
    /// `index`, if the frames share a buffer.
    pub fn metadata_row(&self, index: usize) -> Option<&[u8]> {
        let (buffer, width, _) = self.combined()?;
        let frame = self.frames.get(index)?;
        let x = frame.buffer_offset().checked_sub(width)?;
        buffer.get(x..x + frame.width as usize)
    }

    /// The decoded metadata of frame `index`, laid out as `layout` (the model's) says.
    pub fn metadata(&self, index: usize, layout: &MetadataLayout) -> Option<FrameMetadata> {
        FrameMetadata::decode(self.metadata_row(index)?, layout).ok()
    }

    /// The earliest exposure midpoint of the frames on the sensor clock.
    pub fn sensor_time_ns(&self) -> Option<u64> {
        self.frames
            .iter()
            .filter_map(|f| f.sensor_exposure_midpoint_ns)
            .min()
    }
}

/// New exposure settings commanded to the cameras.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExposureChange {
    /// Host time at which the command was sent, in nanoseconds.
    pub host_ns: u64,
    /// The settings (sent to every head-tracking camera).
    pub settings: ExposureSettings,
    /// The brightness measure of the frame that led to the change.
    pub brightness: f64,
    /// The automatic exposure controller's state after the change.
    pub state: AutoExposureState,
}

/// What was lost.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LossKind {
    /// Camera frames the device produced that never arrived (gaps in its
    /// frame counter; includes frames the kernel driver threw away as
    /// damaged).
    CameraFramesLost,
    /// Camera frames thrown away because the capture queue was full.
    CameraFramesQueueFull,
    /// Camera frames thrown away as damaged by the capture thread.
    CameraFramesCorrupt,
    /// Raw motion sensor reports discarded because they were not collected
    /// in time.
    SensorReportsDiscarded,
    /// Motion sensor reports that could not be decoded.
    SensorReportsUndecodable,
    /// Camera frames the recording writer could not take (disk too slow).
    WriterFramesDropped,
    /// Other events the recording writer could not take.
    WriterEventsDropped,
}

impl LossKind {
    /// Every kind, in code order.
    pub const ALL: [LossKind; 7] = [
        LossKind::CameraFramesLost,
        LossKind::CameraFramesQueueFull,
        LossKind::CameraFramesCorrupt,
        LossKind::SensorReportsDiscarded,
        LossKind::SensorReportsUndecodable,
        LossKind::WriterFramesDropped,
        LossKind::WriterEventsDropped,
    ];

    /// Number used in recordings.
    pub fn code(self) -> u8 {
        match self {
            LossKind::CameraFramesLost => 1,
            LossKind::CameraFramesQueueFull => 2,
            LossKind::CameraFramesCorrupt => 3,
            LossKind::SensorReportsDiscarded => 4,
            LossKind::SensorReportsUndecodable => 5,
            LossKind::WriterFramesDropped => 6,
            LossKind::WriterEventsDropped => 7,
        }
    }

    /// The kind with number `code`.
    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.code() == code)
    }

    /// Short description.
    pub fn describe(self) -> &'static str {
        match self {
            LossKind::CameraFramesLost => "camera frames lost by the device, USB or kernel (counter gaps)",
            LossKind::CameraFramesQueueFull => "camera frames dropped (capture queue full)",
            LossKind::CameraFramesCorrupt => "camera frames dropped as damaged",
            LossKind::SensorReportsDiscarded => "motion sensor reports discarded (not collected in time)",
            LossKind::SensorReportsUndecodable => "motion sensor reports that did not decode",
            LossKind::WriterFramesDropped => "camera frames dropped by the recording writer (disk too slow)",
            LossKind::WriterEventsDropped => "other events dropped by the recording writer (disk too slow)",
        }
    }
}

/// A count of things lost since the previous report of the same kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loss {
    /// Host time at which the loss was noticed, in nanoseconds.
    pub host_ns: u64,
    /// What was lost.
    pub kind: LossKind,
    /// How many.
    pub count: u64,
}

/// Anything else the headset reported (proximity, buttons, firmware
/// messages), as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// Host time at which it was received, in nanoseconds.
    pub host_ns: u64,
    /// Description.
    pub text: String,
}

/// One item of the merged stream.
#[derive(Debug, Clone)]
pub enum SensorEvent {
    /// A motion sensor report.
    Imu(ImuPacket),
    /// Camera frames of one moment.
    Frames(FrameSet),
    /// Exposure settings were changed.
    Exposure(ExposureChange),
    /// Something was lost.
    Loss(Loss),
    /// Something else happened.
    Note(Note),
}

impl SensorEvent {
    /// Host time at which the event was delivered, in nanoseconds: the
    /// stream is in this order.
    pub fn host_ns(&self) -> u64 {
        match self {
            SensorEvent::Imu(p) => p.host_arrival_ns,
            SensorEvent::Frames(f) => f.host_delivered_ns,
            SensorEvent::Exposure(e) => e.host_ns,
            SensorEvent::Loss(l) => l.host_ns,
            SensorEvent::Note(n) => n.host_ns,
        }
    }

    /// Time on the motion sensor's clock the event belongs to: the last
    /// sample of a report, the earliest exposure midpoint of a frame set.
    /// `None` for bookkeeping events and frames without a sensor time.
    pub fn sensor_ns(&self) -> Option<u64> {
        match self {
            SensorEvent::Imu(p) => Some(p.device_ns()),
            SensorEvent::Frames(f) => f.sensor_time_ns(),
            _ => None,
        }
    }
}
