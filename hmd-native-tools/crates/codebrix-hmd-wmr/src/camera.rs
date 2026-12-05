// Protocol knowledge ported from Monado (https://gitlab.freedesktop.org/monado/monado),
// commit af5f17c441edfd145ceabe02d36177ecdf19de5f, files in src/xrt/drivers/wmr/:
//   wmr_camera.c (struct wmr_camera_gain_cmd, wmr_camera_set_exposure_gain,
//     the default exposure and gain, the metadata row read in img_xfer_cb,
//     the per-camera regions of compute_frame_size): Copyright 2021, Jan Schmidt;
//     Copyright 2021, Philipp Zabel; Copyright 2021, Jakob Bornecrantz.
//   wmr_camera.h (the meaning of the exposure and gain values):
//     Copyright 2021 Jan Schmidt.
//   wmr_protocol.h (the "Dlo+" magic, exposure and gain limits):
//     Copyright 2018, Philipp Zabel; Copyright 2020-2021, N Madsen;
//     Copyright 2020-2021, Collabora, Ltd.
//   wmr_config.h and wmr_config.c (camera location numbers used as camera
//     ids; the region of interest of each camera): Copyright 2021, Jan Schmidt.
// All licensed under the Boost Software License 1.0 (BSL-1.0); see
// THIRD-PARTY-NOTICES.txt in the workspace root.

//! The head-tracking cameras of the HoloLens Sensors device, as the headset profile's
//! `cameras` section describes them ([`CameraModel`]).
//!
//! # How the images arrive
//!
//! Monado reads the cameras of Windows Mixed Reality headsets as raw USB
//! bulk transfers from vendor interface 3. This library implements the other route a
//! model may use, the profile's `frameTransport` `"uvc"`: the images arrive through the
//! device's standard USB Video Class interfaces, which the kernel's `uvcvideo` driver
//! exposes as a V4L2 capture node, as 8-bit grey frames holding the head-tracking
//! cameras' images side by side (in calibration order) below one row of metadata, the
//! same layout Monado assembles from its bulk transfers. (Observed on the Samsung HMD
//! Odyssey (2017), HoloLens Sensors firmware `bcdDevice` 0.01: its bulk endpoint 0x85
//! stays silent, also after Monado's start command; 1280 x 481 pixels at 30 or 90 frames
//! per second, HT0 left, HT1 right.) A profile naming `"usbBulk"` is refused.
//!
//! The bulk interface is still needed: its OUT endpoint (the profile's
//! `commandChannel`) accepts Monado's exposure-and-gain command, which takes effect on
//! the UVC stream within a few frames. Monado's start and stop commands had no visible
//! effect on the Odyssey, so they are not sent; streaming is started and stopped through
//! V4L2.
//!
//! At the profile's `controllerFrames.frameRate` the device interleaves room-tracking
//! frames with controller-tracking frames in the profile's fixed `cycle` (on the
//! Odyssey at 90 frames per second: one room frame, then two controller frames 11.1 ms
//! apart, a 33.3 ms cycle, so the room frames come at 30 per second); at any other rate
//! every frame is a room-tracking frame. The controller frames' exposure after power-up
//! is the profile's `powerUp` (on the Odyssey none at all, 0 lines at gain 16: black,
//! whatever is in view); [`WmrCameras::set_controller_exposure_gain`] gives them an
//! exposure and gain of their own, addressed by the profile's `cameraIds` (2 and 3 on
//! the Odyssey). Frames are told apart by their metadata and their fixed order
//! ([`FrameClassifier`]).
//!
//! # Metadata row
//!
//! Monado reads the exposure (big-endian, in sensor lines) and the frame counter. The
//! profile's `metadataRow` gives their offsets and those of the gain, the image width
//! and height, the sensor's frame length in lines and its line length in pixel clocks
//! (16-bit fields big-endian), and `pixelClockHz` the sensor's clock. On the Odyssey
//! (observed on the device, not from the reference) the row reads 640, 480, 862 and 1856 at 30
//! frames per second and 640, 480, 555 and 960 at 90; with the 48 MHz clock its USB video
//! descriptor declares, they give exactly the frame periods (33.33 ms, 11.10 ms), and the
//! exposure field counts lines: the commanded 6000 us shows as 155 lines of 38.67 us at
//! 30 frames per second and as 300 lines of 20.00 us at 90.
//!
//! # Timing
//!
//! The frames carry no device timestamp on this headset: the UVC payload
//! headers' presentation time and source clock fields are zero, the metadata
//! row holds no time, and the motion sensor's `video_timestamp` fields mark
//! events at about 48 Hz that also occur while the cameras are off and have
//! no fixed phase to the frames. Each frame is therefore stamped with the
//! host's `CLOCK_MONOTONIC` time at which its first USB payload arrived (the
//! V4L2 buffer timestamp, [`CameraFrame::host_arrival_ns`]).
//!
//! The device sends a frame while the sensor reads it out (on the Odyssey: from the
//! first to the last USB payload takes 17.8 ms at 30 and 9.25 ms at 90 frames per
//! second, the readout time of the 462 rows after the first payload). The first payload
//! (the profile's `firstPayloadImageBytes` of image, about 19 rows on the Odyssey) thus
//! arrives that many line times after the readout starts, and the readout starts when the
//! exposure ends. (The Odyssey's 24542 bytes are inferred, not read from the device: a
//! 0x6000-byte USB video payload less its 34-byte header, the size with which the
//! payload arrival times match the sensor's line timing.)
//! [`CameraFrame::host_exposure_midpoint_ns`] is estimated from that: arrival minus the
//! first payload's rows in line times minus half the exposure. The USB and kernel
//! delay of the first payload is not included (not measurable here; expected
//! to be well under a millisecond). [`codebrix_hmd_core::ClockEstimator`], fed from
//! the motion sensor reports (see [`WmrHeadset::device_clock`](crate::WmrHeadset::device_clock)),
//! converts host times into the motion sensor's clock.
//!
//! [`auto_exposure`] adjusts exposure and gain of the room-tracking frames. The
//! controller frames get fixed settings from the application (the controller
//! tracking in `codebrix_hmd_tracking` uses 400 us and gain 24), and the controllers' LEDs
//! are pulsed into them by [`crate::controller::led`], which needs to know when
//! the controller frames are: their exposure middles, from
//! [`CameraFrame::host_exposure_midpoint_ns`]. The capture itself goes through
//! the V4L2 crate `codebrix_hmd_v4l2`.

pub mod auto_exposure;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use codebrix_hmd_core::{
    CameraFrame, CameraFrameKind, CameraPurpose, HeadsetCalibration, HmdError, HmdResult,
};
use codebrix_hmd_v4l2::{DequeuedBuffer, PIX_FMT_GREY, VideoDevice, VideoNodeInfo};
use nusb::MaybeFuture;
use nusb::transfer::{Buffer, Bulk, Out};

use codebrix_hmd_profile::{FrameKind, FrameTransport, HeadsetProfile};

use crate::protocol::DecodeError;

/// Magic number at the start of every camera command ("Dlo+").
pub const COMMAND_MAGIC: u32 = u32::from_le_bytes(*b"Dlo+");
/// Command number of the exposure-and-gain command.
pub const COMMAND_EXPOSURE_GAIN: u16 = 0x80;
/// Shortest exposure Monado uses, in microseconds (`WMR_MIN_EXPOSURE`; it bounds
/// the room frames' automatic exposure here, while the controller frames may be
/// set shorter, down to 0).
pub const MIN_EXPOSURE_US: u16 = 60;
/// Longest exposure the device accepts according to Monado, in microseconds
/// (`WMR_MAX_EXPOSURE`; Monado notes 6000 as the longest observed).
pub const MAX_EXPOSURE_US: u16 = 9000;
/// Lowest gain (Monado's `WMR_MIN_GAIN`; on the Odyssey's cameras 16 is unity,
/// see [`auto_exposure::UNITY_GAIN`]).
pub const MIN_GAIN: u8 = 16;
/// Highest gain (Monado's `WMR_MAX_GAIN`).
pub const MAX_GAIN: u8 = 255;
/// Exposure the device starts with, in microseconds (Monado's default; the
/// Odyssey's metadata after power-up matches it).
pub const DEFAULT_EXPOSURE_US: u16 = 6000;
/// Gain the device starts with.
pub const DEFAULT_GAIN: u8 = 127;
/// How long a command may take (chosen; not derived from a measurement).
const COMMAND_TIMEOUT: Duration = Duration::from_millis(500);
/// How long the capture thread waits for frames before giving up (chosen; not
/// derived from a measurement: about a hundred frame periods at 30 frames per
/// second).
const NO_FRAMES_TIMEOUT: Duration = Duration::from_secs(3);

