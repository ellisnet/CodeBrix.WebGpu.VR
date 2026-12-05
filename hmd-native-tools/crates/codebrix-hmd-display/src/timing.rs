//! Frame timing: CPU-side present intervals and GPU timestamp measurements.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

/// Summary statistics of a series of durations, in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    /// Number of samples.
    pub count: usize,
    /// Arithmetic mean.
    pub mean_ms: f64,
    /// Smallest sample.
    pub min_ms: f64,
    /// Largest sample.
    pub max_ms: f64,
    /// 99th percentile (nearest rank).
    pub p99_ms: f64,
    /// Population standard deviation.
    pub std_dev_ms: f64,
}

impl Summary {
    /// Summarises the samples (milliseconds); `None` when there are none.
    pub fn of(samples_ms: &[f64]) -> Option<Self> {
        if samples_ms.is_empty() {
            return None;
        }
        let n = samples_ms.len();
        let mut sorted = samples_ms.to_vec();
        sorted.sort_by(f64::total_cmp);
        let mean = sorted.iter().sum::<f64>() / n as f64;
        let var = sorted.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / n as f64;
        let rank = ((0.99 * n as f64).ceil() as usize).clamp(1, n);
        Some(Self {
            count: n,
            mean_ms: mean,
            min_ms: sorted[0],
            max_ms: sorted[n - 1],
            p99_ms: sorted[rank - 1],
            std_dev_ms: var.sqrt(),
        })
    }
}

/// Frame statistics of an [`HmdDisplay`](crate::HmdDisplay).
#[derive(Clone, Debug, PartialEq)]
pub struct FrameStats {
    /// Frames presented since the display was opened.
    pub frames_presented: u64,
    /// Time from the end of `HmdDisplay::open` until the first frame's present call returned
    /// (includes the application's first frame; the mode set on the panel is normally
    /// spent inside `open` by its black frame, see `HmdDisplay::mode_set_time`, and only
    /// falls into this time when that frame could not be presented).
    pub first_present_ms: Option<f64>,
    /// The panel's nominal frame period from the mode timings, in milliseconds.
    pub nominal_period_ms: f64,
    /// Time between consecutive presents (CPU clock, measured right after each present call).
    pub present_interval: Option<Summary>,
    /// Intervals longer than 1.5 nominal periods (each is at least one missed refresh).
    pub late_intervals: usize,
    /// Time `begin_frame` spent waiting for a free panel image (where Fifo throttles).
    pub acquire_wait: Option<Summary>,
    /// GPU time of the application's eye rendering, when it used
    /// [`Frame::app_timestamp_writes`](crate::Frame::app_timestamp_writes).
    pub gpu_app: Option<Summary>,
    /// GPU time of the library's compositing pass.
    pub gpu_composite: Option<Summary>,
    /// Angle (degrees) between the head orientation a frame was rendered for and the one
    /// it was reprojected to, for frames that were reprojected.
    pub reprojection_degrees: Option<Summary>,
    /// Frames (in total) that `end_frame` found too late for the vblank planned at
    /// `begin_frame`, and reprojected for a later one.
    pub retargeted_frames: u64,
    /// Time from the moment `end_frame` sampled the head orientation for reprojection to the
    /// moment the frame's middle row is expected to light up (the prediction horizon of
    /// the reprojected image).
    pub composite_prediction: Option<Summary>,
}

/// Raw per-frame samples, kept by the display.
#[derive(Default)]
pub(crate) struct Recorder {
    pub(crate) frames_presented: u64,
    pub(crate) first_present_ms: Option<f64>,
    pub(crate) present_intervals_ms: Vec<f64>,
    pub(crate) acquire_wait_ms: Vec<f64>,
    pub(crate) gpu_app_ms: Vec<f64>,
    /// The render scale of each `gpu_app_ms` sample's frame.
    pub(crate) gpu_app_scale: Vec<f32>,
    pub(crate) gpu_composite_ms: Vec<f64>,
    pub(crate) warp_degrees: Vec<f64>,
    pub(crate) retargeted_frames: u64,
    pub(crate) composite_horizon_ms: Vec<f64>,
}

