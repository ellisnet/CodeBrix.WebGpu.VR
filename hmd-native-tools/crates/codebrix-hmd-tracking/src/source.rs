//! The single owner of a headset's sensors: one [`SensorSource`] read in
//! one place, fanned out to the fast orientation path, the visual-inertial
//! tracker and an optional recorder.
//!
//! [`SourceHeadset`] wraps a [`HeadsetSource`] (a [`LiveHeadset`], a
//! [`Replay`], ...) as an [`codebrix_hmd_core::Headset`], so that codebrix-hmd-core's
//! [`TrackingService`](codebrix_hmd_core::TrackingService) runs it on its tracking
//! thread exactly as it runs a bare motion-sensor driver: same thread, same
//! orientation filter, same prediction. Each call of
//! [`poll_events`](Headset::poll_events) returns as soon as one motion
//! sensor report has been read; the report's samples go to the orientation
//! filter, and every event (that report included) is passed on without
//! waiting: into a channel to the tracker's thread (camera frames are
//! skipped there while the tracker is still busy with earlier ones, so the
//! channel never grows) and into the recorder's bounded queue.
//!
//! The head tracker never gets frame sets marked as controller-tracking (short
//! exposure) frames. Every other frame set goes to it as a room-tracking frame
//! set, including one whose kind is not known (`FrameSet::kind`, the first
//! frame's kind, is `None` only for a set without frames; the camera driver
//! gives every frame a kind, room-tracking when it cannot tell); such sets are
//! also counted as room frame sets. When controller position tracking is on, the
//! frame sets it uses (room, short-exposure controller frames, or both) and
//! every report's clock observation also go to its thread
//! ([`crate::controller_position`]), with the same rule: skipped while it
//! still has frame sets waiting. Frame sets of unknown kind never go there.
//!
//! Clocks. Three time bases meet here. Motion sensor samples carry the headset's own
//! sensor clock (only differences are meaningful); each report also has its host
//! arrival time (`CLOCK_MONOTONIC`), and the pair (sensor time of the report's last
//! sample, host arrival) is the clock observation sent to the controller tracker as
//! [`ControllerInput::Clock`], from which it maps camera times onto the sensor clock.
//! Camera frames carry an estimated host time of the middle of their exposure (from
//! the camera driver) and, where the source knows it, the same moment on the sensor
//! clock ([`FrameSet::sensor_time_ns`](codebrix_hmd_record::FrameSet::sensor_time_ns)).
//! The LED sync counts from the host exposure midpoint of the first controller frame of
//! each cycle ([`crate::led_sync::LedSync::note_frame_set`], called here for every
//! frame set while controller position tracking runs with the sync on). The
//! controllers' own clocks (100 ns ticks) are a fourth time base, handled by their
//! driver in `codebrix_hmd_wmr`.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use codebrix_hmd_core::{CameraFrameKind, Headset, HeadsetCalibration, HeadsetEvent, HmdError, HmdResult, LensSeparationScale};
use codebrix_hmd_record::synthetic::MemorySource;
use codebrix_hmd_record::{LiveHeadset, Poll, RecordingWriter, Replay, SensorEvent, SensorSource, SourceInfo, WriterStats};
use serde_json::{Value, json};

use crate::controller_position::{ControllerInput, OpticsFeed};

/// A [`SensorSource`] that may also be a real headset: what the pipeline
/// needs beyond the sensor stream. Recordings keep the defaults.
pub trait HeadsetSource: SensorSource {
    /// Moves the headset's own events other than motion samples (wear
    /// sensor, lens separation, buttons) that arrived since the last call
    /// into `out`.
    fn take_headset_events(&mut self, _out: &mut Vec<HeadsetEvent>) {}

    /// Asks the headset to switch its displays on or off (recordings: nothing
    /// to do). On the Samsung HMD Odyssey (2017) the panels light whenever a
    /// video signal is present, and whether the command has any effect is
    /// unknown (see `codebrix_hmd_wmr`).
    fn set_screens_on(&mut self, _on: bool) -> HmdResult<()> {
        Ok(())
    }

    /// How lens-separation readings map to distances.
    fn lens_separation_scale(&self) -> Option<LensSeparationScale> {
        None
    }

    /// The calibration JSON as stored in the headset (for recording), if
    /// the source can be recorded.
    fn calibration_json(&self) -> Option<Vec<u8>> {
        None
    }

