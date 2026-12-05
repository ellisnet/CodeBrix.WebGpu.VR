//! The live headset as a [`SensorSource`]: motion sensor, cameras and
//! automatic exposure together, driven as its headset profile says.
//!
//! [`LiveHeadset`] opens the headset through `codebrix_hmd_wmr` (motion sensor driver
//! in `codebrix_hmd_wmr::device`, cameras in `codebrix_hmd_wmr::camera`), runs the room-frame
//! automatic exposure (`codebrix_hmd_wmr::camera::auto_exposure`) and puts every
//! frame's exposure midpoint on the motion sensor's clock using the
//! driver's [`codebrix_hmd_core::ClockEstimator`] (fed from every motion sensor
//! report). The resulting events are the ones a recording stores (see
//! [`crate::recording`]) and a [`crate::Replay`] delivers again. The
//! controllers are not part of this source.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use codebrix_hmd_core::{
    CameraFrameKind, Headset, HeadsetCalibration, HeadsetEvent, HmdError, HmdResult,
    ImageStatistics, LensSeparationScale,
};
use codebrix_hmd_wmr::WmrHeadset;
use codebrix_hmd_wmr::camera::auto_exposure::{
    AutoExposure, AutoExposureConfig, ExposureSettings, Measurement,
};
use codebrix_hmd_profile::HeadsetProfile;
use codebrix_hmd_wmr::camera::{
    CameraModel, CameraStream, CaptureSettings, CaptureStats, DEFAULT_EXPOSURE_US, DEFAULT_GAIN, FrameRate,
    FrameSettings, MetadataLayout, WmrCameras,
};
use codebrix_hmd_wmr::config::WmrConfig;
use serde_json::{Value, json};

use crate::event::{ExposureChange, FrameSet, ImuPacket, Loss, LossKind, Note, SensorEvent};
use crate::recording::{CameraEntry, SourceInfo};
use crate::source::{Poll, SensorSource};

/// Most headset events (other than motion samples) a [`LiveHeadset`] keeps
/// for [`LiveHeadset::take_headset_events`] between calls.
pub const HEADSET_EVENTS_KEPT: usize = 256;

/// How exposure is controlled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ExposureControl {
    /// Automatically (see [`codebrix_hmd_wmr::camera::auto_exposure`]).
    Auto(AutoExposureConfig),
    /// Fixed settings.
    Fixed(ExposureSettings),
}

/// Settings of a [`LiveHeadset`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveConfig {
    /// Camera frame rate.
    pub frame_rate: FrameRate,
    /// Deliver the controller-tracking frames (90 frames per second only);
    /// otherwise they are left out (and counted).
    pub controller_frames: bool,
    /// Exposure control.
    pub exposure: ExposureControl,
    /// Settings the cameras start with.
    pub initial: ExposureSettings,
    /// Frames the capture queue holds.
    pub queue_depth: usize,
    /// Added to every frame's estimated exposure midpoint when it is put on
    /// the motion sensor's clock, in nanoseconds (a correction found with
    /// [`crate::time_offset`]); `None`, the default: the profile's
    /// `tracking.cameraTimeOffsetMs`.
    pub camera_time_offset_ns: Option<i64>,
    /// Fixed exposure and gain of the controller-tracking frames, set on every camera
    /// at the start; `None`, the default: the model's power-up settings (the profile's
    /// `cameras.controllerFrames.powerUp`; on the Samsung HMD Odyssey no exposure at
    /// all: the frames are black).
    pub controller_frame_settings: Option<FrameSettings>,
}

impl Default for LiveConfig {
    fn default() -> Self {
        Self {
            frame_rate: FrameRate::Hz30,
            controller_frames: false,
            exposure: ExposureControl::Auto(AutoExposureConfig::default()),
            initial: ExposureSettings {
                exposure_us: DEFAULT_EXPOSURE_US,
                gain: DEFAULT_GAIN,
            },
            queue_depth: 32,
            camera_time_offset_ns: None,
            controller_frame_settings: None,
        }
    }
}

/// Counters of a [`LiveHeadset`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LiveStats {
    /// Motion sensor reports delivered.
    pub imu_reports: u64,
    /// Motion samples delivered.
    pub imu_samples: u64,
    /// Frame sets delivered.
    pub frame_sets: u64,
    /// Controller-tracking frame sets left out.
    pub controller_frames_skipped: u64,
    /// Frame sets delivered before the clock relation was known (no sensor
    /// time).
    pub frames_without_sensor_time: u64,
    /// Exposure changes commanded.
    pub exposure_changes: u64,
    /// Calibrated samples the driver delivered that did not match the
    /// samples decoded from the raw reports (should stay 0).
    pub sample_mismatches: u64,
    /// The capture thread's counters.
    pub capture: CaptureStats,
}

