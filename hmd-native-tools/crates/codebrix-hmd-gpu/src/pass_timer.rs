//! [`PassTimer`]: the GPU time of each STAGE of a frame (the work before the eyes, each eye, the
//! water's capture, the HDR tone pass and bloom, the panels, the interface ...), measured with
//! GPU timestamps and read back a few frames later without ever waiting for the GPU.
//!
//! HOW: whoever records a frame's work calls [`PassTimer::mark`] with a stage number at each
//! boundary between stages, in recording order (across several command encoders of the same
//! frame, as long as they are submitted in that order). Each mark is an empty render pass on a 1 x
//! 1 target that writes one timestamp at its beginning (only `TIMESTAMP_QUERY` is needed, no
//! timestamps inside encoders). The GPU time from one mark to the next belongs to the stage the
//! first mark named; [`IDLE`] names a gap that belongs to no stage (the end of a frame's work, or
//! work between a frame's command buffers). Every interval of the frame between its first and its
//! last mark is so given to exactly one stage, or to none ([`IDLE`], or a stage number not below
//! [`STAGES`]).
//!
//! CLOCK DOMAIN: a timestamp is a reading of the GPU's own counter, in ticks of the queue's
//! timestamp period (`wgpu::Queue::get_timestamp_period`, nanoseconds per tick, read once when the
//! timer is made). Only DIFFERENCES between two marks of one frame are used; the counter is never
//! related to the host's clock, so these times say how long the GPU worked on a stage, not when.
//!
//! THE ORDER OVER FRAMES: a frame's marks are resolved at the beginning of the NEXT frame
//! ([`PassTimer::begin_frame`] records the resolve and the copy into a read-back buffer; by then
//! every command buffer of the previous frame has been submitted before it), mapped after that
//! frame's submit ([`PassTimer::submitted`]) and read once the GPU has written them;
//! [`PassTimer::latest`] gives the newest frame's stage times. A frame's times therefore arrive at
//! least one frame late, usually a few. A frame for which no read-back buffer is free (all four
//! in flight) is not timed. Nothing here ever waits for the GPU.
//!
//! Stages are numbers below [`STAGES`]; what they mean is the caller's (the VR session uses the
//! eight of its statistics block, [`stage`]). The session decides which frames are timed (one in
//! many; marks cost GPU time) and adds two figures measured elsewhere: the display's lens
//! correction and the 2D drawings' redraws, each timed with a timestamp pair of its own.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

/// The number of stages a timer adds up.
pub const STAGES: usize = 8;

/// The stages of a VR session's frame (the order of its statistics block's `pass_ms`).
pub mod stage {
    /// The left eye's scene pass (or BOTH eyes, when they are one multiview pass; the session's
    /// frame flags say which).
    pub const LEFT_EYE: u8 = 0;
    /// The right eye's scene pass (0 when both eyes were one multiview pass).
    pub const RIGHT_EYE: u8 = 1;
    /// The display's lens correction (measured by the display, not by marks).
    pub const LENS: u8 = 2;
    /// The frame's work before the eyes: shadow maps, particle and wave steps, sprite canvases,
    /// animated textures' frames.
    pub const BEFORE_EYES: u8 = 3;
    /// Panels drawn in passes of their own, and the 2D drawings' redraws (those timed by the
    /// drawings' own timestamp pair and added by the session).
    pub const PANELS: u8 = 4;
    /// The water's capture of an eye's picture.
    pub const WATER_CAPTURE: u8 = 5;
    /// The HDR path's tone pass and bloom.
    pub const POST: u8 = 6;
    /// The runtime's interface: controllers, the activation plate, the menu, the fade, the loading
    /// display.
    pub const INTERFACE: u8 = 7;
}
/// The stage of a gap that belongs to no stage.
pub const IDLE: u8 = u8::MAX;
/// The most marks one frame may write (more are ignored, and the frame's times then end there).
/// 64 timestamps are 512 bytes: each frame's place in the resolve buffer starts on the 256-byte
/// boundary a query resolve needs.
pub const MARKS_PER_FRAME: u32 = 64;
/// Frames whose marks may be in flight at once (CHOSEN: a slot is busy from its frame's marks
/// until its read-back is mapped and read, normally a frame or two later).
const SLOTS: u32 = 4;