/// Builds the exposure-and-gain command for one camera. `camera_id` is the
/// camera's location number (see [`camera_id`]).
pub fn exposure_gain_command(camera_id: u16, exposure_us: u16, gain: u8) -> [u8; 18] {
    let mut command = [0u8; 18];
    command[0..4].copy_from_slice(&COMMAND_MAGIC.to_le_bytes());
    command[4..8].copy_from_slice(&18u32.to_le_bytes());
    command[8..10].copy_from_slice(&COMMAND_EXPOSURE_GAIN.to_le_bytes());
    command[10..12].copy_from_slice(&camera_id.to_le_bytes());
    command[12..14].copy_from_slice(&exposure_us.to_le_bytes());
    command[14..16].copy_from_slice(&(gain as u16).to_le_bytes());
    command[16..18].copy_from_slice(&camera_id.to_le_bytes());
    command
}

/// The model's camera facts, from its headset profile's `cameras` section, in the
/// form the USB video capture uses (what each fact means and where it comes from is in
/// the schema document and the model's profile notes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraModel {
    /// USB vendor id of the sensor device (its video node and its command interface).
    pub vendor_id: u16,
    /// USB product id of the sensor device.
    pub product_id: u16,
    /// The USB interface that carries the camera commands.
    pub command_interface: u8,
    /// Its bulk OUT endpoint.
    pub command_endpoint: u8,
    /// The metadata row's fields and the sensor timing.
    pub metadata: MetadataLayout,
    /// The frame rates the model offers.
    pub frame_rates: Vec<FrameRate>,
    /// The controller-tracking frames, if the model has them.
    pub controller_frames: Option<ControllerFrameModel>,
}

/// Where the metadata fields are in each camera's part of the metadata row (16-bit
/// fields big-endian), and the sensor timing that turns them into time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MetadataLayout {
    /// Bytes of the row that must be present.
    pub size: usize,
    /// Offset of the gain (one byte).
    pub gain: usize,
    /// Offset of the exposure in sensor lines.
    pub exposure: usize,
    /// Offset of the image width.
    pub width: usize,
    /// Offset of the image height.
    pub height: usize,
    /// Offset of the frame length in lines.
    pub frame_lines: usize,
    /// Offset of the line length in pixel clocks.
    pub line_length: usize,
    /// Offset of the frame counter (one byte).
    pub sequence: usize,
    /// The sensor's pixel clock, hertz.
    pub pixel_clock_hz: u64,
    /// Image bytes in a frame's first USB payload.
    pub first_payload_image_bytes: usize,
}

/// The controller-tracking frames: at which rate, the cycle's length (one room frame
/// per cycle), the camera ids that address them, their settings after power-up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControllerFrameModel {
    /// The frame rate at which they occur.
    pub frame_rate: FrameRate,
    /// Frames per cycle (one of them a room frame).
    pub cycle_length: usize,
    /// The command's camera id of each camera's controller frames, by location.
    pub camera_ids: Vec<(String, u16)>,
    /// Their settings after power-up, if known.
    pub power_up: Option<FrameSettings>,
}

impl ControllerFrameModel {
    /// The camera id that addresses the controller-tracking frames of the
    /// head-tracking camera at `location` in the exposure-and-gain command.
    ///
    /// On the Samsung HMD Odyssey (2017) (measured, not taken from Monado) the device
    /// picks the target by the second camera-id field of the command (bytes 16 and 17;
    /// the first field, bytes 10 and 11, was ignored in every test): ids 0 and 1 set the
    /// room-tracking frames of `HT0` and `HT1`, ids 2 and 3 their controller-tracking
    /// frames (the numbers Monado's location list gives the display-observer cameras);
    /// ids 4 to 19, 32, 64, 128, 256 and 0x8000 changed nothing visible. The settings
    /// stay in the device across capture sessions (until it is powered off), so whoever
    /// starts the cameras must set them.
    pub fn camera_id(&self, location: &str) -> Option<u16> {
        self.camera_ids.iter().find(|(l, _)| l == location).map(|(_, id)| *id)
    }
}

impl CameraModel {
    /// The camera facts of `profile`. Refuses a profile without cameras, with a frame
    /// transport this library does not implement (`"usbBulk"`), or with a frame rate
    /// other than the 30 and 90 frames per second this code drives.
    pub fn from_profile(profile: &HeadsetProfile) -> HmdResult<Self> {
        let c = profile.cameras.as_ref().ok_or_else(|| {
            HmdError::InvalidState(format!("the headset profile \"{}\" describes no tracking cameras", profile.id))
        })?;
        if c.frame_transport != FrameTransport::Uvc {
            return Err(HmdError::InvalidState(format!(
                "the headset profile \"{}\" names the camera frame transport \"usbBulk\", which this library does not implement (only \"uvc\")",
                profile.id
            )));
        }
        let rate = |hz: u32| {
            FrameRate::from_per_second(hz).ok_or_else(|| {
                HmdError::InvalidState(format!(
                    "the headset profile \"{}\" names a camera frame rate of {hz}; this library drives 30 and 90 frames per second",
                    profile.id
                ))
            })
        };
        // The loader requires every field below with the "uvc" transport.
        let need = |v: Option<usize>, what: &str| {
            v.ok_or_else(|| HmdError::InvalidState(format!("the headset profile \"{}\" lacks cameras.{what}", profile.id)))
        };
        let m = c.metadata_row;
        let metadata = MetadataLayout {
            size: m.size,
            gain: need(m.gain, "metadataRow.gain")?,
            exposure: m.exposure,
            width: need(m.width, "metadataRow.width")?,
            height: need(m.height, "metadataRow.height")?,
            frame_lines: need(m.frame_lines, "metadataRow.frameLines")?,
            line_length: need(m.line_length, "metadataRow.lineLength")?,
            sequence: m.sequence,
            pixel_clock_hz: c.pixel_clock_hz.ok_or_else(|| HmdError::InvalidState(format!("the headset profile \"{}\" lacks cameras.pixelClockHz", profile.id)))?,
            first_payload_image_bytes: need(c.first_payload_image_bytes, "firstPayloadImageBytes")?,
        };
        let controller_frames = match &c.controller_frames {
            None => None,
            Some(f) => Some(ControllerFrameModel {
                frame_rate: rate(f.frame_rate)?,
                cycle_length: f.cycle.len(),
                camera_ids: f.camera_ids.clone(),
                power_up: f.power_up.map(|p| FrameSettings { exposure_us: p.exposure_us, gain: p.gain }),
            }),
        };
        debug_assert!(c.controller_frames.as_ref().is_none_or(|f| f.cycle.iter().filter(|k| **k == FrameKind::Room).count() == 1));
        Ok(Self {
            vendor_id: profile.headset.sensor_device.vendor_id,
            product_id: profile.headset.sensor_device.product_id,
            command_interface: c.command_channel.interface,
            command_endpoint: c.command_channel.endpoint,
            metadata,
            frame_rates: c.frame_rates.iter().map(|&hz| rate(hz)).collect::<HmdResult<_>>()?,
            controller_frames,
        })
    }

    /// The controller frames' settings after power-up, if the model has controller
    /// frames and the profile knows them.
    pub fn controller_power_up(&self) -> Option<FrameSettings> {
        self.controller_frames.as_ref().and_then(|f| f.power_up)
    }

    /// The frame rate at which controller frames occur, if any.
    pub fn controller_frame_rate(&self) -> Option<FrameRate> {
        self.controller_frames.as_ref().map(|f| f.frame_rate)
    }
}

/// The device's number for a camera location (`HT0`, `HT1`, ...), used as
/// the camera id in commands (Monado's location list, the same for the whole family).
pub fn camera_id(location: &str) -> Option<u16> {
    Some(match location {
        "HT0" => 0,
        "HT1" => 1,
        "DO0" => 2,
        "DO1" => 3,
        "HT2" => 4,
        "HT3" => 5,
        _ => return None,
    })
}

