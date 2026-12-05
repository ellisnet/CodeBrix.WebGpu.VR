//! [`HeadTracker`]: the whole head-tracking pipeline behind one handle.
//!
//! The threads and the data flow are described in the crate documentation. This file
//! wires the pieces together: the sensor pipeline ([`crate::source`]), the
//! visual-inertial tracker's thread ([`crate::worker`]), the pose fusion
//! ([`crate::fusion`]) and, when asked for, the controller position tracking
//! ([`crate::controller_position`]) with the controllers' LED sync ([`crate::led_sync`]),
//! whose per-controller start offsets are set here.

use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use codebrix_hmd_core::glam::{Quat, Vec3};
use codebrix_hmd_core::{HeadsetCalibration, HmdError, HmdResult, TrackedState, TrackingConfig, TrackingHandle, TrackingService};
use codebrix_hmd_record::WriterStats;
use codebrix_hmd_vio::{TrackingStatus, Vio, VioConfig, VioOutput};

use crate::controller_position::{ControllerPositionConfig, ControllerPositionTracker, OpticsFeed, RenderHeading};
use crate::fusion::{FusedPosition, FusionConfig, FusionInput, FusionStats, PoseFusion, TrackerSample};
use crate::source::{HeadsetSource, PipelineShared, PipelineStats, RecordTarget, SourceHeadset, TrackerFeed};
use crate::worker::{self, TrackerWindow, WorkerShared};

/// Settings of a [`HeadTracker`].
#[derive(Debug, Clone)]
pub struct HeadTrackerConfig {
    /// The fast orientation path (codebrix-hmd-core's tracking service).
    pub tracking: TrackingConfig,
    /// The visual-inertial tracker; `None`: no position tracking (the
    /// pipeline still reads the cameras, for instance to record them).
    pub vio: Option<VioConfig>,
    /// The pose fusion.
    pub fusion: FusionConfig,
    /// Record everything the source delivers.
    pub record: Option<RecordTarget>,
    /// Camera frame sets that may wait for the tracker; more are skipped
    /// for it (they are still recorded). Default 2 (chosen; not derived from
    /// a measurement).
    pub max_frames_in_flight: usize,
    /// Make the sensor-reading thread responsive (see
    /// [`crate::cpu::make_current_thread_responsive`]); `false` leaves it at
    /// the default scheduling, for comparisons.
    pub responsive_threads: bool,
    /// Hand the tracker's gyroscope bias estimate to the fast orientation
    /// path while it tracks well (see [`crate::worker::BiasHandover`]), so
    /// the rendered heading does not drift by the bias the fast path cannot
    /// learn while the headset moves.
    pub bias_handover: bool,
    /// Track the motion controllers' positions by their LEDs (needs the
    /// visual-inertial tracker, [`vio`](Self::vio)); see
    /// [`HeadTracker::controller_position`].
    pub controller_position: Option<ControllerPositionConfig>,
}

impl Default for HeadTrackerConfig {
    fn default() -> Self {
        Self {
            tracking: TrackingConfig::default(),
            vio: Some(VioConfig::default()),
            fusion: FusionConfig::default(),
            record: None,
            max_frames_in_flight: 2,
            responsive_threads: true,
            bias_handover: true,
            controller_position: None,
        }
    }
}

/// The head pose for one rendered frame. Frames as everywhere in the workspace
/// (codebrix-hmd-core's convention): the head frame and the render world are
/// right-handed with +X right, +Y up and -Z forward; the render world is gravity-aligned
/// and its heading and origin are what the last recentre made them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderPose {
    /// Head orientation (head to render world) predicted for the photon
    /// time: exactly what the fast path's [`TrackingHandle::predict`]
    /// gives (so it is also what the reprojection compares against).
    pub orientation: Option<Quat>,
    /// Head position in the render world relative to the origin, predicted
    /// for the photon time, metres.
    pub position: Vec3,
    /// The fusion's details.
    pub fused: FusedPosition,
    /// The tracker's newest output.
    pub tracker: Option<VioOutput>,
}

/// What [`HeadTracker::stop`] reports.
#[derive(Debug, Clone, Default)]
pub struct StopReport {
    /// The recording's final counters, or why it failed (when recording).
    pub recording: Option<Result<WriterStats, String>>,
    /// The error that stopped the fast path early, if one did.
    pub tracking_error: Option<String>,
}