impl LiveStats {
    /// As JSON.
    pub fn to_json(&self) -> Value {
        let c = &self.capture;
        json!({
            "imu_reports": self.imu_reports,
            "imu_samples": self.imu_samples,
            "frame_sets": self.frame_sets,
            "controller_frames_skipped": self.controller_frames_skipped,
            "frames_without_sensor_time": self.frames_without_sensor_time,
            "exposure_changes": self.exposure_changes,
            "sample_mismatches": self.sample_mismatches,
            "capture": {
                "received": c.received,
                "delivered": c.delivered,
                "lost": c.lost,
                "dropped_queue_full": c.dropped_queue_full,
                "corrupt": c.corrupt,
            },
        })
    }
}

/// The live headset: motion sensor and head-tracking cameras streaming,
/// exposure controlled, every frame put on the motion sensor's clock.
///
/// Events come in the order they reach this process. Dropping it (or
/// [`stop`](Self::stop)) stops the camera stream and releases the devices.
pub struct LiveHeadset {
    // Field order matters: the stream stops before the cameras' command
    // interface is released.
    stream: Option<CameraStream>,
    cameras: Option<WmrCameras>,
    headset: WmrHeadset,
    config: WmrConfig,
    calibration: HeadsetCalibration,
    calibration_json: Vec<u8>,
    info: SourceInfo,
    live: LiveConfig,
    camera_time_offset_ns: i64,
    metadata_layout: MetadataLayout,
    auto: Option<AutoExposure>,
    settings: ExposureSettings,
    pending: VecDeque<SensorEvent>,
    events: Vec<HeadsetEvent>,
    headset_events: Vec<HeadsetEvent>,
    stats: LiveStats,
    reported: CaptureStats,
    bad_reported: u64,
    last_brightness: Option<f64>,
    last_frame: Instant,
}

impl std::fmt::Debug for LiveHeadset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveHeadset")
            .field("info", &self.info)
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}

/// Description of the frame timing model, for headers.
fn clock_description(offset_ns: i64) -> Value {
    json!({
        "observations": "every motion sensor report: (sensor time of its last sample, host time it was read)",
        "estimator": "codebrix_hmd_core::ClockEstimator::default(): per 1 s of sensor time the observation with the smallest host-sensor difference, straight line through the last 60; from three buckets on, minima more than 10 ms from their median are left out of the line",
        "frame_host_midpoint": "host arrival of the first USB payload minus 19.2 sensor line times (the image rows in that payload) minus half the exposure (codebrix_hmd_wmr::camera::FrameMetadata::exposure_midpoint_before_arrival_ns)",
        "frame_sensor_midpoint": "host midpoint converted with the estimate current when the frame was delivered, plus camera_time_offset_ns",
        "camera_time_offset_ns": offset_ns,
    })
}