/// The metadata at the start of each camera's part of the first row of a
/// frame (see the module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameMetadata {
    /// Gain the frame was taken with (byte 3; bytes 4 and 5 repeat it).
    pub gain: u8,
    /// Exposure in sensor lines (bytes 6 and 7).
    pub exposure: u16,
    /// Image width (bytes 15 and 16).
    pub width: u16,
    /// Image height (bytes 17 and 18).
    pub height: u16,
    /// Frame length in lines (bytes 19 and 20).
    pub frame_lines: u16,
    /// Line length in pixel clocks (bytes 21 and 22).
    pub line_length: u16,
    /// Frame counter, shared by all cameras of a frame.
    pub sequence: u8,
    /// The sensor's pixel clock, hertz (from the model, [`MetadataLayout`]).
    pub pixel_clock_hz: u64,
    /// Image bytes in a frame's first USB payload (from the model).
    pub first_payload_image_bytes: usize,
}

impl FrameMetadata {
    /// Decodes one camera's part of the metadata row, laid out as `layout` says.
    pub fn decode(row: &[u8], layout: &MetadataLayout) -> Result<Self, DecodeError> {
        if row.len() < layout.size {
            return Err(DecodeError(format!(
                "metadata row has {} bytes, expected at least {}",
                row.len(),
                layout.size
            )));
        }
        let be = |at: usize| u16::from_be_bytes([row[at], row[at + 1]]);
        Ok(Self {
            gain: row[layout.gain],
            exposure: be(layout.exposure),
            width: be(layout.width),
            height: be(layout.height),
            frame_lines: be(layout.frame_lines),
            line_length: be(layout.line_length),
            sequence: row[layout.sequence],
            pixel_clock_hz: layout.pixel_clock_hz,
            first_payload_image_bytes: layout.first_payload_image_bytes,
        })
    }

    /// Duration of one sensor line in nanoseconds.
    pub fn line_time_ns(&self) -> f64 {
        self.line_length as f64 * 1e9 / self.pixel_clock_hz as f64
    }

    /// Exposure time in microseconds.
    pub fn exposure_us(&self) -> f32 {
        (self.exposure as f64 * self.line_time_ns() / 1e3) as f32
    }

    /// Frame period in nanoseconds.
    pub fn frame_period_ns(&self) -> f64 {
        self.frame_lines as f64 * self.line_time_ns()
    }

    /// Estimated time from the middle of the exposure to the arrival of the
    /// first USB payload of a combined frame `frame_width` pixels wide, in
    /// nanoseconds (see the module documentation).
    pub fn exposure_midpoint_before_arrival_ns(&self, frame_width: u32) -> u64 {
        let first_payload_rows = self.first_payload_image_bytes as f64 / frame_width.max(1) as f64;
        let exposure_ns = self.exposure as f64 * self.line_time_ns();
        (first_payload_rows * self.line_time_ns() + exposure_ns / 2.0).round() as u64
    }
}

/// Frame rates the cameras offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameRate {
    /// 30 frames per second, all room-tracking frames.
    Hz30,
    /// 90 frames per second: one room-tracking frame, then two
    /// controller-tracking frames.
    Hz90,
}

impl FrameRate {
    /// The rate with this many frames per second, if this code drives it.
    pub fn from_per_second(hz: u32) -> Option<Self> {
        match hz {
            30 => Some(FrameRate::Hz30),
            90 => Some(FrameRate::Hz90),
            _ => None,
        }
    }

    /// Frames per second.
    pub fn per_second(self) -> u32 {
        match self {
            FrameRate::Hz30 => 30,
            FrameRate::Hz90 => 90,
        }
    }
}

/// The controller-frame settings sent for an exposure and a gain asked for: the exposure
/// capped at [`MAX_EXPOSURE_US`], the gain raised to at least [`MIN_GAIN`]
/// ([`WmrCameras::set_controller_exposure_gain`] returns them).
pub fn controller_frame_settings(exposure_us: u16, gain: u8) -> FrameSettings {
    FrameSettings { exposure_us: exposure_us.min(MAX_EXPOSURE_US), gain: gain.max(MIN_GAIN) }
}

/// Exposure (microseconds) and gain of one kind of frame of one camera, as
/// commanded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameSettings {
    /// Exposure in microseconds.
    pub exposure_us: u16,
    /// Analogue gain.
    pub gain: u8,
}

impl FrameSettings {
    /// Whether a frame's metadata shows these settings (the exposure within
    /// one sensor line, since the device rounds it to whole lines).
    pub fn shown_by(&self, metadata: &FrameMetadata) -> bool {
        let line_us = metadata.line_time_ns() / 1000.0;
        metadata.gain == self.gain
            && (metadata.exposure_us() as f64 - self.exposure_us as f64).abs() <= line_us + 0.01
    }
}

/// Decides what a frame was exposed for, by its metadata alone: at the model's
/// controller-frame rate (`controller_rate`) a frame is a controller-tracking frame when
/// every camera's metadata shows that camera's controller-frame settings
/// (`controller[i]` for camera `i` in layout order). A room-tracking frame that
/// happens to have the same settings cannot be told apart this way;
/// [`FrameClassifier`] adds the frames' fixed order.
pub fn classify(
    frame_rate: FrameRate,
    controller_rate: Option<FrameRate>,
    metadata: &[FrameMetadata],
    controller: &[FrameSettings],
) -> CameraFrameKind {
    let matches = !metadata.is_empty()
        && metadata
            .iter()
            .enumerate()
            .all(|(i, m)| controller.get(i).is_some_and(|c| c.shown_by(m)));
    if matches && controller_rate == Some(frame_rate) {
        CameraFrameKind::ControllerTracking
    } else {
        CameraFrameKind::RoomTracking
    }
}

/// Classifies frames by their metadata and by their order.
///
/// At the model's controller-frame rate the device repeats its cycle (one room-tracking
/// frame and the rest controller-tracking frames; on the Odyssey at 90 frames per second
/// one room frame and two controller frames), and its frame counter counts every frame it
/// produces, so the kind follows from the counter modulo the cycle's length once that
/// phase is known (measured on the Odyssey: only the first one or two frames after the
/// start break the pattern). The phase is learnt from the metadata ([`classify`]) when
/// the last three cycles' frames agree on it; from then on the phase decides, so a
/// room-tracking frame whose automatic exposure happens to equal the controller-frame
/// settings is still classified correctly. A frame in a controller slot whose metadata
/// does not show the controller settings contradicts the phase; four contradictions among
/// the last controller-slot frames (as many as the learning window holds frames: nine at
/// the Odyssey's three-frame cycle) drop it and it is learnt again.
#[derive(Debug, Clone)]
pub struct FrameClassifier {
    /// The cycle's length at this frame rate; `None`: no controller frames.
    cycle: Option<u64>,
    /// Frames that must agree before the phase is trusted (three whole cycles; chosen,
    /// not derived from a measurement).
    window: usize,
    /// The last frames: (counter, whether the metadata showed controller settings).
    recent: std::collections::VecDeque<(u64, bool)>,
    /// Counter modulo the cycle's length of the room-tracking frames, once known.
    room_phase: Option<u64>,
    /// Which of the last controller-slot frames contradicted the phase (bits).
    contradictions: u32,
}

impl FrameClassifier {
    /// Contradicting frames among the last `window` controller-slot frames (a bit history
    /// as long as the learning window) that drop the phase (chosen; not derived from a
    /// measurement).
    const MAX_CONTRADICTIONS: u32 = 4;

    /// A classifier for frames at `frame_rate` of a model whose controller frames are
    /// `controller` (`None`: it has none).
    pub fn new(frame_rate: FrameRate, controller: Option<&ControllerFrameModel>) -> Self {
        let cycle = controller.filter(|c| c.frame_rate == frame_rate).map(|c| c.cycle_length.max(1) as u64);
        let window = cycle.map_or(1, |c| 3 * c as usize);
        Self {
            cycle,
            window,
            recent: std::collections::VecDeque::with_capacity(window + 1),
            room_phase: None,
            contradictions: 0,
        }
    }

    /// The counter modulo the cycle's length of the room-tracking frames, once learnt.
    pub fn room_phase(&self) -> Option<u64> {
        self.room_phase
    }