    /// Whether events arrive live (their host times are "now"), so the
    /// delay between a report's arrival and its use can be measured.
    fn is_live(&self) -> bool {
        false
    }

    /// The source's own counters, as JSON (kept in a recording's summary).
    fn stats_json(&self) -> Value {
        Value::Null
    }

    /// The exposure settings last commanded and the brightness measure of
    /// the last frames, if the source controls exposure.
    fn exposure_json(&self) -> Value {
        Value::Null
    }
}

impl HeadsetSource for LiveHeadset {
    fn take_headset_events(&mut self, out: &mut Vec<HeadsetEvent>) {
        LiveHeadset::take_headset_events(self, out);
    }

    fn set_screens_on(&mut self, on: bool) -> HmdResult<()> {
        LiveHeadset::set_screens_on(self, on)
    }

    fn lens_separation_scale(&self) -> Option<LensSeparationScale> {
        LiveHeadset::lens_separation_scale(self)
    }

    fn calibration_json(&self) -> Option<Vec<u8>> {
        Some(LiveHeadset::calibration_json(self).to_vec())
    }

    fn is_live(&self) -> bool {
        true
    }

    fn stats_json(&self) -> Value {
        self.stats().to_json()
    }

    fn exposure_json(&self) -> Value {
        let s = self.exposure();
        json!({
            "exposure_us": s.exposure_us,
            "gain": s.gain,
            "state": self.auto_exposure().map(|a| format!("{:?}", a.state())),
            "brightness": self.last_brightness(),
        })
    }
}

impl HeadsetSource for Replay {
    fn calibration_json(&self) -> Option<Vec<u8>> {
        Some(self.recording().calibration_json.clone())
    }
}

impl HeadsetSource for MemorySource {}

/// Plays another source back in real time: each event is released when as
/// much time has passed since the first as passed between their host times
/// (for sources that deliver everything at once, such as a
/// [`MemorySource`]; a [`Replay`] paces itself).
#[derive(Debug)]
pub struct RealTime<S> {
    source: S,
    speed: f64,
    start: Option<(Instant, u64)>,
    next: Option<SensorEvent>,
    ended: bool,
}

impl<S: SensorSource> RealTime<S> {
    /// Paces `source` at `speed` (1.0: real time).
    pub fn new(source: S, speed: f64) -> Self {
        Self { source, speed: speed.max(1e-6), start: None, next: None, ended: false }
    }
}

impl<S: SensorSource> SensorSource for RealTime<S> {
    fn calibration(&self) -> &HeadsetCalibration {
        self.source.calibration()
    }

    fn info(&self) -> &SourceInfo {
        self.source.info()
    }

    fn poll(&mut self, timeout: Duration) -> HmdResult<Poll> {
        if self.next.is_none() && !self.ended {
            match self.source.poll(timeout)? {
                Poll::Event(e) => self.next = Some(e),
                Poll::Idle => return Ok(Poll::Idle),
                Poll::End => self.ended = true,
            }
        }
        let Some(event) = self.next.as_ref() else {
            return Ok(Poll::End);
        };
        let host_ns = event.host_ns();
        let (start, first) = *self.start.get_or_insert((Instant::now(), host_ns));
        let due = start + Duration::from_secs_f64(host_ns.saturating_sub(first) as f64 * 1e-9 / self.speed);
        let now = Instant::now();
        if due > now {
            if due - now > timeout {
                std::thread::sleep(timeout);
                return Ok(Poll::Idle);
            }
            std::thread::sleep(due - now);
        }
        Ok(self.next.take().map_or(Poll::End, Poll::Event))
    }
}

impl<S: HeadsetSource> HeadsetSource for RealTime<S> {
    fn calibration_json(&self) -> Option<Vec<u8>> {
        self.source.calibration_json()
    }
}

/// Leaves out the room-tracking camera frames whose exposure lies in a
/// window (seconds after the first motion sample, on the sensor clock): a
/// forced camera dropout, for testing what the tracking does without
/// vision.
#[derive(Debug)]
pub struct DropFrames<S> {
    source: S,
    window: (f64, f64),
    first_ns: Option<u64>,
    dropped: u64,
}