/// Head tracking: one owner of the headset's motion sensor and cameras
/// feeding the fast orientation path (codebrix-hmd-core's
/// [`TrackingService`], unchanged), the visual-inertial tracker on its own
/// thread and an optional recorder; and the [`PoseFusion`] that combines
/// them for the renderer.
///
/// Threads: `hmd-tracking` (reads the sensors, runs the orientation filter
/// at the motion sensor's rate, passes events on), `hmd-vio` (the
/// tracker), the camera driver's capture thread, the recorder's writer
/// thread, and with controller position tracking that tracker's own threads
/// ([`crate::controller_position`]); the fusion runs on the caller's (render)
/// thread in [`render_pose`](Self::render_pose). (Thread names are kept within the 15
/// bytes Linux stores, so that they can be found by name.)
pub struct HeadTracker {
    service: Option<TrackingService>,
    handle: TrackingHandle,
    calibration: HeadsetCalibration,
    model_name: String,
    worker: Option<JoinHandle<()>>,
    worker_shared: Option<Arc<Mutex<WorkerShared>>>,
    pipeline: Option<Arc<PipelineShared>>,
    fusion: Mutex<PoseFusion>,
    epoch: Instant,
    max_prediction: Duration,
    controllers: Option<Arc<ControllerPositionTracker>>,
    heading: Arc<RenderHeading>,
    led_sync: Option<Arc<crate::led_sync::LedSync>>,
}

impl std::fmt::Debug for HeadTracker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeadTracker").field("model_name", &self.model_name).finish_non_exhaustive()
    }
}

fn lock_fusion(fusion: &Mutex<PoseFusion>) -> MutexGuard<'_, PoseFusion> {
    fusion.lock().unwrap_or_else(|e| e.into_inner())
}

/// `base` moved by `seconds` (either way).
fn shifted(base: Instant, seconds: f64) -> Instant {
    if seconds >= 0.0 {
        base + Duration::from_secs_f64(seconds)
    } else {
        base.checked_sub(Duration::from_secs_f64(-seconds)).unwrap_or(base)
    }
}