// The life of a slot: FREE (may take a frame's marks), WRITTEN (this frame's marks go into it),
// COPIED (the resolve and copy are recorded in the next frame's first encoder; a frame with
// fewer than two marks has no interval and goes straight back to FREE), MAPPING (the read-back
// is asked to map after that encoder's submit), READY (mapped; read, unmapped and freed by the
// first `submitted` call that sees it). A failed map frees it without times.
//
// A frame whose encoder is dropped unsubmitted cannot leave a slot stuck: the slots it moved to
// COPIED stay in `copied` until the next `submitted` call, which maps them whichever frame
// recorded the copy (a dropped frame's times are then whatever the read-back held - zero
// timestamps add nothing - and the slot is FREE again). The test
// `frames_dropped_before_their_submit_leave_no_slot_stuck` shows it.

const FREE: u8 = 0;
const WRITTEN: u8 = 1;
const COPIED: u8 = 2;
const MAPPING: u8 = 3;
const READY: u8 = 4;

/// One frame's stage times ([`PassTimer::latest`]).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PassTimes {
    /// The frame they belong to (the number given to [`PassTimer::begin_frame`]).
    pub frame: u64,
    /// GPU milliseconds per stage (0 for a stage that did not run).
    pub ms: [f32; STAGES],
    /// The flags given with the frame ([`PassTimer::set_frame_flags`]).
    pub flags: u32,
}

/// One frame's slot: its stages in mark order and its read-back buffer.
struct Slot {
    frame: u64,
    flags: u32,
    stages: Vec<u8>,
    readback: wgpu::Buffer,
    state: Arc<AtomicU8>,
}

struct Inner {
    slots: Vec<Slot>,
    /// The slot this frame writes into (None: this frame is not timed).
    current: Option<usize>,
    /// The slot of the last frame, to resolve at the next begin.
    pending: Option<usize>,
    /// Slots copied in this frame's encoder (mapped after its submit).
    copied: Vec<usize>,
    latest: Option<PassTimes>,
}

/// Times the stages of every frame (see the [module documentation](self)). Shared between the
/// renderers of one frame loop (`Send + Sync`; the marks take a short lock).
pub struct PassTimer {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    target: wgpu::TextureView,
    period_ns: f64,
    inner: Mutex<Inner>,
}

impl std::fmt::Debug for PassTimer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PassTimer").field("period_ns", &self.period_ns).finish_non_exhaustive()
    }
}