impl<S: SensorSource> DropFrames<S> {
    /// Drops the frames of `source` exposed between `from` and `to`
    /// seconds.
    pub fn new(source: S, from: f64, to: f64) -> Self {
        Self { source, window: (from, to), first_ns: None, dropped: 0 }
    }

    /// Frame sets dropped so far.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
}

impl<S: SensorSource> SensorSource for DropFrames<S> {
    fn calibration(&self) -> &HeadsetCalibration {
        self.source.calibration()
    }

    fn info(&self) -> &SourceInfo {
        self.source.info()
    }

    fn poll(&mut self, timeout: Duration) -> HmdResult<Poll> {
        loop {
            let poll = self.source.poll(timeout)?;
            match &poll {
                Poll::Event(SensorEvent::Imu(p)) => {
                    if self.first_ns.is_none() {
                        self.first_ns = p.samples.first().map(|s| s.sample.timestamp_ns);
                    }
                }
                Poll::Event(SensorEvent::Frames(set)) => {
                    if let (Some(first), Some(t)) = (self.first_ns, set.sensor_time_ns()) {
                        let s = t.saturating_sub(first) as f64 * 1e-9;
                        if s >= self.window.0 && s < self.window.1 {
                            self.dropped += 1;
                            continue;
                        }
                    }
                }
                _ => {}
            }
            return Ok(poll);
        }
    }
}

impl<S: HeadsetSource> HeadsetSource for DropFrames<S> {
    fn calibration_json(&self) -> Option<Vec<u8>> {
        self.source.calibration_json()
    }
}

/// Where a session is recorded.
#[derive(Debug, Clone)]
pub struct RecordTarget {
    /// The recording directory (must not exist yet).
    pub dir: std::path::PathBuf,
    /// Writer settings.
    pub options: codebrix_hmd_record::WriterOptions,
}

/// Counters of the sensor pipeline (shared with the application).
#[derive(Debug, Default)]
pub struct PipelineShared {
    /// Motion sensor reports read.
    pub imu_reports: AtomicU64,
    /// Room-tracking frame sets read (frame sets of unknown kind count here too, and
    /// go to the head tracker like room frames).
    pub frame_sets: AtomicU64,
    /// Controller-tracking (short exposure) frame sets read.
    pub controller_frame_sets: AtomicU64,
    /// Frame sets passed to controller position tracking.
    pub frames_to_controllers: AtomicU64,
    /// Frame sets not passed to controller position tracking because it still had
    /// frame sets waiting.
    pub frames_skipped_controllers: AtomicU64,
    /// Frame sets passed to the tracker.
    pub frames_to_tracker: AtomicU64,
    /// Frame sets not passed to the tracker because it was still busy.
    pub frames_skipped: AtomicU64,
    /// Frame sets waiting for the tracker.
    pub frames_in_flight: AtomicUsize,
    /// Camera frames lost before reaching the process (from the source's
    /// loss events).
    pub camera_frames_lost: AtomicU64,
    /// Report arrival (driver read) to hand-over to the orientation
    /// filter, live sources only: count, sum and largest, nanoseconds.
    pub handover_count: AtomicU64,
    /// See [`handover_count`](Self::handover_count).
    pub handover_sum_ns: AtomicU64,
    /// See [`handover_count`](Self::handover_count).
    pub handover_max_ns: AtomicU64,
    /// Hand-overs that took longer than 1 ms.
    pub handover_over_1ms: AtomicU64,
    /// The source has ended (end of a recording).
    pub ended: AtomicBool,
    /// Recorder counters, refreshed about once a second.
    pub recorder: Mutex<Option<WriterStats>>,
    /// Notes for the recording, written with the next event (see
    /// [`HeadTracker::add_note`](crate::HeadTracker::add_note)).
    pub notes: Mutex<Vec<String>>,
    /// The recorder's final result.
    pub recording_result: Mutex<Option<Result<WriterStats, String>>>,
    /// A recording is being written: the head tracker's outputs go into it as notes
    /// (`crate::controller_position::head_note`).
    pub record_head_samples: AtomicBool,
}