impl HeadTracker {
    /// Starts the pipeline: `open` runs on the tracking thread and returns
    /// the source (a [`codebrix_hmd_record::LiveHeadset`], a replay, ...). Returns
    /// once the source is open and the tracker's thread runs.
    pub fn start<S, F>(open: F, config: HeadTrackerConfig) -> HmdResult<Self>
    where
        S: HeadsetSource + 'static,
        F: FnOnce() -> HmdResult<S> + Send + 'static,
    {
        let pipeline = Arc::new(PipelineShared::default());
        let (feed, receiver) = match config.vio {
            Some(_) => {
                let (sender, receiver) = mpsc::channel();
                (Some(TrackerFeed { sender, max_frames_in_flight: config.max_frames_in_flight.max(1) }), Some(receiver))
            }
            None => (None, None),
        };
        let record = config.record.clone();
        // Controller position tracking (only with the head tracker: it needs head poses).
        let optics_config = config.controller_position.filter(|_| config.vio.is_some());
        let optics = optics_config.map(|c| {
            let (sender, receiver) = mpsc::channel();
            let in_flight = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let led_sync = crate::led_sync::LedSync::new(c.led);
            for (hand, offset_us) in [codebrix_hmd_core::Hand::Left, codebrix_hmd_core::Hand::Right].into_iter().zip(c.led_offsets_us) {
                let control = led_sync.control(hand);
                control.set(crate::led_sync::LedSyncSettings { offset_us, ..control.settings() });
            }
            let feed = OpticsFeed {
                sender: sender.clone(),
                frames: c.frames,
                in_flight: Arc::clone(&in_flight),
                max_in_flight: c.max_frames_queued.max(1),
                led_sync: Some(Arc::clone(&led_sync)),
            };
            (feed, sender, receiver, in_flight, c, led_sync)
        });
        let optics_feed = optics.as_ref().map(|o| o.0.clone());
        let thread_pipeline = Arc::clone(&pipeline);
        let responsive = config.responsive_threads;
        // The source's headset profile, taken when the source is opened (on the tracking
        // thread): the model's facts the trackers need come from it.
        let profile_slot: Arc<Mutex<Option<Arc<codebrix_hmd_profile::HeadsetProfile>>>> = Arc::new(Mutex::new(None));
        let thread_slot = Arc::clone(&profile_slot);
        let service = TrackingService::start(
            move || {
                let source = open()?;
                *thread_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(source.profile()));
                let headset = SourceHeadset::new(source, feed, optics_feed, record.as_ref(), thread_pipeline)?;
                // This runs on the tracking thread, which reads the motion
                // sensor for the orientation path: it must get a CPU at once
                // when a report arrives, even on a busy machine. (After the
                // source and the recorder have started their threads, which
                // keep the default scheduling.)
                if responsive {
                    crate::cpu::make_current_thread_responsive();
                }
                Ok(headset)
            },
            config.tracking,
        )?;
        let calibration = service.calibration().clone();
        let profile = profile_slot.lock().unwrap_or_else(|e| e.into_inner()).take();
        let heading = Arc::new(RenderHeading::default());
        let mut head_sender = None;
        let mut led_sync = None;
        let controllers = match optics {
            Some((_, sender, receiver, in_flight, c, sync)) => {
                head_sender = Some(sender.clone());
                led_sync = Some(Arc::clone(&sync));
                match ControllerPositionTracker::start(&calibration, c, sender, receiver, in_flight, service.handle(), Arc::clone(&heading), Some(sync)) {
                    Ok(t) => Some(t),
                    Err(e) => {
                        let _ = service.stop();
                        return Err(e);
                    }
                }
            }
            None => None,
        };
        let (worker, worker_shared) = match (config.vio, receiver) {
            (Some(vio_config), Some(receiver)) => {
                // The motion sensor's noise is the model's (its profile's), unless set.
                let vio_config = match &profile {
                    Some(p) => vio_config.for_headset(p, &calibration),
                    None => Ok(vio_config),
                };
                let vio = match vio_config.and_then(|c| Vio::new(&calibration, c)) {
                    Ok(v) => v,
                    Err(e) => {
                        let _ = service.stop();
                        return Err(e);
                    }
                };
                let shared = Arc::new(Mutex::new(WorkerShared::default()));
                let fast_path = config.bias_handover.then(|| service.handle());
                let thread = worker::spawn(vio, receiver, Arc::clone(&shared), Arc::clone(&pipeline), fast_path, head_sender)?;
                (Some(thread), Some(shared))
            }
            _ => (None, None),
        };
        Ok(Self {
            handle: service.handle(),
            model_name: service.model_name().to_string(),
            calibration,
            service: Some(service),
            worker,
            fusion: Mutex::new(PoseFusion::new(config.fusion, worker_shared.is_some())),
            worker_shared,
            pipeline: Some(pipeline),
            epoch: Instant::now(),
            max_prediction: config.tracking.max_prediction,
            controllers,
            heading,
            led_sync,
        })
    }

    /// Rotation only, around an already running [`TrackingService`] (for
    /// headsets without cameras, or when position tracking is off): the
    /// position stays at the origin.
    pub fn rotation_only(service: TrackingService, max_prediction: Duration) -> Self {
        Self {
            handle: service.handle(),
            model_name: service.model_name().to_string(),
            calibration: service.calibration().clone(),
            service: Some(service),
            worker: None,
            worker_shared: None,
            pipeline: None,
            fusion: Mutex::new(PoseFusion::new(FusionConfig::default(), false)),
            epoch: Instant::now(),
            max_prediction,
            controllers: None,
            heading: Arc::new(RenderHeading::default()),
            led_sync: None,
        }
    }

    /// Controller position tracking, when it was asked for
    /// ([`HeadTrackerConfig::controller_position`]) and the head tracker runs: plug it
    /// into the controller manager as both its position source and its motion sink.
    pub fn controller_position(&self) -> Option<Arc<ControllerPositionTracker>> {
        self.controllers.clone()
    }

    /// The controllers' LED sync, when controller position tracking runs: hand
    /// [`LedSync::control`](crate::led_sync::LedSync::control) to each controller's driver.
    /// The sensor pipeline keeps its frame cadence current; whether timesyncs are sent
    /// is [`ControllerPositionConfig::led`](crate::controller_position::ControllerPositionConfig::led).
    pub fn led_sync(&self) -> Option<Arc<crate::led_sync::LedSync>> {
        self.led_sync.clone()
    }

    /// The fast orientation path's handle (orientation prediction for the
    /// reprojection, wear state, lens separation, counters).
    pub fn handle(&self) -> TrackingHandle {
        self.handle.clone()
    }

    /// The headset's factory calibration.
    pub fn calibration(&self) -> &HeadsetCalibration {
        &self.calibration
    }

    /// The headset's model name.
    pub fn model_name(&self) -> &str {
        &self.model_name
    }

    /// Whether positions are tracked.
    pub fn position_enabled(&self) -> bool {
        self.worker_shared.is_some()
    }

    /// Asks the headset to switch its screens on or off. (The 2017 Odyssey's screens light
    /// whenever a video signal is present, and no screen command is known to work on it;
    /// see `codebrix_hmd_wmr`.)
    pub fn set_screens_on(&self, on: bool) -> HmdResult<()> {
        match &self.service {
            Some(s) => s.set_screens_on(on),
            None => Err(HmdError::InvalidState("stopped".into())),
        }
    }

    fn seconds(&self, at: Instant) -> f64 {
        if at >= self.epoch {
            (at - self.epoch).as_secs_f64()
        } else {
            -(self.epoch - at).as_secs_f64()
        }
    }

    /// The tracker's newest output.
    pub fn tracker_output(&self) -> Option<VioOutput> {
        self.worker_shared.as_ref().and_then(|s| worker::lock(s).latest)
    }

    /// Host time of a device-clock time (the fast path's clock mapping).
    pub fn host_time_of(state: &TrackedState, device_ns: u64) -> Instant {
        let d = device_ns as i128 - state.sample_timestamp_ns as i128;
        shifted(state.sample_time, d as f64 * 1e-9)
    }

    /// Device-clock time of a host time (the fast path's clock mapping).
    pub fn device_time_of(state: &TrackedState, at: Instant) -> u64 {
        let d = if at >= state.sample_time {
            (at - state.sample_time).as_nanos() as i128
        } else {
            -((state.sample_time - at).as_nanos() as i128)
        };
        (state.sample_timestamp_ns as i128 + d).max(0) as u64
    }

    /// The head pose for a frame rendered now (`now`) whose light leaves
    /// the panel at `at`: the fast path's orientation predicted for `at`,
    /// and the fused position (one fusion update: call once per frame).
    pub fn render_pose(&self, now: Instant, at: Instant) -> RenderPose {
        let orientation = self.handle.predict(at);
        let state = self.handle.latest();
        let tracker = self.tracker_output();
        let sample = match (tracker, state) {
            (Some(out), Some(state)) => {
                let when = Self::host_time_of(&state, out.timestamp_ns);
                Some(TrackerSample {
                    status: out.status,
                    position: out.position,
                    velocity: out.velocity,
                    orientation: out.orientation,
                    reference_orientation: Some(state.predict(when, self.max_prediction).as_dquat()),
                    time: self.seconds(when),
                    resets: out.resets,
                })
            }
            _ => None,
        };
        let fused = lock_fusion(&self.fusion).update(&FusionInput {
            now: self.seconds(now),
            photon: self.seconds(at),
            tracker: sample,
        });
        self.heading.set(fused.heading);
        RenderPose {
            orientation,
            position: fused.position.as_vec3(),
            fused,
            tracker,
        }
    }

    /// Makes the current heading straight ahead and the current position
    /// the origin, together.
    pub fn recenter(&self) {
        self.handle.recenter();
        lock_fusion(&self.fusion).request_recentre();
    }

    /// The fusion's counters.
    pub fn fusion_stats(&self) -> FusionStats {
        lock_fusion(&self.fusion).stats()
    }

    /// Takes the tracker's frame statistics gathered since the last call.
    pub fn take_tracker_window(&self) -> Option<TrackerWindow> {
        self.worker_shared.as_ref().map(|s| std::mem::take(&mut worker::lock(s).window))
    }

    /// The tracker's frame statistics since the start.
    pub fn tracker_total(&self) -> Option<TrackerWindow> {
        self.worker_shared.as_ref().map(|s| worker::lock(s).total)
    }

    /// Wall time the tracker's thread spent tracking, seconds.
    pub fn tracker_busy_seconds(&self) -> Option<f64> {
        self.worker_shared.as_ref().map(|s| worker::lock(s).busy_seconds)
    }

    /// Takes the tracker's status changes since the last call: (device
    /// time in nanoseconds, new status).
    pub fn take_status_changes(&self) -> Vec<(u64, TrackingStatus)> {
        self.worker_shared
            .as_ref()
            .map_or_else(Vec::new, |s| std::mem::take(&mut worker::lock(s).changes))
    }

    /// Adds a note to the recording (when recording; it is written with the next sensor
    /// event, stamped with the host time then).
    pub fn add_note(&self, text: impl Into<String>) {
        if let Some(p) = &self.pipeline {
            p.notes.lock().unwrap_or_else(|e| e.into_inner()).push(text.into());
        }
    }

    /// The sensor pipeline's counters (`None` for [`rotation_only`](Self::rotation_only)).
    pub fn pipeline_stats(&self) -> Option<PipelineStats> {
        self.pipeline.as_ref().map(|p| p.snapshot())
    }

    /// Stops everything (the recording is finished on the way) and reports.
    pub fn stop(mut self) -> HmdResult<StopReport> {
        self.shutdown()
    }

    fn shutdown(&mut self) -> HmdResult<StopReport> {
        let mut report = StopReport::default();
        let result = match self.service.take() {
            Some(service) => service.stop(),
            None => Ok(()),
        };
        if let Err(e) = &result {
            report.tracking_error = Some(e.to_string());
        }
        // The tracking thread has dropped the source and with it the
        // channel: the tracker's thread ends.
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        if let Some(c) = &self.controllers {
            c.stop();
        }
        if let Some(p) = &self.pipeline {
            report.recording = p.recording_result.lock().unwrap_or_else(|e| e.into_inner()).take();
        }
        Ok(report)
    }
}

impl Drop for HeadTracker {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}
