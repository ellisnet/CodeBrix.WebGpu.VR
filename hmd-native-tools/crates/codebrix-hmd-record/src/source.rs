//! One interface for live headsets and recordings.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use codebrix_hmd_core::{HeadsetCalibration, HmdResult};
use codebrix_hmd_profile::HeadsetProfile;

use crate::event::SensorEvent;
use crate::recording::{EventReader, ReadStats, Recording, SourceInfo};

/// What [`SensorSource::poll`] returned.
#[derive(Debug, Clone)]
pub enum Poll {
    /// The next event.
    Event(SensorEvent),
    /// Nothing arrived within the timeout.
    Idle,
    /// The source has ended (end of a recording; a live source ends only
    /// on errors).
    End,
}

/// A source of motion sensor reports and camera frames: a live headset or
/// a recording of one. Both deliver the same [`SensorEvent`]s, in the order
/// the live headset delivered them (host arrival order), with the same
/// timestamps, so a consumer cannot tell them apart.
pub trait SensorSource {
    /// The headset's calibration.
    fn calibration(&self) -> &HeadsetCalibration;

    /// The headset profile, device and capture settings.
    fn info(&self) -> &SourceInfo;

    /// The headset profile the source is driven by (`info().profile`).
    fn profile(&self) -> &Arc<HeadsetProfile> {
        &self.info().profile
    }

    /// Waits up to `timeout` for the next event.
    fn poll(&mut self, timeout: Duration) -> HmdResult<Poll>;
}

/// How a [`Replay`] paces its events.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReplayPace {
    /// Every event at once: deterministic, as fast as the disk and decoder
    /// allow.
    AsFastAsPossible,
    /// Each event when as much time has passed since the first as passed
    /// between them while recording, divided by `speed` (1.0: real time).
    RealTime {
        /// Playback speed factor.
        speed: f64,
    },
}

/// Plays a recording back as a [`SensorSource`].
#[derive(Debug)]
pub struct Replay {
    recording: Recording,
    reader: EventReader,
    pace: ReplayPace,
    start: Option<(Instant, u64)>,
    next: Option<SensorEvent>,
    ended: bool,
}

impl Replay {
    /// Opens the recording in `dir`, played back as the headset its own profile
    /// describes; `fallback` is the profile for a recording that carries none (see
    /// [`Recording::open`]).
    pub fn open(dir: &Path, pace: ReplayPace, fallback: Option<&Arc<HeadsetProfile>>) -> HmdResult<Self> {
        let recording = Recording::open(dir, fallback)?;
        let reader = recording.events()?;
        Ok(Self {
            recording,
            reader,
            pace,
            start: None,
            next: None,
            ended: false,
        })
    }

    /// The recording being played.
    pub fn recording(&self) -> &Recording {
        &self.recording
    }

    /// What reading found so far (damaged records, digest, ...).
    pub fn read_stats(&self) -> ReadStats {
        self.reader.stats()
    }

    fn fetch(&mut self) -> HmdResult<Option<&SensorEvent>> {
        if self.next.is_none() && !self.ended {
            self.next = self.reader.next_event()?;
            self.ended = self.next.is_none();
        }
        Ok(self.next.as_ref())
    }
}

impl SensorSource for Replay {
    fn calibration(&self) -> &HeadsetCalibration {
        &self.recording.calibration
    }

    fn info(&self) -> &SourceInfo {
        &self.recording.header.source
    }

    fn poll(&mut self, timeout: Duration) -> HmdResult<Poll> {
        let pace = self.pace;
        let Some(event) = self.fetch()? else {
            return Ok(Poll::End);
        };
        if let ReplayPace::RealTime { speed } = pace {
            let host_ns = event.host_ns();
            let (start, first_ns) = *self.start.get_or_insert((Instant::now(), host_ns));
            let offset = host_ns.saturating_sub(first_ns) as f64 / speed.max(1e-6);
            let due = start + Duration::from_nanos(offset as u64);
            let now = Instant::now();
            if due > now {
                if due - now > timeout {
                    std::thread::sleep(timeout);
                    return Ok(Poll::Idle);
                }
                std::thread::sleep(due - now);
            }
        }
        Ok(self.next.take().map_or(Poll::End, Poll::Event))
    }
}