impl PassTimer {
    /// A timer on `device` (None when the device cannot write timestamps: it was made without
    /// `wgpu::Features::TIMESTAMP_QUERY`).
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Arc<PassTimer>> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let count = MARKS_PER_FRAME * SLOTS;
        let queries = device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("codebrix-hmd-gpu pass timer"), ty: wgpu::QueryType::Timestamp, count });
        let bytes = u64::from(MARKS_PER_FRAME) * 8;
        debug_assert_eq!(bytes % u64::from(wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT), 0);
        let resolve = device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-gpu pass timer resolve"), size: bytes * u64::from(SLOTS), usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let slots = (0..SLOTS)
            .map(|_| Slot {
                frame: 0,
                flags: 0,
                stages: Vec::new(),
                readback: device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-gpu pass timer read-back"), size: bytes, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }),
                state: Arc::new(AtomicU8::new(FREE)),
            })
            .collect();
        let target = device
            .create_texture(&wgpu::TextureDescriptor { label: Some("codebrix-hmd-gpu pass timer mark"), size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::R8Unorm, usage: wgpu::TextureUsages::RENDER_ATTACHMENT, view_formats: &[] })
            .create_view(&Default::default());
        Some(Arc::new(PassTimer { queries, resolve, target, period_ns: f64::from(queue.get_timestamp_period()), inner: Mutex::new(Inner { slots, current: None, pending: None, copied: Vec::new(), latest: None }) }))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Begins frame `frame` with `encoder`, the frame's FIRST command encoder of the timed work:
    /// records the resolve of the previous timed frame's marks and their copy for reading back, and,
    /// when `timed`, takes a slot for this frame's marks (none free, or not `timed`: this frame's
    /// marks do nothing). Timing only some frames keeps the marks' own cost off the others.
    /// OBSERVED live on the headset, driven by an Intel integrated GPU: marks on every frame raised the eye passes' GPU time from 4.78 to 5.04 ms. INFERRED, not confirmed: each
    /// pass boundary with a timestamp makes the GPU finish the work before it.
    pub fn begin_frame(&self, encoder: &mut wgpu::CommandEncoder, frame: u64, timed: bool) {
        let mut inner = self.lock();
        if let Some(prev) = inner.pending.take() {
            let n = inner.slots[prev].stages.len() as u32;
            if n >= 2 {
                let base = prev as u32 * MARKS_PER_FRAME;
                let offset = u64::from(base) * 8;
                encoder.resolve_query_set(&self.queries, base..base + n, &self.resolve, offset);
                encoder.copy_buffer_to_buffer(&self.resolve, offset, &inner.slots[prev].readback, 0, u64::from(n) * 8);
                inner.slots[prev].state.store(COPIED, Ordering::Release);
                inner.copied.push(prev);
            } else {
                inner.slots[prev].state.store(FREE, Ordering::Release);
            }
        }
        let free = if timed { inner.slots.iter().position(|s| s.state.load(Ordering::Acquire) == FREE) } else { None };
        inner.current = free;
        if let Some(i) = free {
            let slot = &mut inner.slots[i];
            slot.frame = frame;
            slot.flags = 0;
            slot.stages.clear();
            slot.state.store(WRITTEN, Ordering::Release);
            inner.pending = Some(i);
        }
    }

    /// Flags kept with this frame's times (the session: whether the eyes were one pass).
    pub fn set_frame_flags(&self, flags: u32) {
        let mut inner = self.lock();
        if let Some(i) = inner.current {
            inner.slots[i].flags = flags;
        }
    }

    /// Marks the start of `stage` (below [`STAGES`], or [`IDLE`]) in `encoder` at this point of
    /// the frame: an empty render pass writing a timestamp.
    pub fn mark(&self, encoder: &mut wgpu::CommandEncoder, stage: u8) {
        let mut inner = self.lock();
        let Some(i) = inner.current else { return };
        let n = inner.slots[i].stages.len() as u32;
        if n >= MARKS_PER_FRAME {
            return;
        }
        inner.slots[i].stages.push(stage);
        let index = i as u32 * MARKS_PER_FRAME + n;
        drop(inner);
        let writes = wgpu::RenderPassTimestampWrites { query_set: &self.queries, beginning_of_pass_write_index: Some(index), end_of_pass_write_index: None };
        let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("codebrix-hmd-gpu pass timer mark"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &self.target, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Discard } })],
            depth_stencil_attachment: None,
            timestamp_writes: Some(writes),
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }

    /// After the submit of the frame's command buffers: maps the read-backs copied in this frame
    /// and reads every one the GPU has written (without waiting).
    pub fn submitted(&self, device: &wgpu::Device) {
        let copied: Vec<usize> = std::mem::take(&mut self.lock().copied);
        {
            let inner = self.lock();
            for i in copied {
                let state = inner.slots[i].state.clone();
                state.store(MAPPING, Ordering::Release);
                inner.slots[i].readback.slice(..).map_async(wgpu::MapMode::Read, move |r| state.store(if r.is_ok() { READY } else { FREE }, Ordering::Release));
            }
        }
        let _ = device.poll(wgpu::PollType::Poll);
        let mut inner = self.lock();
        let mut newest: Option<PassTimes> = None;
        for slot in &inner.slots {
            if slot.state.load(Ordering::Acquire) != READY {
                continue;
            }
            let ticks: Vec<u64> = {
                let view = slot.readback.slice(..).get_mapped_range();
                view.chunks_exact(8).take(slot.stages.len()).map(|c| u64::from_le_bytes(c.try_into().unwrap_or_default())).collect()
            };
            slot.readback.unmap();
            slot.state.store(FREE, Ordering::Release);
            let times = PassTimes { frame: slot.frame, ms: stage_ms(&slot.stages, &ticks, self.period_ns), flags: slot.flags };
            if newest.is_none_or(|n| n.frame < times.frame) {
                newest = Some(times);
            }
        }
        if let Some(n) = newest
            && inner.latest.is_none_or(|l| l.frame < n.frame)
        {
            inner.latest = Some(n);
        }
    }

    /// The newest frame's stage times that came back (None before the first).
    pub fn latest(&self) -> Option<PassTimes> {
        self.lock().latest
    }
}