    /// Classifies the frame with counter `sequence` whose cameras' metadata
    /// is `metadata`; `controller` holds the settings the controller frames
    /// may show (per camera in layout order: the current settings and, just
    /// after a change, the previous ones).
    pub fn classify(
        &mut self,
        sequence: u64,
        metadata: &[FrameMetadata],
        controller: &[&[FrameSettings]],
    ) -> CameraFrameKind {
        let Some(cycle) = self.cycle else {
            return CameraFrameKind::RoomTracking;
        };
        let shows_controller = !metadata.is_empty()
            && metadata.iter().enumerate().all(|(i, m)| {
                controller
                    .get(i)
                    .is_some_and(|options| options.iter().any(|c| c.shown_by(m)))
            });
        self.recent.push_back((sequence, shows_controller));
        while self.recent.len() > self.window {
            self.recent.pop_front();
        }
        match self.room_phase {
            Some(phase) => {
                if sequence % cycle != phase {
                    // Bit history of the last `window` controller-slot frames: 1
                    // where the metadata did not show controller settings.
                    let mask = (1u32 << self.window) - 1;
                    self.contradictions = ((self.contradictions << 1) | u32::from(!shows_controller)) & mask;
                    if self.contradictions.count_ones() >= Self::MAX_CONTRADICTIONS {
                        self.room_phase = None;
                        self.contradictions = 0;
                    }
                }
                if let Some(phase) = self.room_phase {
                    return if sequence % cycle == phase {
                        CameraFrameKind::RoomTracking
                    } else {
                        CameraFrameKind::ControllerTracking
                    };
                }
            }
            None => self.learn_phase(cycle),
        }
        if shows_controller {
            CameraFrameKind::ControllerTracking
        } else {
            CameraFrameKind::RoomTracking
        }
    }

    /// Takes the phase when the window is full and every room-like frame in
    /// it sits in one residue, every controller-like frame in the others,
    /// with both kinds present.
    fn learn_phase(&mut self, cycle: u64) {
        if self.recent.len() < self.window {
            return;
        }
        let n = cycle as usize;
        let mut room = vec![0u32; n];
        let mut controller = vec![0u32; n];
        for &(sequence, shows_controller) in &self.recent {
            let slot = (sequence % cycle) as usize;
            if shows_controller {
                controller[slot] += 1;
            } else {
                room[slot] += 1;
            }
        }
        let room_slots: Vec<usize> = (0..n).filter(|&s| room[s] > 0).collect();
        if let [slot] = room_slots[..]
            && controller[slot] == 0
            && (0..n).filter(|&s| s != slot).all(|s| controller[s] > 0)
        {
            self.room_phase = Some(slot as u64);
            self.contradictions = 0;
        }
    }
}

/// Where one camera's image lies in the combined frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraRegion {
    /// Index of the camera in [`HeadsetCalibration::cameras`].
    pub camera: usize,
    /// Location name (for example `HT0`).
    pub location: String,
    /// Camera id used in commands.
    pub camera_id: u16,
    /// First column.
    pub x: u32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels (the image starts in row 1, below the metadata row).
    pub height: u32,
}

/// Layout of the combined frame: the head-tracking cameras side by side, in
/// calibration order, below one metadata row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameLayout {
    /// Width of the combined frame.
    pub width: u32,
    /// Height of the combined frame, metadata row included.
    pub height: u32,
    /// One entry per head-tracking camera, left to right.
    pub cameras: Vec<CameraRegion>,
    /// The metadata row's fields (from the model).
    pub metadata_layout: MetadataLayout,
}

impl FrameLayout {
    /// Derives the layout from the calibration, as Monado does (all
    /// head-tracking cameras must have the same height); `metadata_layout` is the
    /// model's.
    pub fn from_calibration(calibration: &HeadsetCalibration, metadata_layout: MetadataLayout) -> HmdResult<Self> {
        let mut cameras = Vec::new();
        let mut x = 0;
        for (index, camera) in calibration.cameras.iter().enumerate() {
            if camera.purpose != CameraPurpose::HeadTracking {
                continue;
            }
            let [width, height] = camera.sensor_size;
            if let Some(first) = cameras.first().map(|c: &CameraRegion| c.height)
                && first != height
            {
                return Err(HmdError::Calibration(format!(
                    "head-tracking cameras have different heights ({first} and {height})"
                )));
            }
            let camera_id = camera_id(&camera.location).ok_or_else(|| {
                HmdError::Calibration(format!("unknown camera location {}", camera.location))
            })?;
            cameras.push(CameraRegion {
                camera: index,
                location: camera.location.clone(),
                camera_id,
                x,
                width,
                height,
            });
            x += width;
        }
        let height = cameras.first().map(|c| c.height + 1).ok_or_else(|| {
            HmdError::Calibration("the calibration lists no head-tracking camera".to_string())
        })?;
        Ok(Self {
            width: x,
            height,
            cameras,
            metadata_layout,
        })
    }

    /// Size of a combined frame in bytes.
    pub fn frame_size(&self) -> usize {
        self.width as usize * self.height as usize
    }

    /// Reads every camera's metadata from a combined frame.
    pub fn metadata(&self, frame: &[u8]) -> Result<Vec<FrameMetadata>, DecodeError> {
        if frame.len() != self.frame_size() {
            return Err(DecodeError(format!(
                "frame has {} bytes, expected {}",
                frame.len(),
                self.frame_size()
            )));
        }
        self.cameras
            .iter()
            .map(|c| {
                let meta = FrameMetadata::decode(&frame[c.x as usize..(c.x + c.width) as usize], &self.metadata_layout)?;
                if (meta.width as u32, meta.height as u32) != (c.width, c.height) {
                    return Err(DecodeError(format!(
                        "{}: metadata says {}x{}, expected {}x{}",
                        c.location, meta.width, meta.height, c.width, c.height
                    )));
                }
                Ok(meta)
            })
            .collect()
    }

    /// Splits a combined frame into one frame per camera without copying
    /// pixels. The frames get the camera index, size, gain and exposure; the
    /// caller fills in the remaining fields.
    pub fn split(
        &self,
        data: &Arc<[u8]>,
        metadata: &[FrameMetadata],
    ) -> Result<Vec<CameraFrame>, DecodeError> {
        if data.len() != self.frame_size() || metadata.len() != self.cameras.len() {
            return Err(DecodeError("frame does not match the layout".to_string()));
        }
        Ok(self
            .cameras
            .iter()
            .zip(metadata)
            .map(|(region, meta)| {
                let offset = self.width as usize + region.x as usize;
                let mut frame = CameraFrame::new(
                    data.clone(),
                    offset,
                    self.width as usize,
                    region.width,
                    region.height,
                );
                frame.camera = region.camera;
                frame.gain = meta.gain as u32;
                frame.exposure_us = meta.exposure_us();
                frame
            })
            .collect())
    }
}

/// Turns the device's 8-bit frame counter into a 64-bit one and counts the
/// frames that went missing.
#[derive(Debug, Default, Clone)]
pub struct SequenceTracker {
    last: Option<(u8, u64)>,
}

impl SequenceTracker {
    /// Takes the next counter value. Returns the extended counter and the
    /// number of frames skipped since the previous one, or `None` if the
    /// counter did not advance (a repeated frame).
    pub fn advance(&mut self, sequence: u8) -> Option<(u64, u64)> {
        match self.last {
            None => {
                self.last = Some((sequence, sequence as u64));
                Some((sequence as u64, 0))
            }
            Some((last, extended)) => {
                let step = sequence.wrapping_sub(last) as u64;
                if step == 0 {
                    return None;
                }
                let extended = extended + step;
                self.last = Some((sequence, extended));
                Some((extended, step - 1))
            }
        }
    }
}

/// Counters of a capture run. Nothing is dropped without being counted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CaptureStats {
    /// Frames received from the driver (each holds an image of every camera).
    pub received: u64,
    /// Frames handed to the receiver.
    pub delivered: u64,
    /// Frames the device produced that never arrived (gaps in its frame
    /// counter). This includes frames the kernel's `uvcvideo` driver threw
    /// away as damaged before they reached this process (its default).
    pub lost: u64,
    /// Frames thrown away because the receiver's queue was full.
    pub dropped_queue_full: u64,
    /// Frames thrown away as damaged: flagged by the driver, wrong size,
    /// unreadable metadata, cameras disagreeing on the frame counter, or a
    /// repeated counter value.
    pub corrupt: u64,
}

#[derive(Debug, Default)]
struct Counters {
    received: AtomicU64,
    delivered: AtomicU64,
    lost: AtomicU64,
    dropped_queue_full: AtomicU64,
    corrupt: AtomicU64,
}