impl PipelineShared {
    /// A snapshot as plain numbers.
    pub fn snapshot(&self) -> PipelineStats {
        let get = |a: &AtomicU64| a.load(Ordering::Relaxed);
        let count = get(&self.handover_count);
        PipelineStats {
            imu_reports: get(&self.imu_reports),
            frame_sets: get(&self.frame_sets),
            controller_frame_sets: get(&self.controller_frame_sets),
            frames_to_controllers: get(&self.frames_to_controllers),
            frames_skipped_controllers: get(&self.frames_skipped_controllers),
            frames_to_tracker: get(&self.frames_to_tracker),
            frames_skipped: get(&self.frames_skipped),
            camera_frames_lost: get(&self.camera_frames_lost),
            handover_mean_us: (count > 0).then(|| get(&self.handover_sum_ns) as f64 / count as f64 / 1e3),
            handover_max_us: (count > 0).then(|| get(&self.handover_max_ns) as f64 / 1e3),
            handover_over_1ms: get(&self.handover_over_1ms),
            ended: self.ended.load(Ordering::Relaxed),
            recorder: *self.recorder.lock().unwrap_or_else(|e| e.into_inner()),
        }
    }
}

/// Counters of the sensor pipeline.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PipelineStats {
    /// Motion sensor reports read.
    pub imu_reports: u64,
    /// Room-tracking frame sets read (frame sets of unknown kind included).
    pub frame_sets: u64,
    /// Controller-tracking (short exposure) frame sets read.
    pub controller_frame_sets: u64,
    /// Frame sets passed to controller position tracking.
    pub frames_to_controllers: u64,
    /// Frame sets skipped for controller position tracking (it had frame sets waiting).
    pub frames_skipped_controllers: u64,
    /// Frame sets passed to the tracker.
    pub frames_to_tracker: u64,
    /// Frame sets skipped because the tracker was busy.
    pub frames_skipped: u64,
    /// Camera frames lost before reaching the process.
    pub camera_frames_lost: u64,
    /// Mean delay from a report's arrival to its hand-over to the
    /// orientation filter, microseconds (live sources).
    pub handover_mean_us: Option<f64>,
    /// The largest such delay, microseconds.
    pub handover_max_us: Option<f64>,
    /// Hand-overs that took longer than 1 ms.
    pub handover_over_1ms: u64,
    /// The source has ended.
    pub ended: bool,
    /// Recorder counters.
    pub recorder: Option<WriterStats>,
}

/// The path to the tracker's thread.
pub(crate) struct TrackerFeed {
    pub sender: Sender<SensorEvent>,
    pub max_frames_in_flight: usize,
}

/// A [`HeadsetSource`] as a [`Headset`]: the single reader of the sensors,
/// handing motion samples to the caller (the fast orientation path) and
/// passing every event on to the tracker and the recorder.
pub struct SourceHeadset<S: HeadsetSource> {
    source: S,
    model: String,
    feed: Option<TrackerFeed>,
    optics: Option<OpticsFeed>,
    recorder: Option<RecordingWriter>,
    shared: Arc<PipelineShared>,
    live: bool,
    last_recorder_refresh: Instant,
}

impl<S: HeadsetSource> SourceHeadset<S> {
    /// Wraps `source`. `feed` goes to the tracker; `record` starts a
    /// recording of everything the source delivers.
    pub(crate) fn new(
        source: S,
        feed: Option<TrackerFeed>,
        optics: Option<OpticsFeed>,
        record: Option<&RecordTarget>,
        shared: Arc<PipelineShared>,
    ) -> HmdResult<Self> {
        let recorder = match record {
            None => None,
            Some(target) => {
                let json = source
                    .calibration_json()
                    .ok_or_else(|| HmdError::InvalidState("this source cannot be recorded".to_string()))?;
                shared.record_head_samples.store(true, Ordering::Relaxed);
                Some(RecordingWriter::create(&target.dir, source.info(), &json, &target.options)?)
            }
        };
        Ok(Self {
            model: source.info().model.clone(),
            live: source.is_live(),
            source,
            feed,
            optics,
            recorder,
            shared,
            last_recorder_refresh: Instant::now(),
        })
    }