impl LiveHeadset {
    /// Opens the headset `profile` describes, reads its calibration, starts the motion
    /// sensor and the cameras.
    pub fn open(profile: Arc<HeadsetProfile>, live: LiveConfig) -> HmdResult<Self> {
        let model = CameraModel::from_profile(&profile)?;
        let metadata_layout = model.metadata;
        let controller_frames = live.controller_frame_settings.or(model.controller_power_up());
        let camera_time_offset_ns = live
            .camera_time_offset_ns
            .unwrap_or_else(|| (profile.tracking.camera_time_offset_ms * 1e6).round() as i64);
        let mut headset = WmrHeadset::open(Arc::clone(&profile))?;
        let calibration = headset.read_calibration()?;
        let config = headset
            .config()
            .cloned()
            .ok_or_else(|| HmdError::InvalidState("no calibration".to_string()))?;
        // The calibration as the device stores it; for a profile whose calibration is
        // inline, that calibration in its inline form.
        let calibration_json = match headset.config_block() {
            Some(b) => b.json.clone(),
            None => serde_json::to_vec(&codebrix_hmd_profile::inline::headset_calibration_json(&calibration)).unwrap_or_default(),
        };
        headset.keep_raw_sensor_reports(true);
        headset.start_sensors()?;
        let mut cameras = WmrCameras::open(&calibration, model)?;
        let layout = cameras.layout().clone();
        let (auto, exposure_json) = match live.exposure {
            ExposureControl::Auto(c) => {
                c.validate().map_err(HmdError::InvalidState)?;
                (
                    Some(AutoExposure::new(c, live.initial)),
                    json!({
                        "mode": "auto",
                        "target": c.target,
                        "black_level": c.black_level,
                        "ignore_brightest": c.ignore_brightest,
                        "start_band": c.start_band,
                        "settle_band": c.settle_band,
                        "damping": c.damping,
                        "max_step": c.max_step,
                        "min_exposure_us": c.min_exposure_us,
                        "knee_exposure_us": c.knee_exposure_us,
                        "max_exposure_us": c.max_exposure_us,
                        "min_gain": c.min_gain,
                        "max_gain": c.max_gain,
                        "initial_exposure_us": live.initial.exposure_us,
                        "initial_gain": live.initial.gain,
                    }),
                )
            }
            ExposureControl::Fixed(s) => (
                None,
                json!({ "mode": "fixed", "exposure_us": s.exposure_us, "gain": s.gain }),
            ),
        };
        let settings = match live.exposure {
            ExposureControl::Fixed(s) => s,
            ExposureControl::Auto(_) => live.initial,
        };
        for region in &layout.cameras {
            cameras.set_exposure_gain(region.camera, settings.exposure_us, settings.gain)?;
            if let Some(c) = controller_frames {
                cameras.set_controller_exposure_gain(region.camera, c.exposure_us, c.gain)?;
            }
        }
        let exposure_json = match (exposure_json, controller_frames) {
            (Value::Object(mut map), Some(c)) => {
                map.insert(
                    "controller_frames".to_string(),
                    json!({ "exposure_us": c.exposure_us, "gain": c.gain }),
                );
                Value::Object(map)
            }
            (other, _) => other,
        };
        let controller_rate = cameras.model().controller_frame_rate();
        let info = SourceInfo {
            profile: Arc::clone(&profile),
            model: headset.model_name().to_string(),
            identity: calibration.identity.clone(),
            frame_rate: live.frame_rate.per_second(),
            controller_frames: live.controller_frames && controller_rate == Some(live.frame_rate),
            combined_width: layout.width,
            combined_height: layout.height,
            cameras: layout
                .cameras
                .iter()
                .map(|c| CameraEntry {
                    index: c.camera,
                    location: c.location.clone(),
                    camera_id: c.camera_id,
                    x: c.x,
                    width: c.width,
                    height: c.height,
                })
                .collect(),
            exposure: exposure_json,
            clock: clock_description(camera_time_offset_ns),
        };
        let stream = cameras.start(CaptureSettings {
            frame_rate: live.frame_rate,
            queue_depth: live.queue_depth,
            ..CaptureSettings::default()
        })?;
        Ok(Self {
            stream: Some(stream),
            cameras: Some(cameras),
            headset,
            config,
            calibration,
            calibration_json,
            info,
            live,
            camera_time_offset_ns,
            metadata_layout,
            auto,
            settings,
            pending: VecDeque::new(),
            events: Vec::new(),
            headset_events: Vec::new(),
            stats: LiveStats::default(),
            reported: CaptureStats::default(),
            bad_reported: 0,
            last_brightness: None,
            last_frame: Instant::now(),
        })
    }

    /// The calibration JSON exactly as stored in the headset.
    pub fn calibration_json(&self) -> &[u8] {
        &self.calibration_json
    }

    /// The automatic exposure controller, if exposure is automatic.
    pub fn auto_exposure(&self) -> Option<&AutoExposure> {
        self.auto.as_ref()
    }

    /// The settings last commanded.
    pub fn exposure(&self) -> ExposureSettings {
        self.settings
    }

    /// Brightness measure of the last room-tracking frames (mean of the
    /// cameras).
    pub fn last_brightness(&self) -> Option<f64> {
        self.last_brightness
    }

    /// The counters so far.
    pub fn stats(&self) -> LiveStats {
        let mut stats = self.stats;
        if let Some(stream) = &self.stream {
            stats.capture = stream.stats();
        }
        stats
    }

    /// The motion sensor driver (for its clock estimate and counters).
    pub fn headset(&self) -> &WmrHeadset {
        &self.headset
    }

    /// Moves the headset's own events other than motion samples (wear
    /// sensor, lens separation, buttons, ...) that arrived since the last
    /// call into `out`, in arrival order. They are also delivered as
    /// [`SensorEvent::Note`]s (as text); this keeps them structured. At
    /// most [`HEADSET_EVENTS_KEPT`] are kept between calls (the oldest go).
    pub fn take_headset_events(&mut self, out: &mut Vec<HeadsetEvent>) {
        out.append(&mut self.headset_events);
    }