impl Counters {
    fn snapshot(&self) -> CaptureStats {
        CaptureStats {
            received: self.received.load(Ordering::Relaxed),
            delivered: self.delivered.load(Ordering::Relaxed),
            lost: self.lost.load(Ordering::Relaxed),
            dropped_queue_full: self.dropped_queue_full.load(Ordering::Relaxed),
            corrupt: self.corrupt.load(Ordering::Relaxed),
        }
    }
}

/// How to run the cameras.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureSettings {
    /// Frame rate.
    pub frame_rate: FrameRate,
    /// Frames (each holding all cameras) the receiver's queue can hold
    /// before new frames are dropped.
    pub queue_depth: usize,
    /// Driver buffers to request.
    pub driver_buffers: u32,
}

impl Default for CaptureSettings {
    fn default() -> Self {
        Self {
            frame_rate: FrameRate::Hz90,
            queue_depth: 16,
            driver_buffers: 8,
        }
    }
}

/// The camera command channel: the claimed vendor interface and its OUT
/// endpoint.
struct Control {
    endpoint: nusb::Endpoint<Bulk, Out>,
    interface: nusb::Interface,
}

impl Control {
    fn open(model: &CameraModel) -> HmdResult<Self> {
        let device = nusb::list_devices()
            .wait()
            .map_err(usb_error)?
            .find(|d| d.vendor_id() == model.vendor_id && d.product_id() == model.product_id)
            .ok_or_else(|| {
                HmdError::NotFound(format!(
                    "no USB device {:04x}:{:04x} (the sensor device that carries the camera commands)",
                    model.vendor_id, model.product_id
                ))
            })?
            .open()
            .wait()
            .map_err(usb_error)?;
        let interface = device
            .claim_interface(model.command_interface)
            .wait()
            .map_err(usb_error)?;
        let endpoint = interface
            .endpoint::<Bulk, Out>(model.command_endpoint)
            .map_err(usb_error)?;
        Ok(Self {
            endpoint,
            interface,
        })
    }

    fn send(&mut self, command: &[u8]) -> HmdResult<()> {
        let mut buffer = Buffer::new(command.len());
        buffer.extend_from_slice(command);
        let completion = self.endpoint.transfer_blocking(buffer, COMMAND_TIMEOUT);
        completion
            .status
            .map_err(|e| HmdError::Protocol(format!("camera command: {e}")))?;
        if completion.actual_len != command.len() {
            return Err(HmdError::Protocol(format!(
                "camera command: sent {} of {} bytes",
                completion.actual_len,
                command.len()
            )));
        }
        Ok(())
    }

    fn release(self) -> HmdResult<()> {
        let Control {
            endpoint,
            interface,
        } = self;
        drop(endpoint);
        interface.release().wait().map_err(usb_error)
    }
}

/// Converts a USB error (it carries an OS error code when there is one).
fn usb_error(error: nusb::Error) -> HmdError {
    HmdError::Io(error.into())
}

/// The controller-frame settings of one camera as the capture thread sees
/// them: the ones commanded last and, until a frame shows them, the ones
/// before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ControllerSlot {
    current: FrameSettings,
    previous: Option<FrameSettings>,
}

/// Controller-frame settings shared with the capture thread, in layout order.
type SharedControllerSettings = Arc<std::sync::Mutex<Vec<ControllerSlot>>>;

/// The tracking cameras of a Windows Mixed Reality headset.
///
/// Holds the camera command interface (claimed while this exists) and knows
/// the video node; [`start`](Self::start) runs a capture.
pub struct WmrCameras {
    model: CameraModel,
    control: Option<Control>,
    video_node: VideoNodeInfo,
    layout: FrameLayout,
    controller: SharedControllerSettings,
}

impl std::fmt::Debug for WmrCameras {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WmrCameras")
            .field("video_node", &self.video_node)
            .field("layout", &self.layout)
            .finish_non_exhaustive()
    }
}

impl WmrCameras {
    /// Finds the headset's camera video node and claims the camera command
    /// interface, as the model's camera facts say. The calibration gives the cameras'
    /// layout.
    ///
    /// The controller-tracking frames are set to the model's power-up settings
    /// ([`CameraModel::controller_power_up`]), since the device keeps whatever an earlier
    /// session set.
    pub fn open(calibration: &HeadsetCalibration, model: CameraModel) -> HmdResult<Self> {
        let layout = FrameLayout::from_calibration(calibration, model.metadata)?;
        let video_node = find_video_node(&model)?;
        let control = Control::open(&model)?;
        let power_up = model.controller_power_up();
        let slots = vec![
            ControllerSlot {
                // (Without controller frames the slots are never consulted.)
                current: power_up.unwrap_or(FrameSettings { exposure_us: 0, gain: MIN_GAIN }),
                previous: None,
            };
            layout.cameras.len()
        ];
        let mut cameras = Self {
            model,
            control: Some(control),
            video_node,
            layout,
            controller: Arc::new(std::sync::Mutex::new(slots)),
        };
        if let Some(p) = power_up {
            for camera in cameras.layout.cameras.iter().map(|c| c.camera).collect::<Vec<_>>() {
                cameras.set_controller_exposure_gain(camera, p.exposure_us, p.gain)?;
            }
        }
        Ok(cameras)
    }

    /// The model's camera facts.
    pub fn model(&self) -> &CameraModel {
        &self.model
    }

    /// Sets exposure (microseconds, 0 allowed: no exposure, the power-up
    /// setting) and gain of the controller-tracking frames of one camera,
    /// given by its index in the calibration. The exposure is capped at
    /// [`MAX_EXPOSURE_US`] and the gain raised to at least [`MIN_GAIN`] (16,
    /// Monado's lower limit; a smaller gain asked for is sent as 16)
    /// ([`controller_frame_settings`]). Returns the settings actually SENT, so a
    /// caller sees a clamp by comparing them with what it asked for (the clamp used
    /// to be silent). Takes effect a few frames later; can be called while
    /// capturing (the frames keep being classified correctly: see
    /// [`FrameClassifier`]). Only cameras with a controller-frame id in the model
    /// ([`ControllerFrameModel::camera_id`]) can be set.
    pub fn set_controller_exposure_gain(
        &mut self,
        camera: usize,
        exposure_us: u16,
        gain: u8,
    ) -> HmdResult<FrameSettings> {
        let (position, region) = self
            .layout
            .cameras
            .iter()
            .enumerate()
            .find(|(_, r)| r.camera == camera)
            .ok_or_else(|| HmdError::NotFound(format!("no head-tracking camera {camera}")))?;
        let id = self.model.controller_frames.as_ref().and_then(|f| f.camera_id(&region.location)).ok_or_else(|| {
            HmdError::NotFound(format!(
                "no known controller-frame id for camera {}",
                region.location
            ))
        })?;
        let settings = controller_frame_settings(exposure_us, gain);
        let command = exposure_gain_command(id, settings.exposure_us, settings.gain);
        self.control
            .as_mut()
            .ok_or_else(|| HmdError::InvalidState("the cameras are closed".to_string()))?
            .send(&command)?;
        let mut slots = self.controller.lock().unwrap_or_else(|e| e.into_inner());
        let slot = &mut slots[position];
        if slot.current != settings {
            slot.previous = Some(slot.current);
            slot.current = settings;
        }
        Ok(settings)
    }

    /// The controller-frame settings last set for one camera (calibration
    /// index).
    pub fn controller_exposure_gain(&self, camera: usize) -> Option<FrameSettings> {
        let position = self.layout.cameras.iter().position(|r| r.camera == camera)?;
        let slots = self.controller.lock().unwrap_or_else(|e| e.into_inner());
        slots.get(position).map(|s| s.current)
    }

    /// The video device node the frames come from.
    pub fn video_node(&self) -> &VideoNodeInfo {
        &self.video_node
    }

    /// Where each camera's image lies in a combined frame.
    pub fn layout(&self) -> &FrameLayout {
        &self.layout
    }

    /// Sets exposure (microseconds) and gain of one camera's room-tracking
    /// frames, given by its index in the calibration. Values are clamped to
    /// Monado's limits ([`MIN_EXPOSURE_US`] to [`MAX_EXPOSURE_US`], gain at
    /// least [`MIN_GAIN`]).
    /// Takes effect a few frames later; can be called while capturing.
    pub fn set_exposure_gain(&mut self, camera: usize, exposure_us: u16, gain: u8) -> HmdResult<()> {
        let region = self
            .layout
            .cameras
            .iter()
            .find(|r| r.camera == camera)
            .ok_or_else(|| HmdError::NotFound(format!("no head-tracking camera {camera}")))?;
        let command = exposure_gain_command(
            region.camera_id,
            exposure_us.clamp(MIN_EXPOSURE_US, MAX_EXPOSURE_US),
            gain.max(MIN_GAIN),
        );
        self.control
            .as_mut()
            .ok_or_else(|| HmdError::InvalidState("the cameras are closed".to_string()))?
            .send(&command)
    }