    fn pass_on(&mut self, event: SensorEvent) {
        let shared = &self.shared;
        let room = match &event {
            SensorEvent::Frames(set) => set.kind() != Some(CameraFrameKind::ControllerTracking),
            _ => true,
        };
        match &event {
            SensorEvent::Imu(_) => {
                shared.imu_reports.fetch_add(1, Ordering::Relaxed);
            }
            SensorEvent::Frames(_) if room => {
                shared.frame_sets.fetch_add(1, Ordering::Relaxed);
            }
            SensorEvent::Frames(_) => {
                shared.controller_frame_sets.fetch_add(1, Ordering::Relaxed);
            }
            SensorEvent::Loss(l) if matches!(l.kind, codebrix_hmd_record::LossKind::CameraFramesLost) => {
                shared.camera_frames_lost.fetch_add(l.count, Ordering::Relaxed);
            }
            _ => {}
        }
        let mut push_failed = None;
        if let Some(recorder) = self.recorder.as_mut() {
            let notes: Vec<String> = std::mem::take(&mut *shared.notes.lock().unwrap_or_else(|e| e.into_inner()));
            for text in notes {
                let _ = recorder.push(SensorEvent::Note(codebrix_hmd_record::Note { host_ns: codebrix_hmd_record::monotonic_ns(), text }));
            }
            // Never blocks; a full queue drops (and counts) the event. An error means
            // the writer thread has stopped (a write failed).
            match recorder.push(event.clone()) {
                Err(e) => push_failed = Some(e.to_string()),
                Ok(_) => {
                    if self.last_recorder_refresh.elapsed() >= Duration::from_secs(1) {
                        self.last_recorder_refresh = Instant::now();
                        *shared.recorder.lock().unwrap_or_else(|e| e.into_inner()) = Some(recorder.stats());
                    }
                }
            }
        }
        // The recording stopped early: finish it now (the writer thread has ended, so this
        // returns at once) and keep the writer's own error as the recording's result, so
        // that `StopReport::recording` says why the recording is incomplete instead of
        // saying nothing.
        if let Some(push_error) = push_failed {
            if let Some(recorder) = self.recorder.take() {
                let finished = recorder.finish(json!({ "recorded_by": "codebrix-hmd-tracking sensor pipeline", "stopped_early": push_error }));
                *shared.recording_result.lock().unwrap_or_else(|e| e.into_inner()) = Some(recording_stopped_early(finished, &push_error));
            }
        }
        // Controller position tracking: the frame sets it uses and the clock.
        if let Some(optics) = self.optics.as_ref() {
            // The LED sync counts from the controller frames' cadence.
            if let (Some(sync), SensorEvent::Frames(set)) = (optics.led_sync.as_ref(), &event)
                && let (Some(kind), Some(first)) = (set.kind(), set.frames.first())
            {
                sync.note_frame_set(kind, set.sequence, first.host_exposure_midpoint_ns);
            }
            let sent = match &event {
                SensorEvent::Imu(packet) => {
                    optics.sender.send(ControllerInput::Clock { device_ns: packet.device_ns(), host_ns: packet.host_arrival_ns }).is_ok()
                }
                SensorEvent::Frames(set) if set.kind().is_some_and(|k| optics.frames.uses(k)) => {
                    if optics.in_flight.load(Ordering::Relaxed) >= optics.max_in_flight {
                        shared.frames_skipped_controllers.fetch_add(1, Ordering::Relaxed);
                        true
                    } else {
                        optics.in_flight.fetch_add(1, Ordering::Relaxed);
                        shared.frames_to_controllers.fetch_add(1, Ordering::Relaxed);
                        optics.sender.send(ControllerInput::Frames(set.clone(), Instant::now())).is_ok()
                    }
                }
                _ => true,
            };
            if !sent {
                // Its thread has gone.
                self.optics = None;
            }
        }
        let Some(feed) = self.feed.as_ref() else { return };
        let to_tracker = match &event {
            SensorEvent::Imu(_) => true,
            // The head tracker gets the room-tracking frames only.
            SensorEvent::Frames(_) if !room => false,
            SensorEvent::Frames(_) => {
                if shared.frames_in_flight.load(Ordering::Relaxed) >= feed.max_frames_in_flight {
                    shared.frames_skipped.fetch_add(1, Ordering::Relaxed);
                    false
                } else {
                    shared.frames_in_flight.fetch_add(1, Ordering::Relaxed);
                    shared.frames_to_tracker.fetch_add(1, Ordering::Relaxed);
                    true
                }
            }
            SensorEvent::Loss(_) | SensorEvent::Exposure(_) => true,
            SensorEvent::Note(_) => false,
        };
        if to_tracker {
            let is_frame = matches!(event, SensorEvent::Frames(_));
            if feed.sender.send(event).is_err() {
                // The tracker's thread has gone: stop feeding it.
                if is_frame {
                    shared.frames_in_flight.fetch_sub(1, Ordering::Relaxed);
                }
                self.feed = None;
            }
        }
    }
}