    /// Changes the exposure and gain of the controller-tracking frames of
    /// every camera while running (the frames' metadata shows the new
    /// values a few frames later; the frames stay correctly classified).
    pub fn set_controller_frame_settings(&mut self, settings: FrameSettings) -> HmdResult<()> {
        let cameras = self
            .cameras
            .as_mut()
            .ok_or_else(|| HmdError::InvalidState("the cameras are closed".to_string()))?;
        let indices: Vec<usize> = cameras.layout().cameras.iter().map(|c| c.camera).collect();
        for camera in indices {
            cameras.set_controller_exposure_gain(camera, settings.exposure_us, settings.gain)?;
        }
        self.live.controller_frame_settings = Some(settings);
        Ok(())
    }

    /// Switches the headset's displays on or off (see
    /// [`Headset::set_screens_on`]).
    pub fn set_screens_on(&mut self, on: bool) -> HmdResult<()> {
        self.headset.set_screens_on(on)
    }

    /// How the headset's lens-separation readings map to millimetres (see
    /// [`Headset::lens_separation_scale`]).
    pub fn lens_separation_scale(&self) -> Option<LensSeparationScale> {
        self.headset.lens_separation_scale()
    }

    /// Stops the cameras and releases them. Returns the final counters, or
    /// the first error from stopping.
    pub fn stop(mut self) -> HmdResult<LiveStats> {
        self.shut_down()
    }

    fn shut_down(&mut self) -> HmdResult<LiveStats> {
        let mut stats = self.stats;
        let stopped = match self.stream.take() {
            Some(stream) => stream.stop().map(|c| {
                stats.capture = c;
            }),
            None => Ok(()),
        };
        let closed = match self.cameras.take() {
            Some(cameras) => cameras.close(),
            None => Ok(()),
        };
        stopped.and(closed).map(|()| stats)
    }

    /// Collects what arrived into the pending queue.
    fn gather(&mut self, wait: Duration) -> HmdResult<()> {
        self.events.clear();
        self.headset.poll_events(wait, &mut self.events)?;
        let (reports, discarded) = self.headset.take_raw_sensor_reports();
        let mut decoded_samples = Vec::new();
        for report in reports {
            match ImuPacket::decode(report.host_ns, &report.bytes, &self.config) {
                Ok(packet) => {
                    self.stats.imu_reports += 1;
                    self.stats.imu_samples += packet.samples.len() as u64;
                    decoded_samples.extend(packet.samples.iter().map(|s| s.sample));
                    self.pending.push_back(SensorEvent::Imu(packet));
                }
                Err(e) => self.pending.push_back(SensorEvent::Note(Note {
                    host_ns: report.host_ns,
                    text: format!("undecodable sensor report: {e}"),
                })),
            }
        }
        let now = codebrix_hmd_wmr::monotonic_ns();
        if discarded > 0 {
            self.pending.push_back(SensorEvent::Loss(Loss {
                host_ns: now,
                kind: LossKind::SensorReportsDiscarded,
                count: discarded,
            }));
        }
        // The driver's own calibrated samples must be the ones decoded here.
        let mut driver_samples = Vec::new();
        for event in &self.events {
            match event {
                HeadsetEvent::Imu(sample) => driver_samples.push(*sample),
                other => {
                    self.pending.push_back(SensorEvent::Note(Note {
                        host_ns: now,
                        text: format!("{other:?}"),
                    }));
                    if self.headset_events.len() >= HEADSET_EVENTS_KEPT {
                        self.headset_events.remove(0);
                    }
                    self.headset_events.push(other.clone());
                }
            }
        }
        if discarded == 0 && driver_samples != decoded_samples {
            self.stats.sample_mismatches += 1;
        }
        self.take_frames()?;
        self.report_losses();
        Ok(())
    }