    /// Sends a camera command exactly as given (for experiments with the
    /// command channel; use the typed methods otherwise).
    pub fn send_raw_command(&mut self, command: &[u8]) -> HmdResult<()> {
        self.control
            .as_mut()
            .ok_or_else(|| HmdError::InvalidState("the cameras are closed".to_string()))?
            .send(command)
    }

    /// Starts capturing. Frames (one [`CameraFrame`] per camera, in layout
    /// order) arrive through [`CameraStream::frames`].
    pub fn start(&mut self, settings: CaptureSettings) -> HmdResult<CameraStream> {
        if !self.model.frame_rates.contains(&settings.frame_rate) {
            return Err(HmdError::InvalidState(format!(
                "the headset's cameras offer {} frames per second, not {}",
                self.model.frame_rates.iter().map(|r| r.per_second().to_string()).collect::<Vec<_>>().join(" and "),
                settings.frame_rate.per_second()
            )));
        }
        let device = VideoDevice::open(&self.video_node)?;
        let format = device.set_video_format(self.layout.width, self.layout.height, PIX_FMT_GREY)?;
        if format.width != self.layout.width
            || format.height != self.layout.height
            || format.fourcc != PIX_FMT_GREY
            || format.bytes_per_line != self.layout.width
        {
            return Err(HmdError::Protocol(format!(
                "the camera node offers {}x{} ({} bytes per line), expected {}x{} grey",
                format.width,
                format.height,
                format.bytes_per_line,
                self.layout.width,
                self.layout.height
            )));
        }
        let fps = settings.frame_rate.per_second();
        let interval = device.set_frame_interval(1, fps)?;
        if interval.0 == 0 || interval.1 / interval.0 != fps {
            return Err(HmdError::Protocol(format!(
                "asked for 1/{fps} s per frame, the driver chose {}/{}",
                interval.0, interval.1
            )));
        }
        let stream = device.start(settings.driver_buffers)?;
        let (sender, frames) = mpsc::sync_channel(settings.queue_depth.max(1));
        let stop = Arc::new(AtomicBool::new(false));
        let counters = Arc::new(Counters::default());
        let mut capture = Capture {
            stream,
            stop: stop.clone(),
            frames: FrameHandler {
                layout: self.layout.clone(),
                classifier: FrameClassifier::new(settings.frame_rate, self.model.controller_frames.as_ref()),
                controller: self.controller.clone(),
                sender,
                counters: counters.clone(),
                sequence: SequenceTracker::default(),
            },
        };
        let thread = thread::Builder::new()
            .name("wmr-cameras".to_string())
            .spawn(move || capture.run())
            .map_err(HmdError::Io)?;
        Ok(CameraStream {
            frames,
            stop,
            counters,
            thread: Some(thread),
        })
    }

    /// Releases the camera command interface.
    pub fn close(mut self) -> HmdResult<()> {
        match self.control.take() {
            Some(control) => control.release(),
            None => Ok(()),
        }
    }
}

impl Drop for WmrCameras {
    fn drop(&mut self) {
        if let Some(control) = self.control.take() {
            let _ = control.release();
        }
    }
}

/// Finds the V4L2 video capture node of the sensor device.
fn find_video_node(model: &CameraModel) -> HmdResult<VideoNodeInfo> {
    let mut candidates = codebrix_hmd_v4l2::enumerate()?
        .into_iter()
        .filter(|n| n.usb.as_ref().is_some_and(|u| u.vendor_id == model.vendor_id && u.product_id == model.product_id))
        .peekable();
    if candidates.peek().is_none() {
        return Err(HmdError::NotFound(format!(
            "the sensor device {:04x}:{:04x} has no video node (is the uvcvideo driver bound?)",
            model.vendor_id, model.product_id
        )));
    }
    let mut problems = Vec::new();
    for node in candidates {
        match VideoDevice::open(&node).and_then(|d| d.capabilities()) {
            Ok(caps) if caps.video_capture() && caps.streaming() => return Ok(node),
            Ok(_) => {}
            Err(e) => problems.push(format!("{}: {e}", node.node.display())),
        }
    }
    Err(HmdError::NotFound(format!(
        "no usable video capture node of the sensor device ({})",
        problems.join("; ")
    )))
}

/// A running capture.
///
/// Dropping it stops the capture; [`stop`](Self::stop) does the same and
/// reports how it ended.
#[derive(Debug)]
pub struct CameraStream {
    frames: Receiver<Vec<CameraFrame>>,
    stop: Arc<AtomicBool>,
    counters: Arc<Counters>,
    thread: Option<JoinHandle<HmdResult<()>>>,
}

impl CameraStream {
    /// The frames: one vector per captured moment, one [`CameraFrame`] per
    /// camera. The channel closes when the capture ends (also on errors;
    /// call [`stop`](Self::stop) to learn why).
    pub fn frames(&self) -> &Receiver<Vec<CameraFrame>> {
        &self.frames
    }

    /// The counters so far.
    pub fn stats(&self) -> CaptureStats {
        self.counters.snapshot()
    }

    /// Stops the capture, waits for the capture thread and returns the final
    /// counters, or the error that ended the capture.
    pub fn stop(mut self) -> HmdResult<CaptureStats> {
        self.stop.store(true, Ordering::Relaxed);
        let result = match self.thread.take() {
            Some(thread) => thread
                .join()
                .unwrap_or_else(|_| Err(HmdError::InvalidState("capture thread panicked".into()))),
            None => Ok(()),
        };
        result.map(|()| self.counters.snapshot())
    }
}

impl Drop for CameraStream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// State of the capture thread.
struct Capture {
    stream: codebrix_hmd_v4l2::Stream,
    stop: Arc<AtomicBool>,
    frames: FrameHandler,
}

/// Turns driver buffers into camera frames and hands them over.
struct FrameHandler {
    layout: FrameLayout,
    classifier: FrameClassifier,
    controller: SharedControllerSettings,
    sender: SyncSender<Vec<CameraFrame>>,
    counters: Arc<Counters>,
    sequence: SequenceTracker,
}

/// What became of one dequeued buffer.
enum Outcome {
    Delivered,
    ReceiverGone,
    Dropped,
    WrongClock,
}

impl Capture {
    fn run(&mut self) -> HmdResult<()> {
        let result = self.capture_loop();
        // Stop streaming on every path; the stream's Drop frees the buffers.
        let stopped = self.stream.stop().map_err(HmdError::Io);
        result.and(stopped)
    }

    fn capture_loop(&mut self) -> HmdResult<()> {
        let mut last_frame = Instant::now();
        while !self.stop.load(Ordering::Relaxed) {
            let frames = &mut self.frames;
            let result = self
                .stream
                .dequeue(Duration::from_millis(100), |buffer| frames.handle(buffer));
            match result? {
                Some(Outcome::ReceiverGone) => return Ok(()),
                Some(Outcome::WrongClock) => {
                    return Err(HmdError::Protocol(
                        "the video driver's timestamps are not CLOCK_MONOTONIC".to_string(),
                    ));
                }
                Some(_) => last_frame = Instant::now(),
                None if last_frame.elapsed() > NO_FRAMES_TIMEOUT => {
                    return Err(HmdError::Timeout(format!(
                        "no camera frames for {} s",
                        NO_FRAMES_TIMEOUT.as_secs()
                    )));
                }
                None => {}
            }
        }
        Ok(())
    }
}

impl FrameHandler {
    /// Classifies a frame; forgets a camera's previous controller settings
    /// once a frame shows its current ones.
    fn classify(&mut self, sequence: u64, metadata: &[FrameMetadata]) -> CameraFrameKind {
        let mut slots = self.controller.lock().unwrap_or_else(|e| e.into_inner());
        for (slot, meta) in slots.iter_mut().zip(metadata) {
            if slot.previous.is_some() && slot.current.shown_by(meta) {
                slot.previous = None;
            }
        }
        let options: Vec<Vec<FrameSettings>> = slots
            .iter()
            .map(|s| std::iter::once(s.current).chain(s.previous).collect())
            .collect();
        drop(slots);
        let options: Vec<&[FrameSettings]> = options.iter().map(Vec::as_slice).collect();
        self.classifier.classify(sequence, metadata, &options)
    }