impl<S: HeadsetSource> Headset for SourceHeadset<S> {
    fn model_name(&self) -> &str {
        &self.model
    }

    fn read_calibration(&mut self) -> HmdResult<HeadsetCalibration> {
        Ok(self.source.calibration().clone())
    }

    fn start_sensors(&mut self) -> HmdResult<()> {
        Ok(())
    }

    fn poll_events(&mut self, timeout: Duration, events: &mut Vec<HeadsetEvent>) -> HmdResult<usize> {
        let before = events.len();
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.source.poll(left)? {
                Poll::Event(event) => {
                    let is_imu = if let SensorEvent::Imu(packet) = &event {
                        events.extend(packet.samples.iter().map(|s| HeadsetEvent::Imu(s.sample)));
                        if self.live {
                            let delay = codebrix_hmd_record::monotonic_ns().saturating_sub(packet.host_arrival_ns);
                            let shared = &self.shared;
                            shared.handover_count.fetch_add(1, Ordering::Relaxed);
                            shared.handover_sum_ns.fetch_add(delay, Ordering::Relaxed);
                            shared.handover_max_ns.fetch_max(delay, Ordering::Relaxed);
                            if delay > 1_000_000 {
                                shared.handover_over_1ms.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                        true
                    } else {
                        false
                    };
                    self.pass_on(event);
                    // Back to the orientation filter after every report.
                    if is_imu {
                        break;
                    }
                }
                Poll::Idle => break,
                Poll::End => {
                    self.shared.ended.store(true, Ordering::Relaxed);
                    std::thread::sleep(left);
                    break;
                }
            }
            if Instant::now() >= deadline {
                break;
            }
        }
        self.source.take_headset_events(events);
        Ok(events.len() - before)
    }

    fn set_screens_on(&mut self, on: bool) -> HmdResult<()> {
        self.source.set_screens_on(on)
    }

    fn lens_separation_scale(&self) -> Option<LensSeparationScale> {
        self.source.lens_separation_scale()
    }
}

/// The result kept for a recording whose writer stopped while the session went on: always an
/// error - the writer's own (the write that failed) when finishing it reports one, else the
/// failed hand-over itself.
fn recording_stopped_early(finished: HmdResult<WriterStats>, push_error: &str) -> Result<WriterStats, String> {
    match finished {
        Err(e) => Err(format!("the recording stopped early: {e}")),
        Ok(_) => Err(format!("the recording stopped early: {push_error}")),
    }
}

impl<S: HeadsetSource> Drop for SourceHeadset<S> {
    fn drop(&mut self) {
        // The trackers' channels close with the feeds; the recording is
        // finished with the source's counters.
        self.feed = None;
        self.optics = None;
        if let Some(recorder) = self.recorder.take() {
            let p = self.shared.snapshot();
            let extra = json!({
                "recorded_by": "codebrix-hmd-tracking sensor pipeline",
                "live": self.source.stats_json(),
                "final_exposure": self.source.exposure_json(),
                "pipeline": {
                    "imu_reports": p.imu_reports,
                    "frame_sets": p.frame_sets,
                    "frames_to_tracker": p.frames_to_tracker,
                    "frames_skipped_tracker_busy": p.frames_skipped,
                    "camera_frames_lost": p.camera_frames_lost,
                },
            });
            let result = recorder.finish(extra).map_err(|e| e.to_string());
            *self.shared.recording_result.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_that_stopped_early_keeps_the_writers_error() {
        let kept = recording_stopped_early(Err(HmdError::InvalidState("No space left on device".into())), "the writer is finished");
        let text = kept.expect_err("a recording that stopped early is never a success");
        assert!(text.contains("No space left on device"), "{text}");
        assert!(text.starts_with("the recording stopped early"), "{text}");
    }

    #[test]
    fn a_recording_that_stopped_early_without_a_writer_error_names_the_failed_hand_over() {
        let kept = recording_stopped_early(Ok(WriterStats::default()), "the writer is finished");
        assert_eq!(kept.expect_err("still an error"), "the recording stopped early: the writer is finished");
    }
}