/// Re-orders another source's events by their time on the motion sensor's
/// clock ([`SensorEvent::sensor_ns`]): camera frames move back from when
/// they were delivered to the middle of their exposure, among the motion
/// samples taken at that time.
///
/// An event is released once motion sensor reports `window` later than it
/// have arrived (or the source ended), so the window must be longer than
/// the delay between a frame's exposure and its delivery: at 30 frames per
/// second about 20 to 25 ms, an estimate from its parts rather than a direct
/// measurement (the last USB payload of a frame arrives about 17.8 ms after the
/// first, measured; the first arrives about 19 line times, 0.7 ms, plus half the
/// exposure after the exposure's middle; see `codebrix_hmd_wmr::camera`). Events
/// without a sensor time (bookkeeping, frames
/// before the clock is known) keep their place relative to the event before
/// them. Anything that arrives after events later than it were released
/// is released at once and counted as [`late`](Self::late).
#[derive(Debug)]
pub struct TimeOrdered<S> {
    source: S,
    window_ns: u64,
    heap: BinaryHeap<Reverse<(u64, u64)>>,
    events: std::collections::HashMap<u64, SensorEvent>,
    ready: VecDeque<SensorEvent>,
    counter: u64,
    last_key: u64,
    newest_imu: u64,
    released: u64,
    late: u64,
    ended: bool,
}

impl<S: SensorSource> TimeOrdered<S> {
    /// Wraps `source`, holding events back by `window`.
    pub fn new(source: S, window: Duration) -> Self {
        Self {
            source,
            window_ns: window.as_nanos() as u64,
            heap: BinaryHeap::new(),
            events: std::collections::HashMap::new(),
            ready: VecDeque::new(),
            counter: 0,
            last_key: 0,
            newest_imu: 0,
            released: 0,
            late: 0,
            ended: false,
        }
    }

    /// The wrapped source.
    pub fn inner(&self) -> &S {
        &self.source
    }

    /// The wrapped source, for changes.
    pub fn inner_mut(&mut self) -> &mut S {
        &mut self.source
    }

    /// Takes the wrapped source back (events held back are lost).
    pub fn into_inner(self) -> S {
        self.source
    }

    /// Events that arrived too late to be put in order.
    pub fn late(&self) -> u64 {
        self.late
    }

    fn insert(&mut self, event: SensorEvent) {
        let key = match event.sensor_ns() {
            Some(t) => t,
            // No time of its own: right after the event before it.
            None => self.last_key,
        };
        if let SensorEvent::Imu(_) = event {
            self.newest_imu = self.newest_imu.max(key);
        }
        self.last_key = key;
        if key < self.released {
            if event.sensor_ns().is_some() {
                self.late += 1;
            }
            self.ready.push_back(event);
            return;
        }
        self.counter += 1;
        self.heap.push(Reverse((key, self.counter)));
        self.events.insert(self.counter, event);
    }

    fn release(&mut self, all: bool) {
        let limit = self.newest_imu.saturating_sub(self.window_ns);
        while let Some(&Reverse((key, id))) = self.heap.peek() {
            if !all && key > limit {
                break;
            }
            self.heap.pop();
            self.released = self.released.max(key);
            if let Some(event) = self.events.remove(&id) {
                self.ready.push_back(event);
            }
        }
    }
}

impl<S: SensorSource> SensorSource for TimeOrdered<S> {
    fn calibration(&self) -> &HeadsetCalibration {
        self.source.calibration()
    }

    fn info(&self) -> &SourceInfo {
        self.source.info()
    }

    fn poll(&mut self, timeout: Duration) -> HmdResult<Poll> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(event) = self.ready.pop_front() {
                return Ok(Poll::Event(event));
            }
            if self.ended {
                return Ok(Poll::End);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            match self.source.poll(left)? {
                Poll::Event(event) => {
                    self.insert(event);
                    self.release(false);
                }
                Poll::Idle => {
                    if Instant::now() >= deadline {
                        return Ok(Poll::Idle);
                    }
                }
                Poll::End => {
                    self.release(true);
                    self.ended = true;
                }
            }
        }
    }
}