    fn handle(&mut self, buffer: &DequeuedBuffer<'_>) -> Outcome {
        self.counters.received.fetch_add(1, Ordering::Relaxed);
        if !buffer.timestamp_is_monotonic() {
            return Outcome::WrongClock;
        }
        let corrupt = |counters: &Counters| {
            counters.corrupt.fetch_add(1, Ordering::Relaxed);
            Outcome::Dropped
        };
        if buffer.is_error() {
            return corrupt(&self.counters);
        }
        let Ok(metadata) = self.layout.metadata(buffer.data) else {
            return corrupt(&self.counters);
        };
        let sequence = metadata[0].sequence;
        if metadata.iter().any(|m| m.sequence != sequence) {
            return corrupt(&self.counters);
        }
        let Some((sequence, lost)) = self.sequence.advance(sequence) else {
            return corrupt(&self.counters);
        };
        self.counters.lost.fetch_add(lost, Ordering::Relaxed);
        // The one copy: out of the driver's buffer, which must go back to it.
        let data: Arc<[u8]> = Arc::from(buffer.data);
        let Ok(mut frames) = self.layout.split(&data, &metadata) else {
            return corrupt(&self.counters);
        };
        let kind = self.classify(sequence, &metadata);
        for (frame, meta) in frames.iter_mut().zip(&metadata) {
            frame.kind = kind;
            frame.sequence = sequence;
            frame.host_arrival_ns = buffer.timestamp_ns;
            frame.host_exposure_midpoint_ns = buffer.timestamp_ns.saturating_sub(
                meta.exposure_midpoint_before_arrival_ns(self.layout.width),
            );
        }
        match self.sender.try_send(frames) {
            Ok(()) => {
                self.counters.delivered.fetch_add(1, Ordering::Relaxed);
                Outcome::Delivered
            }
            Err(TrySendError::Full(_)) => {
                self.counters
                    .dropped_queue_full
                    .fetch_add(1, Ordering::Relaxed);
                Outcome::Dropped
            }
            Err(TrySendError::Disconnected(_)) => Outcome::ReceiverGone,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codebrix_hmd_core::{
        CameraCalibration, CameraIntrinsics, HeadsetIdentity, Pose, glam::Vec2,
    };

    /// The camera facts of the Samsung HMD Odyssey, from its profile.
    fn odyssey() -> CameraModel {
        CameraModel::from_profile(&codebrix_hmd_profile::testing::odyssey()).unwrap()
    }

    fn decode(row: &[u8]) -> Result<FrameMetadata, DecodeError> {
        FrameMetadata::decode(row, &odyssey().metadata)
    }

    #[test]
    fn controller_frame_settings_show_the_clamp() {
        assert_eq!(controller_frame_settings(400, 24), FrameSettings { exposure_us: 400, gain: 24 });
        // A gain below 16 is sent as 16 and the caller is told so.
        assert_eq!(controller_frame_settings(400, 3), FrameSettings { exposure_us: 400, gain: MIN_GAIN });
        assert_eq!(controller_frame_settings(u16::MAX, 16).exposure_us, MAX_EXPOSURE_US);
        assert_eq!(controller_frame_settings(0, 16), FrameSettings { exposure_us: 0, gain: 16 });
    }

    #[test]
    fn exposure_gain_command_matches_the_protocol() {
        let command = exposure_gain_command(1, 6000, 127);
        assert_eq!(
            command,
            [
                b'D', b'l', b'o', b'+', 18, 0, 0, 0, 0x80, 0, 1, 0, 0x70, 0x17, 127, 0, 1, 0
            ]
        );
        assert_eq!(camera_id("HT0"), Some(0));
        assert_eq!(camera_id("HT1"), Some(1));
        assert_eq!(camera_id("HT3"), Some(5));
        assert_eq!(camera_id("XX"), None);
    }

    /// A metadata row laid out as the Odyssey sends it at 90 frames per
    /// second (the offsets of its profile), for an image of `width` x 2 pixels.
    fn metadata_row(width: u16, gain: u8, exposure: u16, sequence: u8) -> Vec<u8> {
        let mut row = vec![0u8; 640];
        row[2] = 1;
        row[3..6].fill(gain);
        row[6..8].copy_from_slice(&exposure.to_be_bytes());
        row[12..15].copy_from_slice(&[4, 0, 4]);
        row[15..17].copy_from_slice(&width.to_be_bytes());
        row[17..19].copy_from_slice(&2u16.to_be_bytes());
        row[19..21].copy_from_slice(&555u16.to_be_bytes());
        row[21..23].copy_from_slice(&960u16.to_be_bytes());
        row[89] = sequence;
        row
    }

    #[test]
    fn metadata_is_decoded() {
        let meta = decode(&metadata_row(640, 127, 300, 25)).unwrap();
        assert_eq!(
            meta,
            FrameMetadata {
                gain: 127,
                exposure: 300,
                width: 640,
                height: 2,
                frame_lines: 555,
                line_length: 960,
                sequence: 25,
                pixel_clock_hz: 48_000_000,
                first_payload_image_bytes: 0x6000 - 34,
            }
        );
        // 960 clocks at 48 MHz: 20 us per line, 11.1 ms per frame.
        assert!((meta.line_time_ns() - 20_000.0).abs() < 1e-9);
        assert!((meta.exposure_us() - 6000.0).abs() < 1e-3);
        assert!((meta.frame_period_ns() - 11_100_000.0).abs() < 1e-3);
        // 24542 bytes of a 1280-pixel frame are 19.17 rows (383 us), plus
        // half of the 6 ms exposure.
        assert_eq!(meta.exposure_midpoint_before_arrival_ns(1280), 3_383_469);
        assert!(decode(&[0u8; 89]).is_err());
    }

    #[test]
    fn frames_are_classified() {
        let room = decode(&metadata_row(640, 127, 300, 1)).unwrap();
        let controller = decode(&metadata_row(640, 16, 0, 2)).unwrap();
        let model = odyssey();
        let power_up = model.controller_power_up().unwrap();
        assert_eq!(power_up, FrameSettings { exposure_us: 0, gain: 16 });
        let rate = model.controller_frame_rate();
        assert_eq!(rate, Some(FrameRate::Hz90));
        let default = [power_up; 2];
        assert_eq!(classify(FrameRate::Hz90, rate, &[room, room], &default), CameraFrameKind::RoomTracking);
        assert_eq!(
            classify(FrameRate::Hz90, rate, &[controller, controller], &default),
            CameraFrameKind::ControllerTracking
        );
        // At 30 frames per second there are no controller frames.
        assert_eq!(
            classify(FrameRate::Hz30, rate, &[controller, controller], &default),
            CameraFrameKind::RoomTracking
        );
        // Other controller settings: 300 us shows as 15 lines of 20 us.
        let short = FrameSettings { exposure_us: 300, gain: 64 };
        let shown = decode(&metadata_row(640, 64, 15, 3)).unwrap();
        assert!(short.shown_by(&shown));
        assert!(!power_up.shown_by(&shown));
        assert_eq!(classify(FrameRate::Hz90, rate, &[shown, shown], &[short; 2]), CameraFrameKind::ControllerTracking);
        let frames = model.controller_frames.as_ref().unwrap();
        assert!(frames.camera_id("HT0") == Some(2) && frames.camera_id("HT1") == Some(3));
        assert_eq!(frames.camera_id("HT2"), None);
    }

    #[test]
    fn frame_order_decides_once_learnt() {
        let meta = |gain: u8, lines: u16| decode(&metadata_row(640, gain, lines, 0)).unwrap();
        let controller = FrameSettings { exposure_us: 300, gain: 64 };
        let options: [&[FrameSettings]; 2] = [&[controller], &[controller]];
        let model = odyssey();
        let mut classifier = FrameClassifier::new(FrameRate::Hz90, model.controller_frames.as_ref());
        // Room frames in slot 1, controller frames (15 lines, gain 64) in
        // slots 2 and 0; the first frame breaks the pattern, as on the device.
        let mut kinds = Vec::new();
        for sequence in 1..40u64 {
            let m = if sequence % 3 == 1 || sequence == 2 { meta(127, 300) } else { meta(64, 15) };
            kinds.push(classifier.classify(sequence, &[m, m], &options));
        }
        assert_eq!(classifier.room_phase(), Some(1));
        assert_eq!(kinds[0], CameraFrameKind::RoomTracking);
        assert_eq!(kinds[2], CameraFrameKind::ControllerTracking);
        // The room frames' automatic exposure reaches the controller settings:
        // the order still tells them apart.
        let m = meta(64, 15);
        assert_eq!(classifier.classify(40, &[m, m], &options), CameraFrameKind::RoomTracking);
        assert_eq!(classifier.classify(41, &[m, m], &options), CameraFrameKind::ControllerTracking);
        // At 30 frames per second everything is a room frame.
        let mut slow = FrameClassifier::new(FrameRate::Hz30, model.controller_frames.as_ref());
        assert_eq!(slow.classify(5, &[m, m], &options), CameraFrameKind::RoomTracking);
        // A shifted pattern contradicts the phase until it is learnt again.
        for sequence in 42..80u64 {
            let m = if sequence % 3 == 2 { meta(127, 300) } else { meta(64, 15) };
            classifier.classify(sequence, &[m, m], &options);
        }
        assert_eq!(classifier.room_phase(), Some(2));
    }

    fn camera(location: &str, purpose: CameraPurpose, size: [u32; 2]) -> CameraCalibration {
        CameraCalibration {
            location: location.to_string(),
            purpose,
            sensor_size: size,
            pose: Pose::IDENTITY,
            intrinsics: CameraIntrinsics::Rational6KT {
                principal_point: Vec2::splat(0.5),
                focal_length: Vec2::splat(0.5),
                k: [0.0; 6],
                distortion_center: Vec2::ZERO,
                p2: 0.0,
                p1: 0.0,
                metric_radius: 2.0,
            },
        }
    }

    fn calibration(cameras: Vec<CameraCalibration>) -> HeadsetCalibration {
        HeadsetCalibration {
            identity: HeadsetIdentity::default(),
            displays: Vec::new(),
            inertial_sensors: Vec::new(),
            cameras,
        }
    }

    /// Calibration with two small head-tracking cameras and a display
    /// observer between them (which is not part of the stream).
    fn small_layout() -> FrameLayout {
        FrameLayout::from_calibration(&calibration(vec![
            camera("HT0", CameraPurpose::HeadTracking, [4, 2]),
            camera("DO0", CameraPurpose::DisplayObserver, [2448, 2048]),
            camera("HT1", CameraPurpose::HeadTracking, [4, 2]),
        ]), odyssey().metadata)
        .unwrap()
    }

    #[test]
    fn layout_follows_the_calibration() {
        let layout = small_layout();
        assert_eq!((layout.width, layout.height), (8, 3));
        assert_eq!(layout.cameras.len(), 2);
        assert_eq!(layout.cameras[1].camera, 2);
        assert_eq!(layout.cameras[1].x, 4);
        assert_eq!(layout.cameras[1].camera_id, 1);
        assert_eq!(layout.frame_size(), 24);

        let real = FrameLayout::from_calibration(&calibration(vec![
            camera("HT0", CameraPurpose::HeadTracking, [640, 480]),
            camera("HT1", CameraPurpose::HeadTracking, [640, 480]),
        ]), odyssey().metadata)
        .unwrap();
        assert_eq!((real.width, real.height), (1280, 481));

        let mismatched = calibration(vec![
            camera("HT0", CameraPurpose::HeadTracking, [640, 480]),
            camera("HT1", CameraPurpose::HeadTracking, [640, 400]),
        ]);
        assert!(FrameLayout::from_calibration(&mismatched, odyssey().metadata).is_err());
        assert!(FrameLayout::from_calibration(&calibration(Vec::new()), odyssey().metadata).is_err());
    }

    #[test]
    fn combined_frame_is_split_without_copying() {
        let layout = FrameLayout {
            width: 180,
            height: 3,
            cameras: vec![
                CameraRegion {
                    camera: 0,
                    location: "HT0".to_string(),
                    camera_id: 0,
                    x: 0,
                    width: 90,
                    height: 2,
                },
                CameraRegion {
                    camera: 1,
                    location: "HT1".to_string(),
                    camera_id: 1,
                    x: 90,
                    width: 90,
                    height: 2,
                },
            ],
            metadata_layout: odyssey().metadata,
        };
        let mut data = metadata_row(90, 127, 300, 7)[..90].to_vec();
        data.extend_from_slice(&metadata_row(90, 127, 300, 7)[..90]);
        data.extend((0..90).map(|i| i as u8)); // camera 0, row 0
        data.extend((0..90).map(|i| 100 + i as u8)); // camera 1, row 0
        data.extend((0..90).map(|_| 1)); // camera 0, row 1
        data.extend((0..90).map(|_| 2)); // camera 1, row 1
        let data: Arc<[u8]> = data.into();
        let metadata = layout.metadata(&data).unwrap();
        assert_eq!(metadata[1].sequence, 7);
        let frames = layout.split(&data, &metadata).unwrap();
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].row(0)[89], 89);
        assert_eq!(frames[1].row(0)[0], 100);
        assert_eq!(frames[1].row(1), &[2u8; 90][..]);
        assert_eq!((frames[1].camera, frames[1].gain), (1, 127));
        assert!((frames[1].exposure_us - 6000.0).abs() < 1e-3);
        assert!(layout.metadata(&data[..100]).is_err());
        // Metadata describing another image size marks the frame as damaged.
        let mut wrong = data.to_vec();
        wrong[90 + 16] = 91;
        assert!(layout.metadata(&wrong).is_err());
    }