/// Stage times from marks: the time from each mark to the next belongs to the first's stage
/// ([`IDLE`] and unknown stages to none), converted from ticks with `period_ns` (nanoseconds per
/// tick). An interval that starts at a zero timestamp (taken as a mark the GPU did not write) or
/// whose timestamps go backwards (a reset counter) adds nothing.
pub fn stage_ms(stages: &[u8], ticks: &[u64], period_ns: f64) -> [f32; STAGES] {
    let mut ms = [0.0f32; STAGES];
    for k in 0..stages.len().min(ticks.len()).saturating_sub(1) {
        let s = stages[k] as usize;
        if s >= STAGES || ticks[k] == 0 || ticks[k + 1] < ticks[k] {
            continue;
        }
        ms[s] += ((ticks[k + 1] - ticks[k]) as f64 * period_ns / 1_000_000.0) as f32;
    }
    ms
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intervals_go_to_the_stage_that_began_them() {
        // Pre-pass 1 ms, left eye 2 ms, water 0.5 ms, left eye again 1 ms, idle gap 3 ms, the
        // interface 0.25 ms (1 tick = 1 ns).
        let stages = [3, 0, 5, 0, IDLE, 7, IDLE];
        let ticks = [1_000_000, 2_000_000, 4_000_000, 4_500_000, 5_500_000, 8_500_000, 8_750_000];
        let ms = stage_ms(&stages, &ticks, 1.0);
        assert_eq!(ms, [3.0, 0.0, 0.0, 1.0, 0.0, 0.5, 0.0, 0.25]);
        // A timestamp going backwards gives nothing for that interval.
        let ms = stage_ms(&[0, 1, IDLE], &[10, 5, 20], 1_000_000.0);
        assert_eq!(ms[0], 0.0);
        assert_eq!(ms[1], 15.0);
    }

    /// On a GPU that writes timestamps: marks around two passes come back as their stages' times
    /// a few frames later, without waiting.
    #[test]
    fn marks_come_back_as_stage_times() {
        let Ok(context) = crate::GpuContext::open_headless(wgpu::Features::TIMESTAMP_QUERY) else {
            eprintln!("SKIPPED: no GPU with timestamps");
            return;
        };
        let (device, queue) = (context.device().clone(), context.queue().clone());
        let Some(timer) = PassTimer::new(&device, &queue) else {
            eprintln!("SKIPPED: no timestamps");
            return;
        };
        let target = device
            .create_texture(&wgpu::TextureDescriptor { label: None, size: wgpu::Extent3d { width: 2048, height: 2048, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba8Unorm, usage: wgpu::TextureUsages::RENDER_ATTACHMENT, view_formats: &[] })
            .create_view(&Default::default());
        for frame in 1..=6u64 {
            let mut encoder = device.create_command_encoder(&Default::default());
            timer.begin_frame(&mut encoder, frame, true);
            timer.set_frame_flags(2);
            for stage in [0u8, 1] {
                timer.mark(&mut encoder, stage);
                let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &target, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::RED), store: wgpu::StoreOp::Store } })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
            }
            timer.mark(&mut encoder, IDLE);
            queue.submit([encoder.finish()]);
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            timer.submitted(&device);
        }
        let t = timer.latest().expect("a frame came back");
        assert!(t.frame >= 1 && t.frame <= 5, "{t:?}");
        assert_eq!(t.flags, 2);
        assert!(t.ms[0] > 0.0 && t.ms[1] > 0.0 && t.ms[2..].iter().all(|m| *m == 0.0), "{t:?}");
        assert!(t.ms[0] < 50.0 && t.ms[1] < 50.0, "{t:?}");
    }

    /// Frames whose encoders are dropped without a submit (and without `submitted`), more of
    /// them than there are slots, leave no slot stuck: the frames after them are timed again.
    #[test]
    fn frames_dropped_before_their_submit_leave_no_slot_stuck() {
        let Ok(context) = crate::GpuContext::open_headless(wgpu::Features::TIMESTAMP_QUERY) else {
            eprintln!("SKIPPED: no GPU with timestamps");
            return;
        };
        let (device, queue) = (context.device().clone(), context.queue().clone());
        let Some(timer) = PassTimer::new(&device, &queue) else {
            eprintln!("SKIPPED: no timestamps");
            return;
        };
        let frame = |n: u64, submit: bool| {
            let mut encoder = device.create_command_encoder(&Default::default());
            timer.begin_frame(&mut encoder, n, true);
            timer.mark(&mut encoder, 0);
            timer.mark(&mut encoder, IDLE);
            if submit {
                queue.submit([encoder.finish()]);
                let _ = device.poll(wgpu::PollType::wait_indefinitely());
                timer.submitted(&device);
            }
        };
        for n in 1..=(2 * SLOTS as u64) {
            frame(n, false);
        }
        for n in 100..=106 {
            frame(n, true);
        }
        let t = timer.latest().expect("frames are timed again");
        assert!(t.frame >= 100, "{t:?}");
        assert!(timer.lock().slots.iter().all(|s| s.state.load(Ordering::Acquire) != COPIED), "no slot left COPIED");
    }
}