    fn take_frames(&mut self) -> HmdResult<()> {
        loop {
            let received = match self.stream.as_ref() {
                Some(stream) => stream.frames().try_recv(),
                None => return Err(HmdError::InvalidState("the cameras are stopped".into())),
            };
            let mut frames = match received {
                Ok(frames) => frames,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    // The capture thread ended: find out why.
                    let error = match self.stream.take().map(CameraStream::stop) {
                        Some(Err(e)) => e,
                        _ => HmdError::InvalidState("the camera capture ended".to_string()),
                    };
                    return Err(error);
                }
            };
            let delivered = codebrix_hmd_wmr::monotonic_ns();
            self.last_frame = Instant::now();
            let kind = frames.first().map(|f| f.kind);
            if kind == Some(CameraFrameKind::ControllerTracking) && !self.info.controller_frames {
                self.stats.controller_frames_skipped += 1;
                continue;
            }
            let clock = self.headset.device_clock();
            let mut known = true;
            for frame in &mut frames {
                frame.sensor_exposure_midpoint_ns = clock
                    .host_to_device(frame.host_exposure_midpoint_ns)
                    .map(|t| t.saturating_add_signed(self.camera_time_offset_ns));
                known &= frame.sensor_exposure_midpoint_ns.is_some();
            }
            if !known {
                self.stats.frames_without_sensor_time += 1;
            }
            let set = FrameSet {
                sequence: frames.first().map_or(0, |f| f.sequence),
                host_delivered_ns: delivered,
                frames,
            };
            let change = if kind == Some(CameraFrameKind::RoomTracking) {
                self.control_exposure(&set)?
            } else {
                None
            };
            self.stats.frame_sets += 1;
            self.pending.push_back(SensorEvent::Frames(set));
            if let Some(change) = change {
                self.pending.push_back(SensorEvent::Exposure(change));
            }
        }
        if self.last_frame.elapsed() > Duration::from_secs(3) {
            return Err(HmdError::Timeout("no camera frames for 3 s".to_string()));
        }
        Ok(())
    }

    fn control_exposure(&mut self, set: &FrameSet) -> HmdResult<Option<ExposureChange>> {
        let n = set.frames.len().max(1) as f64;
        let mut brightness = 0.0;
        let (mut exposure, mut gain) = (0.0, 0.0);
        for frame in &set.frames {
            let stats: ImageStatistics = frame.statistics(4);
            brightness += match &self.auto {
                Some(auto) => auto.brightness(&stats),
                None => stats.mean(),
            };
            exposure += frame.exposure_us as f64;
            gain += frame.gain as f64;
        }
        brightness /= n;
        self.last_brightness = Some(brightness);
        let Some(auto) = self.auto.as_mut() else {
            return Ok(None);
        };
        if let Some(meta) = set.metadata(0, &self.metadata_layout) {
            auto.set_exposure_quantum_us(meta.line_time_ns() / 1000.0);
        }
        let Some(next) = auto.update(Measurement {
            brightness,
            exposure_us: exposure / n,
            gain: gain / n,
        }) else {
            return Ok(None);
        };
        let state = auto.state();
        let cameras = self
            .cameras
            .as_mut()
            .ok_or_else(|| HmdError::InvalidState("the cameras are closed".to_string()))?;
        for frame in &set.frames {
            cameras.set_exposure_gain(frame.camera, next.exposure_us, next.gain)?;
        }
        self.settings = next;
        self.stats.exposure_changes += 1;
        Ok(Some(ExposureChange {
            host_ns: codebrix_hmd_wmr::monotonic_ns(),
            settings: next,
            brightness,
            state,
        }))
    }

    /// Turns increases of the capture thread's loss counters into events.
    fn report_losses(&mut self) {
        let Some(stream) = &self.stream else { return };
        let now = stream.stats();
        let before = self.reported;
        for (kind, new, old) in [
            (LossKind::CameraFramesLost, now.lost, before.lost),
            (LossKind::CameraFramesQueueFull, now.dropped_queue_full, before.dropped_queue_full),
            (LossKind::CameraFramesCorrupt, now.corrupt, before.corrupt),
        ] {
            if new > old {
                self.pending.push_back(SensorEvent::Loss(Loss {
                    host_ns: codebrix_hmd_wmr::monotonic_ns(),
                    kind,
                    count: new - old,
                }));
            }
        }
        let (_, bad) = self.headset.sensor_report_counts();
        if bad > self.bad_reported {
            self.pending.push_back(SensorEvent::Loss(Loss {
                host_ns: codebrix_hmd_wmr::monotonic_ns(),
                kind: LossKind::SensorReportsUndecodable,
                count: bad - self.bad_reported,
            }));
            self.bad_reported = bad;
        }
        self.reported = now;
    }
}

impl SensorSource for LiveHeadset {
    fn calibration(&self) -> &HeadsetCalibration {
        &self.calibration
    }

    fn info(&self) -> &SourceInfo {
        &self.info
    }

    fn poll(&mut self, timeout: Duration) -> HmdResult<Poll> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(event) = self.pending.pop_front() {
                return Ok(Poll::Event(event));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            // Short waits, so frames are picked up promptly too.
            self.gather(left.min(Duration::from_millis(2)))?;
            if self.pending.is_empty() && Instant::now() >= deadline {
                return Ok(Poll::Idle);
            }
        }
    }
}

impl Drop for LiveHeadset {
    fn drop(&mut self) {
        let _ = self.shut_down();
    }
}