impl Recorder {
    pub(crate) fn stats(&self, nominal_period_ms: f64, skip_first: usize) -> FrameStats {
        let tail = |v: &[f64]| Summary::of(v.get(skip_first.min(v.len())..).unwrap_or(&[]));
        let intervals = self.present_intervals_ms.get(skip_first.min(self.present_intervals_ms.len())..);
        FrameStats {
            frames_presented: self.frames_presented,
            first_present_ms: self.first_present_ms,
            nominal_period_ms,
            present_interval: tail(&self.present_intervals_ms),
            late_intervals: intervals
                .unwrap_or(&[])
                .iter()
                .filter(|ms| **ms > 1.5 * nominal_period_ms)
                .count(),
            acquire_wait: tail(&self.acquire_wait_ms),
            gpu_app: tail(&self.gpu_app_ms),
            gpu_composite: tail(&self.gpu_composite_ms),
            reprojection_degrees: tail(&self.warp_degrees),
            retargeted_frames: self.retargeted_frames,
            composite_prediction: tail(&self.composite_horizon_ms),
        }
    }

    /// Like [`stats`](Self::stats), over the newest `frames` samples of each series.
    pub(crate) fn recent_stats(&self, nominal_period_ms: f64, frames: usize) -> FrameStats {
        let last = |v: &[f64]| v[v.len().saturating_sub(frames)..].to_vec();
        let recent = Recorder {
            frames_presented: self.frames_presented,
            first_present_ms: self.first_present_ms,
            present_intervals_ms: last(&self.present_intervals_ms),
            acquire_wait_ms: last(&self.acquire_wait_ms),
            gpu_app_ms: last(&self.gpu_app_ms),
            gpu_app_scale: self.gpu_app_scale[self.gpu_app_scale.len().saturating_sub(frames)..].to_vec(),
            gpu_composite_ms: last(&self.gpu_composite_ms),
            warp_degrees: last(&self.warp_degrees),
            retargeted_frames: self.retargeted_frames,
            composite_horizon_ms: last(&self.composite_horizon_ms),
        };
        recent.stats(nominal_period_ms, 0)
    }
}

pub(crate) fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

const SLOT_IDLE: u8 = 0;
const SLOT_MAPPING: u8 = 1;
const SLOT_READY: u8 = 2;
const SLOT_FAILED: u8 = 3;

/// Query indices inside one frame's query sets: each set holds a begin and an end stamp.
pub(crate) const BEGIN: u32 = 0;
pub(crate) const END: u32 = 1;
/// Where the composite pass's stamps land in the resolve buffer (query resolves need
/// 256-byte aligned destinations).
const COMPOSITE_OFFSET: u64 = wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT;
const BYTES: u64 = COMPOSITE_OFFSET + 16;

struct Slot {
    app_set: wgpu::QuerySet,
    composite_set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    state: Arc<AtomicU8>,
    app_used: bool,
    app_scale: f32,
}

/// A small ring of timestamp query sets so results can be read back without stalling.
pub(crate) struct GpuTimer {
    slots: Vec<Slot>,
    period_ns: f64,
}