    #[test]
    fn sequence_counter_is_extended_and_gaps_are_counted() {
        let mut tracker = SequenceTracker::default();
        assert_eq!(tracker.advance(250), Some((250, 0)));
        assert_eq!(tracker.advance(251), Some((251, 0)));
        assert_eq!(tracker.advance(253), Some((253, 1)));
        assert_eq!(tracker.advance(253), None);
        // Wraps around from 255 to 0.
        assert_eq!(tracker.advance(2), Some((258, 4)));
    }
}

#[cfg(test)]
mod model_tests {
    use super::*;
    use codebrix_hmd_profile::{HeadsetProfile, testing};

    #[test]
    fn a_model_without_usable_cameras_is_refused() {
        // The bulk transport is named by the schema but not implemented here.
        let bulk = HeadsetProfile::parse(&testing::odyssey_edited(|v| v["cameras"]["frameTransport"] = serde_json::json!("usbBulk"))).unwrap();
        let e = CameraModel::from_profile(&bulk).unwrap_err().to_string();
        assert!(e.contains("usbBulk") && e.contains("does not implement"), "{e}");
        // A frame rate this code does not drive.
        let odd = HeadsetProfile::parse(&testing::odyssey_edited(|v| v["cameras"]["frameRates"] = serde_json::json!([30, 60, 90]))).unwrap();
        assert!(CameraModel::from_profile(&odd).unwrap_err().to_string().contains("60"));
        // No cameras at all.
        let none = HeadsetProfile::parse(&testing::odyssey_edited(|v| {
            v.as_object_mut().unwrap().remove("cameras");
            v["controllers"].as_object_mut().unwrap().remove("ledSync");
        }))
        .unwrap();
        assert!(CameraModel::from_profile(&none).is_err());
    }

    #[test]
    fn a_longer_cycle_is_learnt_too() {
        let mut frames = CameraModel::from_profile(&testing::odyssey()).unwrap().controller_frames.unwrap();
        frames.cycle_length = 4;
        let settings = FrameSettings { exposure_us: 300, gain: 64 };
        let layout = CameraModel::from_profile(&testing::odyssey()).unwrap().metadata;
        let meta = |gain: u8, lines: u16| {
            let mut row = vec![0u8; 90];
            row[layout.gain] = gain;
            row[layout.exposure..layout.exposure + 2].copy_from_slice(&lines.to_be_bytes());
            row[layout.line_length..layout.line_length + 2].copy_from_slice(&960u16.to_be_bytes());
            FrameMetadata::decode(&row, &layout).unwrap()
        };
        let options: [&[FrameSettings]; 1] = [&[settings]];
        let mut classifier = FrameClassifier::new(FrameRate::Hz90, Some(&frames));
        for sequence in 0..30u64 {
            let m = if sequence % 4 == 3 { meta(127, 300) } else { meta(64, 15) };
            classifier.classify(sequence, &[m], &options);
        }
        assert_eq!(classifier.room_phase(), Some(3));
    }
}