impl GpuTimer {
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue, slots: usize) -> Self {
        let set = |label: &str| {
            device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some(label),
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            })
        };
        let slots = (0..slots)
            .map(|_| Slot {
                app_set: set("codebrix-hmd-display app timestamps"),
                composite_set: set("codebrix-hmd-display composite timestamps"),
                resolve: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("codebrix-hmd-display timestamp resolve"),
                    size: BYTES,
                    usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                }),
                readback: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("codebrix-hmd-display timestamp readback"),
                    size: BYTES,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                state: Arc::new(AtomicU8::new(SLOT_IDLE)),
                app_used: false,
                app_scale: 1.0,
            })
            .collect();
        Self { slots, period_ns: f64::from(queue.get_timestamp_period()) }
    }

    pub(crate) fn slot_for(&self, frame_index: u64) -> usize {
        (frame_index % self.slots.len() as u64) as usize
    }

    /// The query set the application's passes write to (begin = 0, end = 1).
    pub(crate) fn app_set(&self, slot: usize) -> &wgpu::QuerySet {
        &self.slots[slot].app_set
    }

    /// The query set the composite pass writes to (begin = 0, end = 1).
    pub(crate) fn composite_set(&self, slot: usize) -> &wgpu::QuerySet {
        &self.slots[slot].composite_set
    }

    /// Makes the slot free for a new frame, waiting for its previous readback if needed.
    pub(crate) fn prepare(&mut self, device: &wgpu::Device, slot: usize, rec: &mut Recorder) {
        if self.slots[slot].state.load(Ordering::Acquire) == SLOT_MAPPING {
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        }
        self.harvest_slot(slot, rec);
    }

    /// Records the resolve and copy for this frame's queries. The application's set is
    /// only resolved when the application wrote to it this frame (rendering at
    /// `render_scale`).
    pub(crate) fn encode_resolve(&mut self, encoder: &mut wgpu::CommandEncoder, slot: usize, app_used: bool, render_scale: f32) {
        let s = &mut self.slots[slot];
        s.app_used = app_used;
        s.app_scale = render_scale;
        if app_used {
            encoder.resolve_query_set(&s.app_set, 0..2, &s.resolve, 0);
        }
        encoder.resolve_query_set(&s.composite_set, 0..2, &s.resolve, COMPOSITE_OFFSET);
        encoder.copy_buffer_to_buffer(&s.resolve, 0, &s.readback, 0, Some(BYTES));
    }

    /// Starts mapping this frame's readback buffer (after the submit that fills it).
    pub(crate) fn start_readback(&mut self, slot: usize) {
        let s = &self.slots[slot];
        s.state.store(SLOT_MAPPING, Ordering::Release);
        let state = Arc::clone(&s.state);
        s.readback.map_async(wgpu::MapMode::Read, .., move |r| {
            state.store(if r.is_ok() { SLOT_READY } else { SLOT_FAILED }, Ordering::Release);
        });
    }

    /// Collects every slot whose readback has finished.
    pub(crate) fn harvest(&mut self, rec: &mut Recorder) {
        for slot in 0..self.slots.len() {
            self.harvest_slot(slot, rec);
        }
    }

    fn harvest_slot(&mut self, slot: usize, rec: &mut Recorder) {
        let s = &mut self.slots[slot];
        match s.state.load(Ordering::Acquire) {
            SLOT_READY => {
                let t: Vec<u64> = {
                    let view = s.readback.get_mapped_range(..);
                    view.as_chunks::<8>().0.iter().map(|c| u64::from_le_bytes(*c)).collect()
                };
                s.readback.unmap();
                let span = |base: usize| {
                    let (a, b) = (t[base + BEGIN as usize], t[base + END as usize]);
                    (a != 0 && b > a).then(|| (b - a) as f64 * self.period_ns / 1e6)
                };
                if s.app_used
                    && let Some(v) = span(0)
                {
                    rec.gpu_app_ms.push(v);
                    rec.gpu_app_scale.push(s.app_scale);
                }
                if let Some(v) = span((COMPOSITE_OFFSET / 8) as usize) {
                    rec.gpu_composite_ms.push(v);
                }
                s.state.store(SLOT_IDLE, Ordering::Release);
            }
            SLOT_FAILED => {
                s.state.store(SLOT_IDLE, Ordering::Release);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_of_known_values() {
        let s = Summary::of(&[1.0, 2.0, 3.0, 4.0]).unwrap();
        assert_eq!(s.count, 4);
        assert!((s.mean_ms - 2.5).abs() < 1e-12);
        assert_eq!((s.min_ms, s.max_ms, s.p99_ms), (1.0, 4.0, 4.0));
        assert!((s.std_dev_ms - 1.25f64.sqrt()).abs() < 1e-12);
        assert_eq!(Summary::of(&[]), None);
    }

    #[test]
    fn p99_uses_nearest_rank() {
        let samples: Vec<f64> = (1..=200).map(f64::from).collect();
        assert_eq!(Summary::of(&samples).unwrap().p99_ms, 198.0);
    }

    #[test]
    fn stats_skip_warm_up_and_count_late_frames() {
        let rec = Recorder {
            frames_presented: 6,
            present_intervals_ms: vec![50.0, 11.1, 11.1, 22.2, 11.1],
            ..Recorder::default()
        };
        let stats = rec.stats(11.11, 1);
        assert_eq!(stats.present_interval.unwrap().count, 4);
        assert_eq!(stats.late_intervals, 1);
        assert_eq!(rec.stats(11.11, 0).late_intervals, 2);
    }
}
